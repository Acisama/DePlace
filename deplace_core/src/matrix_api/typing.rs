use std::sync::Arc;

use matrix_sdk::{Room, event_handler::Ctx};
use ruma::events::typing::SyncTypingEvent;

use crate::{Member, state::AppState};

pub async fn handle_typing_notice(event: SyncTypingEvent, room: Room, state: Ctx<AppState>) {
    let dp_room = state.room_store_ref().get_room_from_room(&room);

    let room_id = dp_room.room_id_ref();

    let own_user_id = &state.own_device_ref().user_id;

    let profile_store = state.profile_store_ref();
    let typing: Arc<Vec<Member>> = Arc::new(
        event
            .content
            .user_ids
            .into_iter()
            .filter(|user_id| user_id != own_user_id)
            .map(|user_id| profile_store.get_member(room_id, &user_id))
            .collect(),
    );

    if dp_room
        .live
        .change_if_modified(|live| live.typing_users = typing.clone())
    {
        state.room_store_ref().changed.send_modify(|_| ());
    }
}
