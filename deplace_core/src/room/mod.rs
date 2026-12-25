use std::{
    hash::{Hash, Hasher},
    ops::Deref,
    sync::Arc,
    time::SystemTime,
};

use live::RoomLive;
use matrix_sdk::Room;
use ruma::{OwnedRoomId, RoomId, UserId};
use tokio::sync::watch::Receiver;

use crate::{
    ProfileLike, Shared,
    call::{CallConnectionState, CallParticipantHandle, RoomCall},
    media::{ProfileAvatars, cache::ImageCache},
    member::{Member, ProfileStore, room::RoomMembers},
    polyicon::PolyIcon,
    state::UserDevice,
};

pub mod call;
pub mod hierarchy;
pub mod info;
pub mod live;
pub mod notifications;
pub mod store;

use info::{OwnRoomState, RoomInfo};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum DePlaceRoomType {
    Direct,
    Space,
    Call,
    #[default]
    Standard,
}

impl DePlaceRoomType {
    pub fn new(room: &Room) -> Self {
        if room.is_dm() {
            Self::Direct
        } else if room.is_space() {
            Self::Space
        } else if room.is_call() {
            Self::Call
        } else {
            Self::Standard
        }
    }

    pub fn is_direct(&self) -> bool {
        matches!(self, DePlaceRoomType::Direct)
    }

    pub fn is_space(&self) -> bool {
        matches!(self, DePlaceRoomType::Space)
    }

    pub fn is_call(&self) -> bool {
        matches!(self, DePlaceRoomType::Call)
    }

    pub fn is_standard(&self) -> bool {
        matches!(self, DePlaceRoomType::Standard)
    }
}

#[derive(Clone)]
pub struct DePlaceRoom {
    inner: Arc<DePlaceRoomInner>,
}

impl Hash for DePlaceRoom {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash_all(state);
    }
}

impl PartialEq for DePlaceRoom {
    fn eq(&self, other: &Self) -> bool {
        self.room_id == other.room_id
    }
}

impl Deref for DePlaceRoom {
    type Target = DePlaceRoomInner;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

pub struct DePlaceRoomInner {
    pub room: Room,
    pub(crate) room_id: Arc<OwnedRoomId>,
    pub(crate) polyicon: PolyIcon,
    room_type: Shared<DePlaceRoomType>,
    pub(crate) info: Shared<RoomInfo>,
    pub(crate) live: Shared<RoomLive>,
    pub(crate) members: Arc<RoomMembers>,
    pub(crate) call: Arc<RoomCall>,

    pub(crate) own_handle: CallParticipantHandle,
    pub(crate) tokio_handle: tokio::runtime::Handle,
    send_typing_notice: Receiver<bool>,
}

impl std::fmt::Debug for DePlaceRoom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DePlaceRoom")
            .field("room_id", &self.room_id)
            .field("room_type", &*self.room_type.read())
            .finish()
    }
}

impl DePlaceRoom {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        room: &Room,
        profile_store: &ProfileStore,
        own_device: Arc<UserDevice>,
        own_handle: CallParticipantHandle,
        cache: &ImageCache,
        eagerly_load: bool,
        handle: tokio::runtime::Handle,
        send_typing_notice: Receiver<bool>,
    ) -> Self {
        let room_id = room.room_id();
        let members = profile_store.get_members(room_id);

        Self {
            inner: Arc::new(DePlaceRoomInner {
                polyicon: PolyIcon::from(room_id.as_str()),
                room_id: Arc::new(room_id.to_owned()),
                room: room.clone(),
                room_type: Shared::new(DePlaceRoomType::new(room)),
                info: Shared::new(RoomInfo::new(room, cache, eagerly_load)),
                live: Shared::new(RoomLive::new(room)),
                members,
                call: Arc::new(RoomCall::new(own_device, own_handle.clone())),
                own_handle,
                tokio_handle: handle,
                send_typing_notice,
            }),
        }
    }

    pub fn hash_selective<H: Hasher>(
        &self,
        state: &mut H,
        info: bool,
        live: bool,
        members: bool,
        call: bool,
    ) {
        self.room_id.hash(state);
        self.room_type.read().hash(state);

        if members {
            self.members.hash(state);
        }
        if info {
            self.info.version().hash(state);
        }
        if live {
            self.live.version().hash(state);
        }
        if call {
            self.call.members.read().hash(state);
            self.call.join_progress.get().hash(state);
            self.call
                .active
                .read()
                .as_ref()
                .as_ref()
                .map(|l| l.own_connection())
                .hash(state);
        }
    }

    pub fn hash_all<H: Hasher>(&self, state: &mut H) {
        self.hash_selective(state, true, true, true, true);
    }

    pub fn room_id_ref(&self) -> &RoomId {
        &self.room_id
    }

    pub fn room_id(&self) -> Arc<OwnedRoomId> {
        self.room_id.clone()
    }

    pub fn own_user_id(&self) -> &UserId {
        self.room.own_user_id()
    }

    pub fn info(&self) -> Arc<RoomInfo> {
        self.info.get()
    }

    pub fn live(&self) -> Arc<RoomLive> {
        self.live.get()
    }

    pub(crate) fn update_info(&self, f: impl Fn(&mut RoomInfo)) {
        self.info.change(f);
    }

    pub(crate) fn update_live_if_modified(&self, f: impl Fn(&mut RoomLive)) {
        self.live.change_if_modified(f);
    }

    /// Locally clears the room's notification counts, without touching the
    /// server. Used right after the frontend itself sent its read indication,
    /// so unread badges don't flash up until the next sync
    /// confirms the receipts.
    pub fn clear_notification_counts(&self) {
        self.update_live_if_modified(|live| live.notification_counts = Default::default());
    }

    pub fn members_ref(&self) -> &RoomMembers {
        &self.members
    }

    pub fn members(&self) -> Arc<RoomMembers> {
        self.members.clone()
    }

    /// The other party in a DM, read live off the current member list rather
    /// than cached at room-creation time - members load in asynchronously,
    /// so a one-shot snapshot would almost always see an empty list.
    pub fn other_dm_member(&self) -> Option<Member> {
        if !self.room_type.read().is_direct() {
            return None;
        }
        self.members.get_first_other(self.room.own_user_id())
    }

    pub fn room_type(&self) -> DePlaceRoomType {
        *self.room_type.read().clone()
    }

    /// Corrects the room's cached type once we have enough information to
    /// know for sure (e.g. an invite's stripped member event has been
    /// fetched, which `DePlaceRoomType::new`'s sync check can miss).
    pub(crate) fn set_room_type(&self, room_type: DePlaceRoomType) {
        self.room_type.set_if_modified(room_type);
    }

    pub fn avatars(&self) -> Option<ProfileAvatars> {
        self.info.read().avatars()
    }

    pub fn get_input_placeholder(&self) -> String {
        if let Some(member) = self.other_dm_member() {
            format!("@{}", member.displayname())
        } else {
            format!("#{}", self.displayname())
        }
    }

    pub fn is_dm(&self) -> bool {
        self.room_type.read().is_direct()
    }

    pub(crate) fn raw_displaystring_lowercase(&self) -> Option<String> {
        self.info
            .read()
            .display_name
            .clone()
            .map(|s| s.to_lowercase())
    }

    pub fn call(&self) -> &RoomCall {
        &self.call
    }

    pub fn has_call(&self) -> bool {
        self.call().call_participants_count() > 0
    }

    pub fn any_is_screensharing(&self) -> bool {
        self.has_call()
            && self
                .call
                .members
                .read()
                .members
                .iter()
                .any(|m| m.is_screensharing())
    }

    pub fn call_started_at(&self) -> Option<SystemTime> {
        self.call
            .active
            .read()
            .as_ref()
            .as_ref()
            .map(|r| r.started_at())
    }

    pub fn call_connection(&self) -> Option<CallConnectionState> {
        self.call
            .active
            .read()
            .as_ref()
            .as_ref()
            .map(|r| *r.own_connection())
    }

    pub fn is_invite(&self) -> bool {
        self.is_invited_by().is_some()
    }

    /// Returns the member who invited us into this room, if known, if this room is an invited room.
    pub fn is_invited_by(&self) -> Option<Option<Member>> {
        if let OwnRoomState::Invited(member) = &self.info.read().room_state {
            Some(member.clone())
        } else {
            None
        }
    }

    pub async fn join(&self) -> bool {
        if let Err(e) = self.room.join().await {
            tracing::error!("Failed to join room: {e}");
            return false;
        }
        true
    }

    pub fn spawn_join(&self) {
        let room = self.clone();
        self.tokio_handle.spawn(async move {
            room.join().await;
        });
    }

    pub async fn leave(&self) -> bool {
        if let Err(e) = self.room.leave().await {
            tracing::error!("Failed to leave room: {e}");
            return false;
        }
        true
    }

    pub fn spawn_leave(&self) {
        let room = self.clone();
        self.tokio_handle.spawn(async move {
            room.leave().await;
        });
    }

    /// Spawns a task to send a typing notice to the room, if enabled by the settings
    pub fn send_typing_notice(&self, typing: bool) {
        if !*self.send_typing_notice.borrow() {
            return;
        }

        let clone = self.clone();
        self.tokio_handle.spawn(async move {
            if let Err(e) = clone.room.typing_notice(typing).await {
                tracing::error!("Failed to send typing notice: {e}");
            }
        });
    }
}
