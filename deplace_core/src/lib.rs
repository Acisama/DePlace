#![recursion_limit = "256"]

use std::sync::Arc;

use colors::DePlaceColor;
use media::ProfileAvatars;
use paths::ImportantPaths;
use polyicon::PolyIcon;
use room::call::CallMember;
use ruma::{OwnedRoomId, OwnedUserId, UInt, uint};

use matrix_sdk::{
    Client, Room, SessionMeta, SessionTokens,
    authentication::matrix::MatrixSession,
    media::{MediaFormat, MediaThumbnailSettings},
};
use search::{RoomPreview, UserPreview};
use state::ActiveServer;

use crate::{
    keyring::init_keyring,
    matrix_api::{matrix_client_builder, sync::spawn_sync_runners},
    state::{AppState, UserDevice},
};
use const_format::formatcp;

mod keyring;

pub mod audio;
pub mod call;
pub mod colors;
pub mod formatting;
pub mod helpers;
pub mod keybinds;
pub mod matrix_api;
pub mod media;
pub mod member;
pub mod notifications;
pub mod paths;
pub mod polyicon;
pub mod rich_text;
pub mod room;
pub mod screen_share;
pub mod settings;
mod shared;
pub mod state;
pub mod synth;
pub mod timeline;
pub use shared::Shared;
pub mod search;

pub mod storage;
pub mod structure;
pub mod theme;
pub mod windowing;

pub use member::{Member, OwnProfile, OwnProfileData};
pub use room::DePlaceRoom;

// Debug builds use separate names so a dev build can run alongside a release build
// without sharing config/data/cache dirs, keyring entries, the IPC socket or the app id.
#[cfg(not(debug_assertions))]
pub const APP_HUMAN_NAME: &str = "DePlace";
#[cfg(debug_assertions)]
pub const APP_HUMAN_NAME: &str = "DePlace (Dev)";

#[cfg(not(debug_assertions))]
pub const APP_NAME: &str = "deplace";
#[cfg(debug_assertions)]
pub const APP_NAME: &str = "deplace_dev";

pub const APP_MATRIX_NAME: &str = formatcp!("com.{APP_NAME}");
pub const SOCKET_NAME: &str = formatcp!("{APP_NAME}_app.sock");

#[cfg(target_os = "linux")]
const PLATFORM: &str = "linux";
#[cfg(target_os = "windows")]
const PLATFORM: &str = "windows";
#[cfg(target_os = "macos")]
const PLATFORM: &str = "macos";
#[cfg(target_os = "android")]
const PLATFORM: &str = "android";
#[cfg(target_os = "ios")]
const PLATFORM: &str = "ios";

const DEVICE_DISPLAY_NAME: &str = formatcp!("DePlace on {PLATFORM}");

pub const ASSET_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../assets");
pub const SHADER_PATH: &str = formatcp!("{ASSET_DIR}/loading.wgsl");
pub const ICON_SVG: &str = formatcp!("{ASSET_DIR}/deplace_icon.svg");
pub const ICON_PNG: &str = formatcp!("{ASSET_DIR}/deplace_icon.png");

#[derive(Debug, Clone, Copy)]
pub enum PaginationDirection {
    Forward,
    Backward,
}

#[derive(Debug, Clone)]
pub enum RestoreResult {
    Success(Box<AppState>),
    NoSession,
    NeedsLogin(Client),
}

pub async fn try_restore(paths: ImportantPaths) -> RestoreResult {
    init_keyring();

    let session = match tokio::task::spawn_blocking(keyring::get_last_active_session).await {
        Ok(Ok(Some(session))) => session,
        Ok(Ok(None)) => {
            tracing::info!("No active session found");
            return RestoreResult::NoSession;
        }
        Ok(Err(error)) => {
            tracing::error!("Failed to get last active session: {:?}", error);
            return RestoreResult::NoSession;
        }
        Err(error) => {
            tracing::error!("Failed to get last active session: {:?}", error);
            return RestoreResult::NoSession;
        }
    };

    let user_id = session.user_id;
    let device_id = session.device_id;

    let (client, settings, keybinds) =
        match matrix_client_builder(&user_id, &device_id, session.homeserver_url, &paths).await {
            Ok(stuff) => stuff,
            Err(error) => {
                tracing::error!("Failed to build matrix client: {:?}", error);
                return RestoreResult::NoSession;
            }
        };

    if let Err(error) = client
        .restore_session(MatrixSession {
            meta: SessionMeta {
                user_id: user_id.clone(),
                device_id: device_id.clone(),
            },
            tokens: SessionTokens {
                access_token: session.access_token,
                refresh_token: session.refresh_token,
            },
        })
        .await
    {
        tracing::error!("Failed to restore session on client: {:?}", error);
        return RestoreResult::NoSession;
    }

    // Merging the cloud settings needs one request per setting and must not
    // delay the start. The app opens on the values from disk and switches over
    // once the newest copy arrives.
    tokio::spawn({
        let settings = settings.clone();
        async move { settings.refresh().await }
    });

    matrix_api::save_session(&client);

    let device = Arc::new(UserDevice {
        user_id: user_id.clone(),
        device_id: device_id.clone(),
    });
    let state = match AppState::new(client.clone(), device.clone(), settings, keybinds, paths).await
    {
        Ok(state) => state,
        Err(e) => {
            tracing::error!("Failed to create app state: {e}");
            return RestoreResult::NeedsLogin(client);
        }
    };
    spawn_sync_runners(&client, &state, device).await;

    tracing::info!("Restored session for user_id: {user_id}, device_id: {device_id}");
    RestoreResult::Success(Box::new(state))
}

pub fn get_room_name_fallback(room: &Room, fallback: &str) -> String {
    room.cached_display_name()
        .map(|n| n.to_string())
        .unwrap_or(fallback.to_string())
}

/// Used for anything which has a name, static id and avatar
pub trait ProfileLike: Clone {
    fn icon_border_radius_ratio(&self) -> f32;
    fn displayname(&self) -> String;
    fn avatars(&self) -> Option<ProfileAvatars>;
    fn initial(&self) -> String;
    fn icon(&self) -> PolyIcon;
    fn name_color(&self) -> DePlaceColor;
    fn banner_color(&self) -> DePlaceColor;
}

pub trait OrderKey<T> {
    fn order_key(&self) -> (Option<String>, T);
}

impl OrderKey<Arc<OwnedUserId>> for Member {
    fn order_key(&self) -> (Option<String>, Arc<OwnedUserId>) {
        (self.raw_display_name_lowercase(), self.user_id.clone())
    }
}

impl ProfileLike for Member {
    fn icon_border_radius_ratio(&self) -> f32 {
        0.5
    }

    fn name_color(&self) -> DePlaceColor {
        self.name_color()
    }

    fn banner_color(&self) -> DePlaceColor {
        self.banner_color()
    }

    fn avatars(&self) -> Option<ProfileAvatars> {
        self.avatars()
    }

    fn initial(&self) -> String {
        self.get_initial().to_string()
    }

    fn icon(&self) -> PolyIcon {
        self.polyicon()
    }

    fn displayname(&self) -> String {
        self.get_displayname()
    }
}

impl OrderKey<Arc<OwnedRoomId>> for DePlaceRoom {
    fn order_key(&self) -> (Option<String>, Arc<OwnedRoomId>) {
        (self.raw_displaystring_lowercase(), self.room_id.clone())
    }
}

impl ProfileLike for DePlaceRoom {
    fn icon_border_radius_ratio(&self) -> f32 {
        if let Some(member) = self.other_dm_member() {
            member.icon_border_radius_ratio()
        } else {
            0.25
        }
    }

    fn name_color(&self) -> DePlaceColor {
        if let Some(member) = self.other_dm_member() {
            member.name_color()
        } else {
            self.info.read().color
        }
    }

    fn banner_color(&self) -> DePlaceColor {
        if let Some(member) = self.other_dm_member() {
            member.banner_color()
        } else {
            self.name_color()
        }
    }

    fn initial(&self) -> String {
        if let Some(member) = self.other_dm_member() {
            member.initial()
        } else {
            self.info.read().initial.to_string()
        }
    }

    fn icon(&self) -> PolyIcon {
        if let Some(member) = self.other_dm_member() {
            member.icon()
        } else {
            self.polyicon
        }
    }

    fn displayname(&self) -> String {
        self.info.read().display_string.clone()
    }

    fn avatars(&self) -> Option<ProfileAvatars> {
        if let Some(member) = self.other_dm_member() {
            return member.avatars();
        }
        self.avatars()
    }
}

impl ProfileLike for ActiveServer {
    fn icon_border_radius_ratio(&self) -> f32 {
        0.25
    }

    fn displayname(&self) -> String {
        match self {
            ActiveServer::Home => "Home".into(),
            ActiveServer::Server(room) => room.displayname(),
        }
    }

    fn initial(&self) -> String {
        match self {
            ActiveServer::Home => "H".into(),
            ActiveServer::Server(room) => room.initial(),
        }
    }

    fn avatars(&self) -> Option<ProfileAvatars> {
        match self {
            ActiveServer::Home => None,
            ActiveServer::Server(room) => room.avatars(),
        }
    }

    fn icon(&self) -> PolyIcon {
        match self {
            ActiveServer::Home => PolyIcon::from("dms"),
            ActiveServer::Server(room) => room.icon(),
        }
    }

    fn name_color(&self) -> DePlaceColor {
        match self {
            ActiveServer::Home => DePlaceColor::from_hsla(0.0, 0.0, 0.0, 1.0),
            ActiveServer::Server(room) => room.name_color(),
        }
    }

    fn banner_color(&self) -> DePlaceColor {
        match self {
            ActiveServer::Home => DePlaceColor::from_hsla(0.0, 0.0, 0.0, 1.0),
            ActiveServer::Server(room) => room.banner_color(),
        }
    }
}

impl ProfileLike for CallMember {
    fn icon_border_radius_ratio(&self) -> f32 {
        self.member.icon_border_radius_ratio()
    }

    fn displayname(&self) -> String {
        self.member.displayname()
    }

    fn avatars(&self) -> Option<ProfileAvatars> {
        self.member.avatars()
    }

    fn name_color(&self) -> DePlaceColor {
        self.member.name_color()
    }

    fn banner_color(&self) -> DePlaceColor {
        self.member.banner_color()
    }

    fn initial(&self) -> String {
        self.member.initial().to_string()
    }

    fn icon(&self) -> PolyIcon {
        self.member.icon()
    }
}

impl ProfileLike for OwnProfile {
    fn icon_border_radius_ratio(&self) -> f32 {
        0.5
    }

    fn displayname(&self) -> String {
        self.display_string()
    }

    fn avatars(&self) -> Option<ProfileAvatars> {
        self.avatars()
    }

    fn initial(&self) -> String {
        self.display_string()
            .to_uppercase()
            .chars()
            .next()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "?".to_string())
    }

    fn icon(&self) -> PolyIcon {
        self.polyicon()
    }

    fn name_color(&self) -> DePlaceColor {
        self.name_color()
    }

    fn banner_color(&self) -> DePlaceColor {
        self.banner_color()
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub enum AnyProfile {
    Member(Member),
    Room(DePlaceRoom),
    Server(ActiveServer),
    CallMember(CallMember),
    Own(OwnProfile),
    RoomPreview(RoomPreview),
    UserPreview(UserPreview),
}

impl AnyProfile {
    pub fn is_member(&self) -> bool {
        matches!(self, AnyProfile::Member(_))
    }
}

impl ProfileLike for AnyProfile {
    fn icon_border_radius_ratio(&self) -> f32 {
        match self {
            AnyProfile::Member(p) => p.icon_border_radius_ratio(),
            AnyProfile::Room(p) => p.icon_border_radius_ratio(),
            AnyProfile::Server(p) => p.icon_border_radius_ratio(),
            AnyProfile::CallMember(p) => p.icon_border_radius_ratio(),
            AnyProfile::Own(p) => p.icon_border_radius_ratio(),
            AnyProfile::RoomPreview(p) => p.icon_border_radius_ratio(),
            AnyProfile::UserPreview(p) => p.icon_border_radius_ratio(),
        }
    }

    fn displayname(&self) -> String {
        match self {
            AnyProfile::Member(p) => p.displayname(),
            AnyProfile::Room(p) => p.displayname(),
            AnyProfile::Server(p) => p.displayname(),
            AnyProfile::CallMember(p) => p.displayname(),
            AnyProfile::Own(p) => p.displayname(),
            AnyProfile::RoomPreview(p) => p.displayname(),
            AnyProfile::UserPreview(p) => p.displayname(),
        }
    }

    fn avatars(&self) -> Option<ProfileAvatars> {
        match self {
            AnyProfile::Member(p) => p.avatars(),
            AnyProfile::Room(p) => p.avatars(),
            AnyProfile::Server(p) => p.avatars(),
            AnyProfile::CallMember(p) => p.avatars(),
            AnyProfile::Own(p) => p.avatars(),
            AnyProfile::RoomPreview(p) => p.avatars(),
            AnyProfile::UserPreview(p) => p.avatars(),
        }
    }

    fn initial(&self) -> String {
        match self {
            AnyProfile::Member(p) => p.initial(),
            AnyProfile::Room(p) => p.initial(),
            AnyProfile::Server(p) => p.initial(),
            AnyProfile::CallMember(p) => p.initial(),
            AnyProfile::Own(p) => p.initial(),
            AnyProfile::RoomPreview(p) => p.initial(),
            AnyProfile::UserPreview(p) => p.initial(),
        }
    }

    fn icon(&self) -> PolyIcon {
        match self {
            AnyProfile::Member(p) => p.icon(),
            AnyProfile::Room(p) => p.icon(),
            AnyProfile::Server(p) => p.icon(),
            AnyProfile::CallMember(p) => p.icon(),
            AnyProfile::Own(p) => p.icon(),
            AnyProfile::RoomPreview(p) => p.icon(),
            AnyProfile::UserPreview(p) => p.icon(),
        }
    }

    fn name_color(&self) -> DePlaceColor {
        match self {
            AnyProfile::Member(p) => p.name_color(),
            AnyProfile::Room(p) => p.name_color(),
            AnyProfile::Server(p) => p.name_color(),
            AnyProfile::CallMember(p) => p.name_color(),
            AnyProfile::Own(p) => p.name_color(),
            AnyProfile::RoomPreview(p) => p.name_color(),
            AnyProfile::UserPreview(p) => p.name_color(),
        }
    }

    fn banner_color(&self) -> DePlaceColor {
        match self {
            AnyProfile::Member(p) => p.banner_color(),
            AnyProfile::Room(p) => p.banner_color(),
            AnyProfile::Server(p) => p.banner_color(),
            AnyProfile::CallMember(p) => p.banner_color(),
            AnyProfile::Own(p) => p.banner_color(),
            AnyProfile::RoomPreview(p) => p.banner_color(),
            AnyProfile::UserPreview(p) => p.banner_color(),
        }
    }
}

impl From<Member> for AnyProfile {
    fn from(member: Member) -> Self {
        AnyProfile::Member(member)
    }
}

impl From<DePlaceRoom> for AnyProfile {
    fn from(room: DePlaceRoom) -> Self {
        AnyProfile::Room(room)
    }
}

impl From<ActiveServer> for AnyProfile {
    fn from(server: ActiveServer) -> Self {
        AnyProfile::Server(server)
    }
}

impl From<CallMember> for AnyProfile {
    fn from(call_member: CallMember) -> Self {
        AnyProfile::CallMember(call_member)
    }
}

impl From<OwnProfile> for AnyProfile {
    fn from(own_profile: OwnProfile) -> Self {
        AnyProfile::Own(own_profile)
    }
}

impl From<RoomPreview> for AnyProfile {
    fn from(preview: RoomPreview) -> Self {
        AnyProfile::RoomPreview(preview)
    }
}

impl From<UserPreview> for AnyProfile {
    fn from(preview: UserPreview) -> Self {
        AnyProfile::UserPreview(preview)
    }
}

pub trait IntoAny {
    fn into_any(self) -> AnyProfile;
}

impl<T: Into<AnyProfile>> IntoAny for T {
    fn into_any(self) -> AnyProfile {
        self.into()
    }
}

pub fn window_title(room: Option<DePlaceRoom>, server: ActiveServer) -> String {
    let room_name = room.as_ref().map(|r| r.displayname());
    let server_name = server.as_server().map(|s| s.displayname());

    match (room_name, server_name) {
        (Some(room_name), Some(server_name)) => format!("#{} | {}", room_name, server_name),
        (Some(room_name), None) => format!("@{} - {APP_HUMAN_NAME}", room_name),
        (None, Some(server_name)) => format!("{} - {APP_HUMAN_NAME}", server_name),
        (None, None) => APP_HUMAN_NAME.to_string(),
    }
}

pub fn big_thumbnail_settings() -> MediaThumbnailSettings {
    MediaThumbnailSettings::new(uint!(100), uint!(100))
}

pub fn medium_thumbnail_settings() -> MediaThumbnailSettings {
    MediaThumbnailSettings::new(uint!(50), uint!(50))
}

pub fn small_thumbnail_settings() -> MediaThumbnailSettings {
    MediaThumbnailSettings::new(uint!(25), uint!(25))
}

pub fn big_thumbnail_format() -> MediaFormat {
    MediaFormat::Thumbnail(big_thumbnail_settings())
}

pub fn medium_thumbnail_format() -> MediaFormat {
    MediaFormat::Thumbnail(medium_thumbnail_settings())
}

pub fn small_thumbnail_format() -> MediaFormat {
    MediaFormat::Thumbnail(small_thumbnail_settings())
}

pub fn thumbnail_format(width: u64, height: u64) -> MediaFormat {
    MediaFormat::Thumbnail(MediaThumbnailSettings::new(
        UInt::new_saturating(width),
        UInt::new_saturating(height),
    ))
}
