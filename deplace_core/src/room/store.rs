use std::{cmp::Reverse, collections::HashMap, sync::Arc, time::Instant};

use dashmap::{DashMap, mapref::entry::Entry};
use futures::{StreamExt, future::join_all};
use matrix_sdk::{Client, Room, RoomState, room::ParentSpace};
use ruma::{
    MilliSecondsSinceUnixEpoch, OwnedRoomId, RoomId, UserId,
    events::space::child::{OriginalSyncSpaceChildEvent, SpaceChildEventContent},
};
use tokio::sync::watch::{self, Receiver};

use crate::{
    Shared, call::CallParticipantHandle, matrix_api::account_data::ServerOrderContent,
    media::cache::ImageCache, member::ProfileStore, settings::Settings, state::UserDevice,
};

use super::{
    DePlaceRoom, DePlaceRoomType,
    hierarchy::{ChildOrder, SpaceHierarchy},
};

pub type RoomMap = DashMap<OwnedRoomId, DePlaceRoom>;

pub struct RoomStore {
    client: Client,
    handle: tokio::runtime::Handle,
    profile_store: Arc<ProfileStore>,
    own_device: Arc<UserDevice>,
    own_handle: CallParticipantHandle,

    cache: Arc<ImageCache>,

    room_map: RoomMap,

    home_rooms: Arc<Shared<Vec<DePlaceRoom>>>,
    hierarchy: Arc<Shared<SpaceHierarchy>>,
    pub(crate) changed: watch::Sender<()>,

    send_typing_notice: Receiver<bool>,
}

impl RoomStore {
    pub async fn new(
        client: &Client,
        profile_store: Arc<ProfileStore>,
        last_server_order: ServerOrderContent,
        own_device: Arc<UserDevice>,
        cache: Arc<ImageCache>,
        handle: tokio::runtime::Handle,
        settings: &Settings,
    ) -> Self {
        let rooms = client.rooms();
        let own_handle = CallParticipantHandle::default();
        own_handle
            .participant
            .change(|p| p.encryption = crate::call::CallEncryptionState::Ok);

        let send_typing_notice = settings.send_typing_indicators.watch();

        let room_map = rooms
            .iter()
            .map(|r| {
                (
                    r.room_id().to_owned(),
                    DePlaceRoom::new(
                        r,
                        &profile_store,
                        own_device.clone(),
                        own_handle.clone(),
                        &cache,
                        true,
                        handle.clone(),
                        send_typing_notice.clone(),
                    ),
                )
            })
            .collect();

        let dm_rooms: Vec<Room> = rooms.iter().filter(|r| r.is_dm()).cloned().collect();
        let invited_rooms: Vec<Room> = rooms
            .iter()
            .filter(|r| r.state() == RoomState::Invited)
            .cloned()
            .collect();

        let store = Self {
            client: client.clone(),
            handle: tokio::runtime::Handle::current(),
            profile_store,
            room_map,
            own_device,
            own_handle,
            cache,
            home_rooms: Arc::new(Shared::new(Vec::new())),
            hierarchy: Arc::new(Shared::new(SpaceHierarchy::new(last_server_order))),
            changed: watch::channel(()).0,
            send_typing_notice,
        };
        for room in invited_rooms {
            store.spawn_room_type_fix(room.clone());
            store.spawn_inviter_fix(room);
        }

        store.load_hierarchy(rooms).await;

        // Awaited so DMs have their other member (name, avatar) ready before
        // the UI ever renders, instead of waiting on the slower full-room
        // background load in `spawn_initial_load`.
        join_all(
            dm_rooms
                .iter()
                .map(|room| store.profile_store.load_room_members(room)),
        )
        .await;

        store.recompute_home();
        store
    }

    /// Builds the full parent/child hierarchy for every room the client
    /// currently knows about, concurrently. Meant to be awaited once, right
    /// after construction and before the app is shown, so the hierarchy is
    /// already populated instead of trickling in room-by-room as `get_room`
    /// is called.
    async fn load_hierarchy(&self, rooms: Vec<Room>) {
        let room_count = rooms.len();
        let start = Instant::now();

        join_all(
            rooms
                .iter()
                .map(|room| apply_parent_update(&self.hierarchy, room)),
        )
        .await;

        tracing::debug!(
            "Loaded hierarchy for {room_count} rooms in {:?}",
            start.elapsed()
        );
    }

    fn spawn_room_type_fix(&self, sdk_room: Room) {
        if sdk_room.state() != RoomState::Invited {
            return;
        }
        let Some(dp_room) = self
            .room_map
            .get(sdk_room.room_id())
            .map(|e| e.value().clone())
        else {
            return;
        };
        let changed = self.changed.clone();

        self.handle.spawn(async move {
            if sdk_room.compute_is_dm().await.unwrap_or(false) {
                dp_room.set_room_type(DePlaceRoomType::Direct);
                changed.send_modify(|_| ());
            }
        });
    }

    fn spawn_inviter_fix(&self, sdk_room: Room) {
        if sdk_room.state() != RoomState::Invited {
            return;
        }
        let Some(dp_room) = self
            .room_map
            .get(sdk_room.room_id())
            .map(|e| e.value().clone())
        else {
            return;
        };
        let profile_store = self.profile_store.clone();
        let changed = self.changed.clone();

        self.handle.spawn(async move {
            let Ok(Some(own_member)) = sdk_room.get_member_no_sync(sdk_room.own_user_id()).await
            else {
                return;
            };
            let inviter_id = own_member.event().sender().to_owned();
            let inviter = profile_store.get_member(sdk_room.room_id(), &inviter_id);

            dp_room.update_info(|info| info.set_inviter(inviter.clone()));
            changed.send_modify(|_| ());
        });
    }

    fn spawn_room_load(&self, dp_room: DePlaceRoom) {
        let hierarchy = self.hierarchy.clone();
        let room = dp_room.room.clone();

        self.handle.spawn(async move {
            apply_parent_update(&hierarchy, &room).await;
        });
    }

    /// Re-fetches `room_id`'s parent spaces and applies them to the
    /// hierarchy. Called on initial room load, and should also be called
    /// whenever an `m.space.child`/`m.space.parent` state event comes in for
    /// a room, since the hierarchy isn't kept live by anything else.
    pub(crate) async fn refresh_hierarchy(&self, room_id: &RoomId) {
        let Some(room) = self.client.get_room(room_id) else {
            return;
        };

        apply_parent_update(&self.hierarchy, &room).await;
    }

    pub fn get_room_by_id(&self, room_id: &RoomId) -> Option<DePlaceRoom> {
        self.get_room_with_if_created(room_id).map(|(room, _)| room)
    }

    pub(crate) fn get_room_with_if_created(&self, room_id: &RoomId) -> Option<(DePlaceRoom, bool)> {
        if let Some(room) = self.room_map.get(room_id) {
            return Some((room.clone(), false));
        }

        let sdk_room = self.client.get_room(room_id)?;
        let (room, created) = self.insert_sdk_room(&sdk_room);

        if created {
            self.spawn_room_load(room.clone());
        }

        Some((room, created))
    }

    pub(crate) fn get_room_from_room(&self, sdk_room: &Room) -> DePlaceRoom {
        if let Some(room) = self.room_map.get(sdk_room.room_id()) {
            return room.clone();
        }

        let (room, created) = self.insert_sdk_room(sdk_room);

        if created {
            self.spawn_room_load(room.clone());
        }

        room
    }

    /// Inserts an already-resolved SDK `Room` into the map, without going
    /// through `client.get_room`. Used when a caller (e.g. `create_dm`)
    /// already has the `Room` in hand and a re-lookup would be redundant.
    fn insert_sdk_room(&self, sdk_room: &Room) -> (DePlaceRoom, bool) {
        if let Some(room) = self.room_map.get(sdk_room.room_id()) {
            return (room.clone(), false);
        }

        let (room, created) = match self.room_map.entry(sdk_room.room_id().to_owned()) {
            Entry::Occupied(e) => (e.get().clone(), false),
            Entry::Vacant(e) => {
                let room = DePlaceRoom::new(
                    sdk_room,
                    &self.profile_store,
                    self.own_device.clone(),
                    self.own_handle.clone(),
                    &self.cache,
                    false,
                    self.handle.clone(),
                    self.send_typing_notice.clone(),
                );
                e.insert(room.clone());
                (room, true)
            }
        };

        if created {
            self.spawn_room_type_fix(sdk_room.clone());
            self.spawn_inviter_fix(sdk_room.clone());
        }

        (room, created)
    }

    pub async fn create_dm(&self, user_id: &UserId) -> Option<DePlaceRoom> {
        let sdk_room = match self.client.create_dm(user_id).await {
            Ok(room) => room,
            Err(e) => {
                tracing::error!("Failed to create DM: {e}");
                return None;
            }
        };
        let (room, created) = self.insert_sdk_room(&sdk_room);

        if created {
            self.profile_store.load_room_members(&sdk_room).await;

            // The invitee's m.room.member event may not have synced into the
            // local store yet (we just sent the invite), so `load_room_members`
            // above can come back without them. Seed a stub for the invited
            // user ourselves -- we already know their id -- so `other_dm_member`
            // has someone to show right away; the real profile fills in once
            // the background load in `get_member` resolves.
            self.profile_store.get_member(sdk_room.room_id(), user_id);
            self.profile_store
                .get_members(sdk_room.room_id())
                .recalculate();

            self.recompute_home();

            self.spawn_room_load(room.clone());
        }

        Some(room)
    }

    /// Returns the existing DM room with `user_id`, if any
    pub fn get_dm_room(&self, user_id: &UserId) -> Option<DePlaceRoom> {
        self.home_rooms
            .get()
            .iter()
            .find(|room| {
                room.other_dm_member()
                    .is_some_and(|m| m.user_id() == user_id)
            })
            .cloned()
    }

    pub fn get_all_rooms(&self) -> Vec<DePlaceRoom> {
        let mut rooms: Vec<DePlaceRoom> = self.room_map.iter().map(|e| e.value().clone()).collect();
        rooms.sort_by(|a, b| a.room_id_ref().cmp(b.room_id_ref()));
        rooms
    }

    pub fn home_rooms(&self) -> Arc<Vec<DePlaceRoom>> {
        self.home_rooms.get()
    }

    /// Whether `room` should be part of the cached DM list: either an actual
    /// DM, or an orphaned room that isn't in any space (and isn't a space
    /// itself). Shared with the sync handlers, which need the same check to
    /// decide whether an incoming update requires a `recompute_dms`.
    pub(crate) fn belongs_in_home_list(&self, room: &Room) -> bool {
        if !matches!(
            room.state(),
            RoomState::Joined | RoomState::Invited | RoomState::Knocked
        ) {
            return false;
        }

        if room.is_space() {
            return false;
        }

        // Invites always surface in the home list (even ones that also sit in
        // a space) so they can't be missed.
        room.is_dm()
            || room.state() == RoomState::Invited
            || !self
                .hierarchy
                .read()
                .child_to_parents
                .contains_key(room.room_id())
    }

    /// Re-scans every room the client knows about and rebuilds the cached DM
    /// list. Also doubles as the seeding mechanism now that `RoomListService`
    /// no longer drives room discovery: `get_room` inserts (and spawns a load
    /// for) any room that isn't in the map yet.
    pub fn recompute_home(&self) {
        let mut dms: Vec<(DePlaceRoom, bool, Option<MilliSecondsSinceUnixEpoch>)> = self
            .client
            .rooms()
            .into_iter()
            .filter(|room| self.belongs_in_home_list(room))
            .filter_map(|room| {
                let dp_room = self.get_room_by_id(room.room_id())?;
                let is_invite = dp_room.is_invite();
                Some((dp_room, is_invite, room.latest_event_timestamp()))
            })
            .collect();
        dms.sort_by_key(|(_, invited, timestamp)| Reverse((*invited, *timestamp)));

        self.home_rooms
            .set(dms.into_iter().map(|(room, _, _)| room).collect());
    }

    /// Whether `room_id` is in the cached home list right now.
    pub(crate) fn is_in_home_list(&self, room_id: &RoomId) -> bool {
        self.home_rooms
            .get()
            .iter()
            .any(|room| room.room_id_ref() == room_id)
    }

    pub fn servers(&self) -> Arc<Vec<OwnedRoomId>> {
        self.hierarchy.read().servers.clone()
    }

    /// Bumps on every hierarchy mutation: reordering, and any `m.space.child`
    /// structural change (room added/removed/reparented).
    pub fn hierarchy_version(&self) -> u64 {
        self.hierarchy.version()
    }

    /// Bumps whenever the cached DM list is recomputed.
    pub fn dms_version(&self) -> u64 {
        self.home_rooms.version()
    }

    pub fn get_server_of(&self, room_id: &RoomId) -> Option<DePlaceRoom> {
        let server_id = self.hierarchy.read().get_server_of(room_id)?;
        self.get_room_by_id(&server_id)
    }

    pub fn get_first_child_of(&self, parent: &RoomId) -> Option<DePlaceRoom> {
        let child_id = self.hierarchy.read().get_first_child_of(parent)?;
        self.get_room_by_id(&child_id)
    }

    pub fn get_children(&self, parent: &RoomId) -> Option<Vec<DePlaceRoom>> {
        let children = self.hierarchy.read().get_children(parent);
        if children.is_empty() {
            return None;
        }
        Some(
            children
                .iter()
                .filter_map(|id| self.get_room_by_id(id))
                .collect(),
        )
    }

    pub fn get_all_children(&self, parent: &RoomId) -> Vec<DePlaceRoom> {
        self.hierarchy
            .read()
            .get_all_children(parent)
            .iter()
            .filter_map(|id| self.get_room_by_id(id))
            .collect()
    }

    pub fn reorder_servers(&self, index: usize, target_index: usize) -> ServerOrderContent {
        self.hierarchy.change(|h| {
            h.reorder_servers(index, target_index);
        });

        ServerOrderContent {
            servers: (*self.hierarchy.read().servers).clone(),
        }
    }

    pub fn own_device(&self) -> &UserDevice {
        &self.own_device
    }

    pub fn profile_store(&self) -> &Arc<ProfileStore> {
        &self.profile_store
    }
}

async fn apply_parent_update(hierarchy: &Shared<SpaceHierarchy>, room: &Room) {
    let room_id = room.room_id().to_owned();
    let is_space = room.is_space();
    let parents = fetch_parent_spaces(room, &room_id).await;

    hierarchy.change(move |h| {
        if is_space {
            h.register_space(room_id.clone());
        }
        h.update_child_parents(room_id.clone(), parents.clone());
    });
}

async fn fetch_parent_spaces(room: &Room, room_id: &RoomId) -> HashMap<OwnedRoomId, ChildOrder> {
    // Invites only carry stripped state, which doesn't include
    // `m.space.parent`, so `parent_spaces()` would come back empty. Fall back
    // to the other direction: any joined space that lists this room via
    // `m.space.child`.
    if room.state() == RoomState::Invited {
        return fetch_parent_spaces_from_joined(room, room_id).await;
    }

    let stream = match room.parent_spaces().await {
        Ok(stream) => stream,
        Err(e) => {
            tracing::error!("Failed to get parent spaces for {room_id}: {e}");
            return HashMap::new();
        }
    };

    let mut parents = HashMap::new();

    for res in stream.collect::<Vec<_>>().await {
        let parent_room = match res {
            Ok(ParentSpace::Reciprocal(room)) => room,
            Err(e) => {
                tracing::error!("Failed to get parent space for {room_id}: {e}");
                continue;
            }
            _ => continue,
        };

        let original_event = match parent_room
            .get_state_event_static_for_key::<SpaceChildEventContent, _>(room_id)
            .await
        {
            Ok(child) => child.and_then(|raw| match raw.deserialize() {
                Ok(child) => child.as_sync().cloned(),
                Err(e) => {
                    tracing::error!("Failed to deserialize child event: {e}");
                    None
                }
            }),
            Err(e) => {
                tracing::error!("Failed to get child event for {room_id}: {e}");
                None
            }
        }
        .and_then(|v| v.as_original().cloned());

        parents.insert(
            parent_room.room_id().to_owned(),
            child_order(original_event),
        );
    }

    parents
}

/// Finds parents by scanning every joined space for an `m.space.child` event
/// keyed by `room_id`. Used for rooms whose own state we can't read yet.
async fn fetch_parent_spaces_from_joined(
    room: &Room,
    room_id: &RoomId,
) -> HashMap<OwnedRoomId, ChildOrder> {
    let spaces = room.client().joined_space_rooms();

    let results = join_all(spaces.iter().map(|space| async move {
        let event = match space
            .get_state_event_static_for_key::<SpaceChildEventContent, _>(room_id)
            .await
        {
            Ok(Some(raw)) => match raw.deserialize() {
                Ok(ev) => ev.as_sync().and_then(|v| v.as_original().cloned()),
                Err(e) => {
                    tracing::error!("Failed to deserialize child event: {e}");
                    None
                }
            },
            Ok(None) => None,
            Err(e) => {
                tracing::error!("Failed to get child event for {room_id}: {e}");
                None
            }
        }?;

        // An `m.space.child` with no `via` means the child was removed.
        if event.content.via.is_empty() {
            return None;
        }

        Some((space.room_id().to_owned(), child_order(Some(event))))
    }))
    .await;

    results.into_iter().flatten().collect()
}

fn child_order(event: Option<OriginalSyncSpaceChildEvent>) -> ChildOrder {
    ChildOrder {
        order: event
            .as_ref()
            .and_then(|v| v.content.order.clone())
            .map(|o| o.to_string()),
        origin_server_ts: event.map(|v| v.origin_server_ts),
    }
}
