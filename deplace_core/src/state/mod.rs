use std::{
    collections::HashMap,
    env::temp_dir,
    fmt::Debug,
    hash::Hash,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use futures::{Stream, stream};
use matrix_sdk::{
    Client,
    ruma::{
        OwnedDeviceId, OwnedEventId, OwnedRoomId, OwnedUserId,
        api::client::receipt::create_receipt::v3::ReceiptType, events::receipt::ReceiptThread,
    },
};
use media_fetcher::MediaProcessor;
use ruma::RoomId;
use tokio::sync::watch::{self, Receiver, Sender};

use crate::{
    APP_NAME, Shared,
    audio::AudioThread,
    call::CallRegistry,
    colors::DePlaceColor,
    keybinds::Keybinds,
    matrix_api::{
        account_data::{BreadcrumbsContent, DePlaceAccountData, ServerOrderContent},
        matrixrtc::LiveKitRoomManager,
        profile_data::{BannerColorField, DePlaceProfileField, NameColorField},
        sync::spawn_initial_load,
    },
    media::{
        ProfileAvatars,
        cache::ImageCache,
        video::{VideoCache, VideoCacheExtra},
    },
    member::{OwnProfile, ProfileStore},
    notifications::NotificationManager,
    room::{DePlaceRoom, notifications::NotificationCounts, store::RoomStore},
    settings::Settings,
    window_title,
};

#[derive(Debug, Clone)]
pub struct ImportantPaths {
    pub config_dir: Arc<PathBuf>,
    pub settings_file: Arc<PathBuf>,
    pub keybinds_file: Arc<PathBuf>,
    pub theme_file: Arc<PathBuf>,
    pub structure_file: Arc<PathBuf>,

    pub download_dir: Arc<PathBuf>,
    pub cache_dir: Arc<PathBuf>,
    pub temp_dir: Arc<PathBuf>,
    pub data_dir: Arc<PathBuf>,
    pub log_dir: Arc<PathBuf>,
}

impl ImportantPaths {
    pub fn new() -> Result<Self> {
        let config_dir = dirs::config_dir()
            .ok_or(anyhow::anyhow!("Failed to get config dir"))?
            .join(APP_NAME);
        let download_dir =
            dirs::download_dir().ok_or(anyhow::anyhow!("Failed to get download dir"))?;
        let cache_dir = dirs::cache_dir()
            .ok_or(anyhow::anyhow!("Failed to get cache dir"))?
            .join(APP_NAME);
        let temp_dir = temp_dir();
        let data_dir = dirs::data_dir()
            .ok_or(anyhow::anyhow!("Failed to get data dir"))?
            .join(APP_NAME);
        let log_dir = data_dir.join("logs");

        for path in [&config_dir, &download_dir, &cache_dir, &data_dir, &log_dir] {
            if !path.exists() {
                std::fs::create_dir_all(path)?;
            }
        }

        let settings_file = config_dir.join("config.toml");
        let keybinds_file = config_dir.join("keybinds.toml");
        let theme_file = config_dir.join("theme.toml");
        let structure_file = config_dir.join("structure.toml");

        Ok(Self {
            config_dir: Arc::new(config_dir),
            settings_file: Arc::new(settings_file),
            keybinds_file: Arc::new(keybinds_file),
            theme_file: Arc::new(theme_file),
            structure_file: Arc::new(structure_file),

            download_dir: Arc::new(download_dir),
            cache_dir: Arc::new(cache_dir),
            temp_dir: Arc::new(temp_dir),
            data_dir: Arc::new(data_dir),
            log_dir: Arc::new(log_dir),
        })
    }
}

#[derive(Clone, Debug)]
pub struct UserDevice {
    pub user_id: OwnedUserId,
    pub device_id: OwnedDeviceId,
}

pub mod media_fetcher;
pub mod roles;

#[derive(Clone, Debug)]
pub enum ActiveServer {
    Home,
    Server(Box<DePlaceRoom>),
}

impl From<Option<DePlaceRoom>> for ActiveServer {
    fn from(room: Option<DePlaceRoom>) -> Self {
        match room {
            Some(room) => ActiveServer::Server(Box::new(room)),
            None => ActiveServer::Home,
        }
    }
}

impl ActiveServer {
    pub fn id(&self) -> ActiveServerId {
        match self {
            ActiveServer::Home => ActiveServerId::Dms,
            ActiveServer::Server(room) => ActiveServerId::Server(room.room_id()),
        }
    }

    pub fn is_home(&self) -> bool {
        matches!(self, ActiveServer::Home)
    }

    pub fn is_server(&self, server_id: &RoomId) -> bool {
        matches!(self, ActiveServer::Server(room) if room.room_id_ref() == server_id)
    }

    pub fn as_server(&self) -> Option<&DePlaceRoom> {
        match self {
            ActiveServer::Server(room) => Some(room),
            ActiveServer::Home => None,
        }
    }
}

impl std::hash::Hash for ActiveServer {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            ActiveServer::Home => 0.hash(state),
            ActiveServer::Server(server) => server.room_id().hash(state),
        }
    }
}

impl PartialEq for ActiveServer {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ActiveServer::Home, ActiveServer::Home) => true,
            (ActiveServer::Server(room1), ActiveServer::Server(room2)) => {
                room1.room_id() == room2.room_id()
            }
            _ => false,
        }
    }
}

impl ActiveServerId {
    pub fn is_dms(&self) -> bool {
        matches!(self, ActiveServerId::Dms)
    }

    pub fn is_server(&self, server_id: &RoomId) -> bool {
        matches!(self, ActiveServerId::Server(id) if id.as_ref() == server_id)
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum ActiveServerId {
    Dms,
    Server(Arc<OwnedRoomId>),
}

impl From<Option<Arc<OwnedRoomId>>> for ActiveServerId {
    fn from(room_id: Option<Arc<OwnedRoomId>>) -> Self {
        match room_id {
            Some(id) => ActiveServerId::Server(id),
            None => ActiveServerId::Dms,
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub(crate) inner: Arc<AppStateInner>,
}

impl Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppState")
    }
}

pub(crate) struct AppStateInner {
    pub client: Client,
    pub own_device: Arc<UserDevice>,
    pub settings: Settings,

    pub(crate) tokio_handle: tokio::runtime::Handle,

    pub(crate) media_processor: MediaProcessor,

    pub(crate) profile_store: Arc<ProfileStore>,
    pub(crate) room_store: Arc<RoomStore>,
    pub(crate) calls_tick: Sender<()>,

    pub(crate) own_profile: OwnProfile,

    keybinds: Sender<Keybinds>,

    window_title: Sender<String>,
    window_focused: Mutex<bool>,
    /// Newest event we know we have seen per room, so unread counts the server
    /// still reports for it can be recognised as stale and kept off screen.
    seen_markers: Mutex<HashMap<Arc<OwnedRoomId>, Arc<OwnedEventId>>>,
    /// The room whose chat shows its newest message, and whether it does, as
    /// told by the frontend. Only then is a new message seen as it arrives.
    viewing_room: Mutex<Option<(Arc<OwnedRoomId>, bool)>>,
    important_paths: ImportantPaths,

    notification_manager: NotificationManager,

    /// The app's one audio connection, started when the app starts.
    ///
    /// Everything that wants to make a sound (calls, notification sounds,
    /// whatever else) goes through this. `None` means the sound device would
    /// not open
    audio: Option<AudioThread>,

    /// All MatrixRTC calls the app is currently in, keyed by room id.
    livekit_room_manager: LiveKitRoomManager,
    /// The frontend-facing handles of those calls: state to read,
    /// commands to send.
    call_registry: CallRegistry,

    sync_tick: Sender<u64>,

    pub(crate) active_room: Sender<Option<DePlaceRoom>>,
    pub(crate) active_server: Sender<ActiveServer>,

    server_order: Sender<Vec<OwnedRoomId>>,

    /// Last accessed servers and rooms, since the data is only
    /// needed as snapshots, it is held in a mutex
    breadcrumbs: Mutex<BreadcrumbsContent>,

    image_cache: Arc<ImageCache>,
    video_cache: Arc<VideoCache>,
}

impl AppState {
    pub async fn new(
        client: Client,
        own_device: Arc<UserDevice>,
        settings: Settings,
        keybinds: Keybinds,
        important_paths: ImportantPaths,
    ) -> Result<Self> {
        let media_processor = MediaProcessor::new();
        client
            .set_media_fetcher(Arc::new(media_processor.clone()))
            .await;

        let calls_tick = Sender::new(());

        let breadcrumbs_content = BreadcrumbsContent::fetch(&client).await;
        let last_server_order = ServerOrderContent::fetch(&client).await;

        let image_cache = Arc::new(ImageCache::new(client.clone(), ()));
        let profile_store = Arc::new(ProfileStore::new(&client, image_cache.clone()));

        let handle = tokio::runtime::Handle::current();

        let room_store = Arc::new(
            RoomStore::new(
                &client,
                profile_store.clone(),
                last_server_order,
                own_device.clone(),
                image_cache.clone(),
                handle.clone(),
                &settings,
            )
            .await,
        );

        let breadcrumbs = Mutex::new(breadcrumbs_content);

        let (last_room_id, dms_last) = {
            let breadcrumbs = breadcrumbs
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());

            let dms_last = breadcrumbs.dms_last;
            let last_room_id = if dms_last {
                breadcrumbs.last_dm_id.clone()
            } else {
                breadcrumbs.recent_rooms.first().cloned()
            };

            (last_room_id, dms_last)
        };

        let active_server = if !dms_last
            && let Some(room_id) = &last_room_id
            && let Some(server) = room_store.get_server_of(room_id)
        {
            ActiveServer::Server(Box::new(server))
        } else {
            ActiveServer::Home
        };

        let active_room = last_room_id.and_then(|id| room_store.get_room_by_id(&id));

        let (active_room, _) = watch::channel(active_room);
        let (active_server, _) = watch::channel(active_server);

        let server_order_data = ServerOrderContent::fetch(&client).await;
        let (server_order, _) = watch::channel(server_order_data.servers);
        let (sync_tick, _) = watch::channel(0);

        let (window_title, _) = watch::channel(window_title(
            active_room.borrow().clone(),
            active_server.borrow().clone(),
        ));

        let (keybinds, _) = watch::channel(keybinds);

        let audio = AudioThread::start()
            .map_err(|e| {
                tracing::warn!("Could not start audio, the app will be silent: {e:#}");
                e
            })
            .ok();

        let livekit_room_manager: LiveKitRoomManager =
            Arc::new(tokio::sync::Mutex::new(HashMap::new()));

        spawn_initial_load(
            profile_store.clone(),
            client.clone(),
            room_store.clone(),
            own_device.clone(),
        );

        let (own_id, own_data) = profile_store.user_cell(&own_device.user_id);

        Ok(Self {
            inner: Arc::new(AppStateInner {
                tokio_handle: handle,
                image_cache,

                video_cache: Arc::new(VideoCache::new(
                    client.clone(),
                    VideoCacheExtra::new(
                        important_paths.cache_dir.as_ref(),
                        media_processor.clone(),
                    ),
                )),

                media_processor,
                profile_store,
                room_store,
                calls_tick,

                window_title,
                // The window starts out focused and only window events change
                // this, so a default of false would block read marking forever.
                window_focused: Mutex::new(true),
                seen_markers: Mutex::new(HashMap::new()),
                viewing_room: Mutex::new(None),
                important_paths,

                own_profile: OwnProfile::new(own_id, Arc::new(Shared::default()), own_data),

                notification_manager: NotificationManager::default(),

                audio,

                livekit_room_manager,
                call_registry: CallRegistry::new(),

                client,
                own_device,
                settings,
                keybinds,

                sync_tick,

                active_room,
                active_server,

                server_order,
                breadcrumbs,
            }),
        })
    }

    pub fn tokio_rt(&self) -> &tokio::runtime::Handle {
        &self.inner.tokio_handle
    }

    pub fn image_cache(&self) -> &ImageCache {
        &self.inner.image_cache
    }

    pub fn clone_image_cache(&self) -> Arc<ImageCache> {
        self.inner.image_cache.clone()
    }

    pub fn calls_tick(&self) -> &Sender<()> {
        &self.inner.calls_tick
    }

    pub fn calls_tick_receiver(&self) -> Receiver<()> {
        self.inner.calls_tick.subscribe()
    }

    pub fn video_cache(&self) -> &VideoCache {
        &self.inner.video_cache
    }

    pub fn profile_store_ref(&self) -> &ProfileStore {
        &self.inner.profile_store
    }

    pub fn room_store_ref(&self) -> &RoomStore {
        &self.inner.room_store
    }

    pub fn profile_store(&self) -> Arc<ProfileStore> {
        self.inner.profile_store.clone()
    }

    pub fn room_store(&self) -> Arc<RoomStore> {
        self.inner.room_store.clone()
    }

    pub fn member_update_receiver(
        &self,
    ) -> Receiver<Option<(Option<OwnedRoomId>, Arc<OwnedUserId>)>> {
        self.inner.profile_store.changed.subscribe()
    }

    pub fn room_update_receiver(&self) -> Receiver<()> {
        self.inner.room_store.changed.subscribe()
    }

    pub async fn set_own_display_name(&self, name: Option<String>) -> bool {
        match self
            .inner
            .client
            .account()
            .set_display_name(name.as_deref())
            .await
        {
            Ok(_) => true,
            Err(e) => {
                tracing::error!("Failed to set display name: {:?}", e);
                false
            }
        }
    }

    pub async fn set_own_name_color(&self, color: Option<DePlaceColor>) -> bool {
        if NameColorField::set_or_unset(&self.inner.client, color).await {
            self.inner.own_profile.user_data.change(|data| {
                data.custom_data.name_color =
                    color.unwrap_or(DePlaceColor::from(self.own_device_ref().user_id.as_str()))
            });
            true
        } else {
            false
        }
    }

    pub async fn set_own_banner_color(&self, color: Option<DePlaceColor>) -> bool {
        if BannerColorField::set_or_unset(&self.inner.client, color).await {
            self.inner.own_profile.user_data.change(|data| {
                data.custom_data.banner_color =
                    color.unwrap_or(DePlaceColor::from(self.own_device_ref().user_id.as_str()))
            });
            true
        } else {
            false
        }
    }

    pub(crate) fn set_own_avatar(&self, avatars: Option<ProfileAvatars>) {
        self.inner
            .own_profile
            .own_data
            .change(move |d| d.avatars = avatars.clone());
    }

    pub fn keybinds(&self) -> Receiver<Keybinds> {
        self.inner.keybinds.subscribe()
    }

    pub fn notification_manager(&self) -> &NotificationManager {
        &self.inner.notification_manager
    }

    /// The app's audio connection, shared by everything that makes a sound.
    /// `None` if the sound device would not open, sounds are simply skipped
    /// then.
    pub fn audio(&self) -> Option<AudioThread> {
        self.inner.audio.clone()
    }

    /// All MatrixRTC calls the app is currently in, keyed by room id
    pub fn livekit_room_manager(&self) -> LiveKitRoomManager {
        self.inner.livekit_room_manager.clone()
    }

    /// All ongoing calls: state to render, commands to send, plus the
    /// wake channel that fires when a call joins or leaves.
    pub fn call_registry(&self) -> CallRegistry {
        self.inner.call_registry.clone()
    }

    pub fn important_paths(&self) -> &ImportantPaths {
        &self.inner.important_paths
    }

    pub fn window_focused(&self) -> bool {
        *self
            .inner
            .window_focused
            .lock()
            .unwrap_or_else(|posion| posion.into_inner())
    }

    pub fn set_window_focused(&self, focused: bool) {
        if focused {
            tracing::trace!("Window focused");
        } else {
            tracing::trace!("Window unfocused");
        }

        *self
            .inner
            .window_focused
            .lock()
            .unwrap_or_else(|posion| posion.into_inner()) = focused;
    }

    pub fn window_title(&self) -> Receiver<String> {
        self.inner.window_title.subscribe()
    }

    /// Records the newest event of `room_id` that the frontend has seen.
    ///
    /// Sync keeps reporting counts for it until the server has caught up with
    /// our read receipt, so this marker is what tells those counts apart from
    /// ones that actually need a badge.
    pub fn mark_room_seen(&self, room_id: Arc<OwnedRoomId>, event_id: Arc<OwnedEventId>) {
        self.inner
            .seen_markers
            .lock()
            .unwrap_or_else(|posion| posion.into_inner())
            .insert(room_id, event_id);
    }

    /// The newest event of `room_id` the frontend has seen, if any.
    pub fn room_seen_marker(&self, room_id: &OwnedRoomId) -> Option<Arc<OwnedEventId>> {
        self.inner
            .seen_markers
            .lock()
            .unwrap_or_else(|posion| posion.into_inner())
            .get(room_id)
            .cloned()
    }

    /// Whether `room_id` is the room the frontend is displaying right now.
    pub fn is_active_room(&self, room_id: &RoomId) -> bool {
        self.inner
            .active_room
            .borrow()
            .as_ref()
            .is_some_and(|room| room.room_id_ref() == room_id)
    }

    /// Records whether the chat of `room_id` is scrolled down to its newest
    /// message, so that messages arriving below an older part of the chat
    /// still raise a badge.
    pub fn set_room_at_bottom(&self, room_id: Arc<OwnedRoomId>, at_bottom: bool) {
        *self
            .inner
            .viewing_room
            .lock()
            .unwrap_or_else(|posion| posion.into_inner()) = Some((room_id, at_bottom));
    }

    /// Whether the chat of `room_id` shows its newest message right now.
    pub fn room_at_bottom(&self, room_id: &RoomId) -> bool {
        self.inner
            .viewing_room
            .lock()
            .unwrap_or_else(|posion| posion.into_inner())
            .as_ref()
            .is_some_and(|(room, at_bottom)| *at_bottom && room.as_ref() == room_id)
    }

    /// Subscribes to a tick that fires on every processed sync response,
    /// regardless of whether it contained anything relevant to the
    /// subscriber. Intended to wake up UI caches so they re-check their
    /// (cheap) hashes against the latest state.
    pub fn sync_tick(&self) -> Receiver<u64> {
        self.inner.sync_tick.subscribe()
    }

    /// Retrieves the `matrix-sdk::Client` of the app
    pub fn client(&self) -> Client {
        self.inner.client.clone()
    }

    pub fn media_processor(&self) -> MediaProcessor {
        self.inner.media_processor.clone()
    }

    /// Retrieves the `Settings` of the app
    pub fn settings(&self) -> &Settings {
        &self.inner.settings
    }

    pub fn own_device(&self) -> Arc<UserDevice> {
        self.inner.own_device.clone()
    }

    pub fn own_device_ref(&self) -> &UserDevice {
        &self.inner.own_device
    }

    pub fn own_id(&self) -> OwnedUserId {
        self.inner.own_device.user_id.clone()
    }

    pub fn own_profile(&self) -> OwnProfile {
        self.inner.own_profile.clone()
    }

    // Getters

    pub fn active_room(&self) -> watch::Receiver<Option<DePlaceRoom>> {
        self.inner.active_room.subscribe()
    }

    pub fn active_server(&self) -> watch::Receiver<ActiveServer> {
        self.inner.active_server.subscribe()
    }

    pub fn server_order(&self) -> watch::Receiver<Vec<OwnedRoomId>> {
        self.inner.server_order.subscribe()
    }

    /// Returns a snapshot copy of the breadcrumbs
    pub fn breadcrumbs(&self) -> BreadcrumbsContent {
        self.inner
            .breadcrumbs
            .lock()
            .expect("breadcrumbs mutex poisoned")
            .clone()
    }

    // Mutators
    pub(crate) fn bump_sync_tick(&self) {
        self.inner.sync_tick.send_modify(|v| *v = v.wrapping_add(1));
    }

    /// Mutates the breadcrumbs in-place using a closure. This function is private since
    /// breadcrumbs should not be updated manually.
    fn update_breadcrumbs<F>(&self, f: F)
    where
        F: FnOnce(&mut BreadcrumbsContent),
    {
        let mut guard = self
            .inner
            .breadcrumbs
            .lock()
            .expect("breadcrumbs mutex poisoned");
        f(&mut guard);
    }

    /// Sets the active server. Also sets the active room to the server's room if `change_room` is true.
    pub fn set_active_server(&self, server: ActiveServer, change_room: bool) {
        tracing::trace!(
            "Setting active server: {:?}",
            server
                .as_server()
                .map(|r| r.room_id_ref().as_str())
                .unwrap_or("Dms")
        );
        let mut server_changed = false;

        // change the server
        self.inner.active_server.send_if_modified(|cur| {
            let changed = cur != &server;
            if changed {
                *cur = server.clone();
                server_changed = true;
            }
            changed
        });

        // if the server was changed, also change the room
        if server_changed {
            self.recalculate_title();

            let server_id = server.id();
            let breadcrumbs = self.breadcrumbs();

            let new_room = match server_id {
                ActiveServerId::Server(id) => breadcrumbs
                    .last_space_ids
                    .get(id.as_ref())
                    .cloned()
                    .and_then(|id| self.inner.room_store.get_room_by_id(&id))
                    .or_else(|| self.inner.room_store.get_first_child_of(&id))
                    .or_else(|| self.inner.room_store.get_room_by_id(&id)),
                ActiveServerId::Dms => breadcrumbs
                    .last_dm_id
                    .clone()
                    .filter(|id| self.inner.room_store.is_in_home_list(id))
                    .and_then(|id| self.inner.room_store.get_room_by_id(&id))
                    .or_else(|| self.inner.room_store.home_rooms().iter().next().cloned()),
            };

            if change_room {
                self.set_active_room(new_room);
            }
        }
    }

    /// Set the currently focused room. This function als takes care of updating the breadcrumbs and active server
    ///
    /// Returns the new server if it changed
    pub fn set_active_room(&self, room: Option<DePlaceRoom>) -> ActiveServer {
        tracing::trace!(
            "Setting active room: {:?}",
            room.as_ref().map(|r| r.room_id().to_owned())
        );

        let mut room_changed = false;
        let mut new_server = ActiveServer::Home;

        self.inner.active_room.send_if_modified(|cur| {
            let changed = cur.as_ref().map(|r| r.room_id()) != room.as_ref().map(|r| r.room_id());
            if changed {
                *cur = room.clone();
                room_changed = true;
            }
            changed
        });

        if let Some(room) = room
            && room_changed
        {
            let room_id = room.room_id();

            room.update_live_if_modified(|live| {
                live.notification_counts = NotificationCounts::default();
            });

            if let Some(event_id) = room.room.latest_event().event_id() {
                self.mark_room_seen(room_id.clone(), Arc::new(event_id.clone()));

                let sdk_room = room.room.clone();
                self.tokio_rt().spawn(async move {
                    if let Err(e) = sdk_room
                        .send_single_receipt(ReceiptType::Read, ReceiptThread::Unthreaded, event_id)
                        .await
                    {
                        tracing::warn!("Failed to send read receipt: {e}");
                    }
                });
            }

            let active_server: ActiveServer = self.inner.room_store.get_server_of(&room_id).into();

            self.recalculate_title();

            new_server = active_server.clone();

            self.update_breadcrumbs(|breadcrumbs| {
                // Remove duplicates
                breadcrumbs.recent_rooms.retain(|id| id != room_id.as_ref());
                // Insert visited room at top
                breadcrumbs.recent_rooms.insert(0, (*room_id).clone());
                // Truncate to 25
                breadcrumbs.recent_rooms.truncate(25);

                match active_server {
                    ActiveServer::Home => {
                        breadcrumbs.last_dm_id = Some((*room_id).clone());
                        breadcrumbs.dms_last = true;
                    }
                    ActiveServer::Server(room) => {
                        breadcrumbs
                            .last_space_ids
                            .insert(room.room_id_ref().to_owned(), (*room_id).clone());
                        breadcrumbs.dms_last = false;
                    }
                }
            });

            let client = self.client();
            let breadcrumbs = self.breadcrumbs();

            self.tokio_rt().spawn(async move {
                breadcrumbs.set(&client).await;
            });
        }

        new_server
    }

    pub fn set_server_order(&self, server_order: Vec<OwnedRoomId>) {
        self.inner.server_order.send_if_modified(|cur| {
            if *cur != server_order {
                *cur = server_order;
                true
            } else {
                false
            }
        });
    }

    /// Returns the window title for the current state, taking active server and room into account.
    pub fn recalculate_title(&self) {
        if let Err(e) = self.inner.window_title.send(window_title(
            self.active_room().borrow().clone(),
            self.active_server().borrow().clone(),
        )) {
            tracing::error!("Failed to send window title: {}", e);
        }
    }

    /// Creates a DM room or changes the active room to an existing DM room with `user_id`.
    pub fn change_or_create_dm(&self, user_id: Arc<OwnedUserId>) {
        let state = self.clone();
        self.tokio_rt().spawn(async move {
            let room = if let Some(room) = state.inner.room_store.get_dm_room(&user_id) {
                Some(room)
            } else {
                state.inner.room_store.create_dm(&user_id).await
            };

            if let Some(room) = room {
                state.set_active_server(ActiveServer::Home, false);
                state.set_active_room(Some(room));
            }
        });
    }

    /// Joins a room by it's ID and changes the active room to it
    pub fn spawn_join_room_and_change_active(&self, room_id: OwnedRoomId) {
        let state = self.clone();

        if let Some(room) = self.room_store_ref().get_room_by_id(&room_id) {
            state.set_active_room(Some(room));
            return;
        }

        self.inner.tokio_handle.spawn(async move {
            match state.inner.client.join_room_by_id(&room_id).await {
                Ok(room) => {
                    let room = state.room_store_ref().get_room_from_room(&room);
                    state.set_active_server(state.set_active_room(Some(room)), false);
                }
                Err(e) => {
                    tracing::error!("Failed to join room: {}", e);
                }
            }
        });
    }

    // Spawns a task to leave the room and update the active room.
    pub fn spawn_room_leave(&self, room: DePlaceRoom) {
        let state = self.clone();
        self.inner.tokio_handle.spawn(async move {
            if !room.leave().await {
                tracing::error!("Failed to decline invite");
                return;
            }

            let previous_room = state
                .breadcrumbs()
                .recent_rooms()
                .iter()
                .skip_while(|id| *id != room.room_id_ref())
                .nth(1)
                .and_then(|id| state.room_store().get_room_by_id(id));

            state.set_active_server(state.set_active_room(previous_room), false);
        });
    }

    /// Joins the MatrixRTC call in a room: gets a LiveKit token from the room's
    /// RTC focus, signals the join to the room and plays all call audio there
    pub fn spawn_call_join(&self, room: DePlaceRoom) {
        let Some(audio) = self.audio() else {
            tracing::warn!(
                "Not joining the call in {}: no audio connection",
                room.room_id()
            );
            return;
        };

        let device = self.own_device();
        let manager = self.livekit_room_manager();
        let call_registry = self.call_registry();
        let calls_tick = self.calls_tick().clone();
        let profile_store = self.profile_store();

        // Spamming the button shouldn't try to join the call multiple times, and
        // a join that was left but is still winding down counts as running
        if room.call().is_joining() || call_registry.get(room.room_id_ref()).is_some() {
            return;
        }

        // The join itself starts in a task that is only polled after this view
        // update, so it is marked here already to give an immediate response
        room.call().begin_join();

        self.tokio_rt().spawn(async move {
            if let Err(e) = crate::matrix_api::matrixrtc::join_matrixrtc_call(
                room,
                profile_store,
                device,
                manager,
                call_registry,
                audio,
                calls_tick,
            )
            .await
            {
                tracing::error!("Could not join the call: {e:#}");
            }
        });
    }

    /// Leaves the MatrixRTC call in a room, if there is one
    pub fn spawn_call_leave(&self, room: &DePlaceRoom) {
        let call = self.call_registry().get(room.room_id_ref());

        if call.is_none() {
            // No live call is known, but the room can still list us as in the
            // call, a leftover from a crashed session or a join that failed
            // halfway. Withdrawing the membership still lets the user leave.
            tracing::warn!(
                "No live call known in {}, withdrawing the call membership anyway",
                room.room_id()
            );
        }

        // A join that is still running has no call handle to leave yet, so it is
        // told to stop instead, it takes back what it already put into the room
        // and clears its progress, which also closes the call area again.
        room.call().cancel_join();

        let livekit_room_manager = self.livekit_room_manager();
        let own_device = self.own_device();
        let room = room.room.clone();

        self.tokio_rt().spawn(async move {
            if let Some(call) = call {
                call.leave().await;
            } else if let Err(e) = crate::matrix_api::matrixrtc::leave_matrixrtc_call(
                &room,
                &own_device,
                livekit_room_manager,
            )
            .await
            {
                tracing::error!(
                    "Could not withdraw the call membership in {}: {e:#}",
                    room.room_id()
                );
            }
        });
    }
}

// Identity only, for Subscription diffing - not content equality.
// DO NOT use this for lazy/cache hashing.
impl Hash for AppState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (Arc::as_ptr(&self.inner) as usize).hash(state);
    }
}

pub fn to_stream<T: Clone, V>(
    rx: Receiver<T>,
    convert: impl Fn(T) -> V + Clone,
) -> impl Stream<Item = V> {
    stream::unfold(rx, move |mut rx| {
        let convert = convert.clone();
        async move {
            rx.changed().await.ok()?;
            let value = convert(rx.borrow().clone());
            Some((value, rx))
        }
    })
}
