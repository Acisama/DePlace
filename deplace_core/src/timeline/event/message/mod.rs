use std::{
    cmp::Reverse,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::Arc,
    time::SystemTime,
};

use content::MessageContent;
use indexmap::IndexMap;
use matrix_sdk_ui::timeline::{
    EventTimelineItem, MsgLikeContent, ReactionsByKeyBySender, TimelineEventItemId,
};
use ruma::{OwnedEventId, RoomId, UserId};

use crate::{Member, member::ProfileStore, state::AppState};

use super::{TimeStamp, TimelineEventId};

pub type ReactionInfoMap = Arc<IndexMap<Arc<String>, (bool, Vec<Member>)>>;

pub mod content;
pub mod reply;

#[derive(Debug)]
pub struct Message {
    pub(crate) id: u64,
    pub(crate) sender: Member,
    pub(crate) timestamp: TimeStamp,
    content: MessageContent,

    reactions: Option<ReactionInfoMap>,
    read_by: Vec<(Member, Arc<String>)>,

    source: Option<Arc<String>>,

    event_id: Option<Arc<OwnedEventId>>,
    identifier: Arc<TimelineEventItemId>,

    is_highlighted: bool,
    contains_only_emojis: bool,
    is_edited: bool,
    is_sent: bool,

    is_editable: bool,
    can_be_replied_to: bool,

    is_own: bool,

    copyable_text: Option<Arc<String>>,

    content_hash: u64,
}

impl Message {
    pub(crate) fn sender_id(&self) -> &UserId {
        &self.sender.user_id
    }

    pub(crate) fn event_id(&self) -> Option<&Arc<OwnedEventId>> {
        self.event_id.as_ref()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_msglike(
        id: u64,
        m: &MsgLikeContent,
        timestamp: TimeStamp,
        source: Option<Arc<String>>,
        event: &EventTimelineItem,
        room_id: &RoomId,
        own_user_id: &UserId,
        state: &AppState,
        event_id: Option<Arc<OwnedEventId>>,
    ) -> Self {
        let mut receipts: Vec<_> = event.read_receipts().iter().collect();
        receipts.sort_by_key(|(_, receipt)| Reverse(receipt.ts));
        let identifier = Arc::new(event.identifier());

        let read_by: Vec<(Member, Arc<String>)> = receipts
            .into_iter()
            .map(|(user_id, _)| {
                (
                    state.profile_store_ref().get_member(room_id, user_id),
                    Arc::new(format!("read-ny:{identifier:?}:{user_id}")),
                )
            })
            .collect();

        let reactions = convert_reactions(
            event.reactions(),
            own_user_id,
            state.profile_store_ref(),
            room_id,
        );

        let is_sent = event.send_state().is_none();

        let content = MessageContent::from_msglike(&m.kind, room_id, state);
        let copyable_text = content.copyable_text();

        let is_highlighted = event.is_highlighted();
        let contains_only_emojis = event.contains_only_emojis();
        let is_edited = m.as_message().is_some_and(|m| m.is_edited());

        let content_hash = {
            let mut hasher = DefaultHasher::new();
            content.hash(&mut hasher);
            hash_reactions(&reactions, &mut hasher);
            read_by.hash(&mut hasher);
            source.hash(&mut hasher);
            event_id.hash(&mut hasher);
            is_highlighted.hash(&mut hasher);
            contains_only_emojis.hash(&mut hasher);
            is_edited.hash(&mut hasher);
            is_sent.hash(&mut hasher);
            copyable_text.hash(&mut hasher);
            timestamp.hash(&mut hasher);
            hasher.finish()
        };

        Message {
            id,
            sender: state
                .profile_store_ref()
                .get_member(room_id, event.sender()),
            timestamp,

            content,

            reactions,
            read_by,

            source,
            event_id,

            identifier,
            is_highlighted,
            contains_only_emojis,
            is_edited,
            is_sent,
            is_editable: event.is_editable(),
            can_be_replied_to: event.can_be_replied_to(),
            is_own: event.is_own(),
            copyable_text,

            content_hash,
        }
    }

    pub fn is_own(&self) -> bool {
        self.is_own
    }

    pub fn is_editable(&self) -> bool {
        self.is_editable
    }

    pub fn can_be_replied_to(&self) -> bool {
        self.can_be_replied_to
    }

    pub fn copyable_text(&self) -> Option<Arc<String>> {
        self.copyable_text.clone()
    }

    pub fn identifier(&self) -> Arc<TimelineEventItemId> {
        self.identifier.clone()
    }

    pub fn identifier_ref(&self) -> &TimelineEventItemId {
        &self.identifier
    }

    pub fn read_by(&self) -> &[(Member, Arc<String>)] {
        &self.read_by
    }

    pub fn is_highlighted(&self) -> bool {
        self.is_highlighted
    }

    pub fn is_edited(&self) -> bool {
        self.is_edited
    }

    pub fn sender(&self) -> &Member {
        &self.sender
    }

    pub fn timestamp(&self) -> TimeStamp {
        self.timestamp
    }

    pub fn reactions(&self) -> Option<&ReactionInfoMap> {
        self.reactions.as_ref()
    }

    pub fn content(&self) -> &MessageContent {
        &self.content
    }

    pub fn is_local_echo(&self) -> bool {
        !self.is_sent
    }

    pub fn contains_only_emojis(&self) -> bool {
        self.contains_only_emojis
    }

    pub fn source(&self) -> Option<Arc<String>> {
        self.source.clone()
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn timeline_id(&self) -> TimelineEventId {
        TimelineEventId::Number(self.id)
    }
}

impl Hash for Message {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.content_hash.hash(state);
        // Live, so a display name/color change still invalidates the render
        // cache even though `content_hash` was computed once at construction.
        self.sender.hash_selective(state, false, true, true);
    }
}

// `IndexMap` doesn't implement `Hash` (its `PartialEq` is order-independent),
// so the reactions map is hashed by hand, in iteration order.
fn hash_reactions<H: Hasher>(reactions: &Option<ReactionInfoMap>, state: &mut H) {
    match reactions {
        None => 0u8.hash(state),
        Some(map) => {
            1u8.hash(state);
            map.len().hash(state);
            for (reaction, (contains_own, members)) in map.iter() {
                reaction.hash(state);
                contains_own.hash(state);
                members.hash(state);
            }
        }
    }
}

fn convert_reactions(
    reactions: &ReactionsByKeyBySender,
    own_user_id: &UserId,
    profile_store: &ProfileStore,
    room_id: &RoomId,
) -> Option<ReactionInfoMap> {
    if reactions.is_empty() {
        return None;
    }

    let mut reactions: IndexMap<String, (bool, Vec<Member>, Option<SystemTime>)> = reactions
        .iter()
        .map(|(reaction, reactors)| {
            let mut oldest_time = None;
            let mut contains_own = false;

            let mut reactors: IndexMap<Member, SystemTime> = reactors
                .iter()
                .map(|(id, info)| {
                    let timestamp = info.timestamp.to_system_time();

                    if timestamp > oldest_time {
                        oldest_time = timestamp;
                    }
                    if id == own_user_id {
                        contains_own = true;
                    }

                    (
                        profile_store.get_member(room_id, id),
                        timestamp.unwrap_or(SystemTime::now()),
                    )
                })
                .collect();

            reactors.sort_by_key(|_, t| *t);

            (
                reaction.clone(),
                (
                    contains_own,
                    reactors.into_iter().map(|(m, _)| m).collect(),
                    oldest_time,
                ),
            )
        })
        .collect();

    reactions.sort_by_key(|_, (_, _, t)| *t);

    Some(Arc::new(
        reactions
            .into_iter()
            .map(|(k, (b, v, _))| (Arc::new(k), (b, v)))
            .collect(),
    ))
}
