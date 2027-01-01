use std::{sync::Arc, time::Duration};

use anyhow::{Error, Result};
use matrix_sdk::{
    Client, SqliteStoreConfig,
    config::{RequestConfig, SyncSettings},
    encryption::{BackupDownloadStrategy, EncryptionSettings},
    reqwest::Url,
    ruma::UserId,
    search_index::SearchIndexStoreKind,
};
use ruma::DeviceId;
use sha2::{Digest, Sha256};

pub mod account_data;
pub mod attachments;
pub mod hierarchy;
pub mod matrixrtc;
pub mod members;
pub mod messages;
pub mod profile_data;
pub mod profiles;
pub mod sync;
pub mod typing;
pub mod video_info;

use crate::{
    APP_NAME, DEVICE_DISPLAY_NAME,
    keybinds::Keybinds,
    keyring::{self, StoredSession, get_or_create_store_key},
    matrix_api::sync::{SYNC_POLL_TIMEOUT, spawn_sync_runners},
    paths::ImportantPaths,
    settings::Settings,
    state::{AppState, UserDevice},
};

pub async fn test_server(url: Url) -> Option<Client> {
    tracing::trace!("Testing server: {url}");

    match Client::builder()
        .server_name_or_homeserver_url(url.as_str())
        .request_config(RequestConfig::short_retry())
        .build()
        .await
    {
        Ok(client) => {
            tracing::debug!("Valid homeserver: {}", url);
            Some(client)
        }
        Err(_) => {
            tracing::trace!("Invalid homeserver: {url}");
            None
        }
    }
}

pub enum LoginResult {
    Success(AppState),
    InvalidCredentials,
    Error(String),
}

pub enum EncryptionUpgradeResult {
    Verified,
    Error(String),
}

impl Default for LoginResult {
    fn default() -> Self {
        LoginResult::Error("Unknown error".to_string())
    }
}

/// Upgrades the clients encryption using the recovery key.
pub async fn recover_client_encryption(
    state: AppState,
    recovery_key: String,
) -> EncryptionUpgradeResult {
    let Ok(_) = state
        .client()
        .encryption()
        .recovery()
        .recover(&recovery_key)
        .await
    else {
        tracing::error!("Recovery failed");
        return EncryptionUpgradeResult::Error("Recovery failed".to_string());
    };

    tracing::info!("Restored encryption");

    tracing::info!("Spawned room sync");

    state.settings().refresh().await;

    EncryptionUpgradeResult::Verified
}

pub enum LoginMethod<F, Fut>
where
    F: FnOnce(String) -> Fut + Send + 'static,
    Fut: Future<Output = matrix_sdk::Result<()>> + Send + 'static,
{
    Credentials {
        old_client: Client,
        username: String,
        password: String,
    },
    Sso {
        authenticated_client: Client,
        url_handler: F,
    },
}

/// Try to log into the homeserver of the provided client
///
/// This uses the users credentials to direcly log in with the homeserver. This
/// might not be supported and instead the user might need to log into their
/// account using SSO, see `login_sso`.
///
/// If successful, this will return `LoginResult::ValidCredentials(Client)` with a new client
/// that is logged into the account. This client will not have the encryption
/// keys and will have to get them either using the recovery key or from another
/// device that has them
pub async fn login<F, Fut>(method: LoginMethod<F, Fut>, paths: ImportantPaths) -> LoginResult
where
    F: FnOnce(String) -> Fut + Send + 'static,
    Fut: Future<Output = matrix_sdk::Result<()>> + Send + 'static,
{
    let (url, temp_client) = match method {
        LoginMethod::Credentials {
            username,
            password,
            old_client,
        } => {
            let temp_client = match Client::new(old_client.homeserver().clone()).await {
                Ok(c) => c,
                Err(e) => {
                    tracing::error!("Failed to construct client: {e}");
                    return LoginResult::Error("Failed to construct client".to_string());
                }
            };
            if temp_client
                .matrix_auth()
                .login_username(&username, &password)
                .initial_device_display_name(DEVICE_DISPLAY_NAME)
                .send()
                .await
                .is_err()
            {
                return LoginResult::InvalidCredentials;
            }
            (old_client.homeserver(), temp_client)
        }
        LoginMethod::Sso {
            authenticated_client,
            url_handler,
        } => {
            if let Err(e) = authenticated_client
                .matrix_auth()
                .login_sso(url_handler)
                .initial_device_display_name(DEVICE_DISPLAY_NAME)
                .await
            {
                tracing::error!("SSO login failed: {e}");
                return LoginResult::Error(e.to_string());
            }
            (authenticated_client.homeserver(), authenticated_client)
        }
    };

    tracing::debug!("Logged in with temporary client, fetching session info");

    let user_id = match temp_client.user_id() {
        Some(id) => id.to_owned(),
        None => return LoginResult::Error("Failed to get user ID".to_string()),
    };
    let device_id = match temp_client.device_id() {
        Some(id) => id.to_owned(),
        None => return LoginResult::Error("Failed to get device ID".to_string()),
    };

    let (client, settings, keybinds) =
        match matrix_client_builder(&user_id, &device_id, url, &paths).await {
            Ok(stuff) => stuff,
            Err(e) => {
                tracing::error!("Failed to create login client: {e}");
                return LoginResult::Error(e.to_string());
            }
        };

    let Some(session) = temp_client.session() else {
        return LoginResult::Error("Failed to get session from temporary client".to_string());
    };

    if let Err(e) = client.restore_session(session).await {
        tracing::error!("Failed to restore session on login client: {:?}", e);
        return LoginResult::Error(e.to_string());
    }

    if let Err(e) = client.sync_once(SyncSettings::default()).await {
        tracing::error!("Initial sync failed: {:?}", e);
        return LoginResult::Error(e.to_string());
    }
    settings.refresh().await;

    let device = Arc::new(UserDevice {
        user_id: user_id.to_owned(),
        device_id: device_id.to_owned(),
    });

    save_session(&client);

    let state = match AppState::new(client.clone(), device.clone(), settings, keybinds, paths).await
    {
        Ok(state) => state,
        Err(e) => {
            tracing::error!("Failed to create app state: {e}");
            return LoginResult::Error(e.to_string());
        }
    };
    spawn_sync_runners(&client, &state, device.clone()).await;

    LoginResult::Success(state)
}

pub fn save_session(client: &Client) {
    let Some(user_id) = client.user_id() else {
        tracing::error!("Tried to save while not logged in");
        return;
    };
    let Some(device_id) = client.device_id() else {
        tracing::error!("device_id is not available");
        return;
    };
    let server_url = client.homeserver();

    let (access_token, refresh_token) = match client.session() {
        Some(s) => (
            s.access_token().to_string(),
            s.get_refresh_token().map(|t| t.to_string()),
        ),
        None => {
            tracing::warn!("Failed to save session: no session available");
            return;
        }
    };

    let session = StoredSession {
        user_id: user_id.to_owned(),
        device_id: device_id.to_owned(),
        access_token,
        refresh_token,
        homeserver_url: server_url,
    };

    tokio::task::spawn_blocking(move || {
        if let Err(e) = keyring::save_session(&session) {
            tracing::error!("Failed to save session: {}", e);
        }
    });
}

fn session_dir_name(user_id: &UserId, device_id: &DeviceId) -> String {
    let mut hasher = Sha256::new();
    hasher.update(user_id.as_bytes());
    hasher.update([0u8]); // separator so ("ab","c") ≠ ("a","bc")
    hasher.update(device_id.as_bytes());
    hex::encode(hasher.finalize())
}

/// How long an HTTP/2 connection may stay silent before a ping is sent.
///
/// A sync long poll is silent by design, so pings are the only sign of a dead
/// connection. They also keep NAT and proxy idle timers from dropping it.
const HTTP2_PING_INTERVAL: Duration = Duration::from_secs(5);

/// How long an unanswered ping means the connection is gone rather than busy.
///
/// A loaded reverse proxy answers late, not on another connection, so this
/// leaves it room and does not cut healthy connections.
const HTTP2_PING_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a connection may stay silent inside one request before it is dead.
///
/// Must stay above [`SYNC_POLL_TIMEOUT`] because an idle sync request is meant
/// to hear nothing for that long.
const HTTP_READ_TIMEOUT: Duration = SYNC_POLL_TIMEOUT.saturating_add(Duration::from_secs(10));

/// The HTTP client all Matrix traffic runs on.
///
/// It catches a connection that dies without closing, which otherwise stays
/// silent until the whole request timeout is over, a minute for a sync.
fn session_http_client() -> Result<matrix_sdk::reqwest::Client> {
    Ok(matrix_sdk::reqwest::Client::builder()
        .user_agent(format!("{APP_NAME}/{}", env!("CARGO_PKG_VERSION")))
        // Kept from the client the SDK would build, because this replaces it.
        .min_tls_version(matrix_sdk::reqwest::tls::Version::TLS_1_2)
        .read_timeout(HTTP_READ_TIMEOUT)
        .http2_keep_alive_interval(HTTP2_PING_INTERVAL)
        .http2_keep_alive_timeout(HTTP2_PING_TIMEOUT)
        .http2_keep_alive_while_idle(true)
        .build()?)
}

pub async fn matrix_client_builder(
    user_id: &UserId,
    device_id: &DeviceId,
    server_url: Url,
    important_paths: &ImportantPaths,
) -> Result<(Client, Settings, Keybinds)> {
    let data_dir = &important_paths.data_dir;
    let cache_dir = &important_paths.cache_dir;
    let settings_dir = &important_paths.config_dir;

    std::fs::create_dir_all(data_dir.to_path_buf())?;
    std::fs::create_dir_all(cache_dir.to_path_buf())?;
    std::fs::create_dir_all(settings_dir.to_path_buf())?;

    let name = session_dir_name(user_id, device_id);
    let db_path = data_dir.join(format!("{name}.db"));
    let cache_path = cache_dir.join("sessions-cache").join(&name);
    let index_path = data_dir.join("sessions-index").join(&name);

    std::fs::create_dir_all(&index_path)?;
    std::fs::create_dir_all(&cache_path)?;

    let Ok(store_key) = get_or_create_store_key(user_id.as_str()).await else {
        return Err(Error::msg("Failed to get or create store key"));
    };

    let sqlite_store_config = SqliteStoreConfig::new(db_path).key(Some(&store_key));

    let password = hex::encode(store_key);
    let Ok(new_client) = Client::builder()
        .homeserver_url(server_url)
        .http_client(session_http_client()?)
        .request_config(RequestConfig::short_retry())
        .handle_refresh_tokens()
        .sqlite_store_with_config_and_cache_path(sqlite_store_config, Some(cache_path))
        .search_index_store(SearchIndexStoreKind::EncryptedDirectory(
            index_path, password,
        ))
        .with_encryption_settings(EncryptionSettings {
            backup_download_strategy: BackupDownloadStrategy::AfterDecryptionFailure,
            ..Default::default()
        })
        .build()
        .await
    else {
        return Err(Error::msg("Failed to build client"));
    };

    let settings = Settings::new(
        important_paths.settings_file.to_path_buf(),
        new_client.clone(),
    );
    let keybinds = Keybinds::new(important_paths.keybinds_file.to_path_buf());

    Ok((new_client, settings, keybinds))
}
