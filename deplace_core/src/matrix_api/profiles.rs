use futures::StreamExt;
use matrix_sdk::{Client, SlidingSyncList, SlidingSyncMode, sliding_sync::VersionBuilder};

use crate::state::AppState;

pub async fn spawn_profile_updater(state: AppState) {
    let client = &state.inner.client;

    let own_stream = match client.subscribe_to_own_profile() {
        Ok(stream) => stream,
        Err(err) => {
            tracing::error!("Failed to subscribe to own profile: {}", err);
            return;
        }
    };
    let mut global_stream = client.subscribe_to_global_profile_updates();
    let store = state.profile_store();

    match build_profile_sliding_sync(client).await {
        Ok(sync) => {
            tokio::spawn(async move {
                let mut sync_stream = std::pin::pin!(sync.sync());
                while let Some(result) = sync_stream.next().await {
                    if let Err(e) = result {
                        tracing::warn!("Profile sliding sync poll failed: {}", e);
                        break;
                    }
                }
            });
        }
        Err(err) => {
            tracing::info!(
                "Server doesn't support profile sliding sync, live updates for other users' \
                 custom profile data will be unavailable: {}",
                err
            );
        }
    }

    tokio::spawn(async move {
        tokio::pin!(own_stream);

        loop {
            let ids = tokio::select! {
                _ = own_stream.next() => None,
                res = global_stream.recv() => match res {
                    Ok(ids) => Some(ids),
                    Err(_) => break
                },
            };

            if let Some(ids) = ids {
                for user_id in ids {
                    tracing::trace!("Loading profile for user: {}", user_id);
                    store.spawn_custom_data_load_for(&user_id);
                }
            } else {
                store.spawn_custom_data_load_for(&state.own_device_ref().user_id);
            }
        }
    });
}

async fn build_profile_sliding_sync(client: &Client) -> anyhow::Result<matrix_sdk::SlidingSync> {
    let supported = client.supported_versions().await?;
    let version = VersionBuilder::Discover.build(Some(&supported))?;

    let sync = client
        .sliding_sync("profiles")?
        .version(version)
        .add_list(
            SlidingSyncList::builder("all-rooms")
                .sync_mode(SlidingSyncMode::new_growing(50))
                .timeline_limit(0) // don't pull messages, just metadata
                .required_state(vec![]),
        )
        .with_profiles_extension(Default::default())
        .build()
        .await?;

    Ok(sync)
}
