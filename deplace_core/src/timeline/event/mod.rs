use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    sync::Arc,
    time::SystemTime,
};

use matrix_sdk_ui::timeline::{EventTimelineItem, TimelineDetails, TimelineUniqueId};
use message::{Message, reply::ReplyToDetails};
use rtc::RtcNotification;
use ruma::{MilliSecondsSinceUnixEpoch, OwnedEventId, OwnedUserId, RoomId};
use system::SystemEvent;

use crate::{Member, state::AppState};

pub mod convert;
pub mod message;
pub mod rtc;
pub mod system;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimelineEventId {
    Number(u64),
    ReadMarker,
    TimelineStart,
}

/// Interns `TimelineUniqueId`s into small, `Copy` `u64`s, stable for the
/// lifetime of the timeline: once an id has been assigned a number, it keeps
/// it forever (the counter only ever grows, never reused/reset).
#[derive(Default)]
pub(crate) struct NumericIdInterner {
    next: u64,
    ids: HashMap<TimelineUniqueId, u64>,
}

impl NumericIdInterner {
    pub(crate) fn intern(&mut self, id: &TimelineUniqueId) -> u64 {
        if let Some(&n) = self.ids.get(id) {
            return n;
        }
        let n = self.next;
        self.next += 1;
        self.ids.insert(id.clone(), n);
        n
    }
}

#[derive(Debug, Clone, Hash)]
pub struct FailedToParseMessageLike {
    id: u64,
    event_type: Arc<String>,
    error: Arc<String>,
}

impl FailedToParseMessageLike {
    pub fn event_type(&self) -> &Arc<String> {
        &self.event_type
    }

    pub fn error(&self) -> &Arc<String> {
        &self.error
    }
}

#[derive(Debug, Clone, Hash)]
pub struct FailedToParseState {
    id: u64,
    event_type: Arc<String>,
    state_key: Arc<String>,
    error: Arc<String>,
}

impl FailedToParseState {
    pub fn event_type(&self) -> &Arc<String> {
        &self.event_type
    }

    pub fn state_key(&self) -> &Arc<String> {
        &self.state_key
    }

    pub fn error(&self) -> &Arc<String> {
        &self.error
    }
}

/// The read receipts of a row, the newest first.
pub(crate) fn read_receipts(
    event: &EventTimelineItem,
    room_id: &RoomId,
    state: &AppState,
) -> Vec<(Member, Arc<String>)> {
    let mut receipts: Vec<_> = event.read_receipts().iter().collect();
    receipts.sort_by_key(|(_, receipt)| Reverse(receipt.ts));

    receipts
        .into_iter()
        .map(|(user_id, _)| {
            (
                state.profile_store_ref().get_member(room_id, user_id),
                Arc::new(format!("read-by:{room_id:?}:{user_id}")),
            )
        })
        .collect()
}

pub(crate) enum SimpleTimelineEvent {
    Message {
        message: Arc<Message>,
        replies_to: Option<Arc<Vec<ReplyToDetails>>>,
    },
    DateDivider {
        id: u64,
        date: TimeStamp,
    },
    System(Arc<SystemEvent>),
    TimelineStart,
    ReadMarker,
    FailedToParseMessageLike(Arc<FailedToParseMessageLike>),
    FailedToParseState(Arc<FailedToParseState>),
    RtcNotification(Arc<RtcNotification>),
}

#[derive(Debug, Clone, Hash)]
pub enum TimelineEvent {
    DateDivider {
        id: u64,
        date: TimeStamp,
    },
    Message {
        message: Arc<Message>,
        show_header: bool,
        replies_to: Option<Arc<Vec<ReplyToDetails>>>,
        connect_previous: bool,
        connect_next: bool,
        is_pinned: bool,
        // Receipts of the system rows below, which draw no avatars, so they
        // are shown on this message instead.
        extra_read_by: Vec<(Member, Arc<String>)>,
    },
    /// Consecutive system rows, always at least one, so `events[0]` is safe.
    System {
        events: Vec<Arc<SystemEvent>>,
        is_pinned: bool,
    },
    TimelineStart,
    ReadMarker,
    FailedToParseMessageLike(Arc<FailedToParseMessageLike>),
    FailedToParseState(Arc<FailedToParseState>),
    RtcNotification(Arc<RtcNotification>),
}

impl TimelineEvent {
    pub fn key(&self) -> TimelineEventId {
        match self {
            TimelineEvent::DateDivider { id, .. } => TimelineEventId::Number(*id),
            TimelineEvent::Message { message, .. } => TimelineEventId::Number(message.id),
            TimelineEvent::System { events, .. } => TimelineEventId::Number(events[0].id()),
            TimelineEvent::TimelineStart => TimelineEventId::TimelineStart,
            TimelineEvent::ReadMarker => TimelineEventId::ReadMarker,
            TimelineEvent::FailedToParseMessageLike(event) => TimelineEventId::Number(event.id),
            TimelineEvent::FailedToParseState(event) => TimelineEventId::Number(event.id),
            TimelineEvent::RtcNotification(rtc) => TimelineEventId::Number(rtc.id()),
        }
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                TimelineEvent::Message {
                    message: a,
                    show_header: show_a,
                    connect_previous: prev_a,
                    connect_next: next_a,
                    is_pinned: pinned_a,
                    extra_read_by: extra_a,
                    ..
                },
                TimelineEvent::Message {
                    message: b,
                    show_header: show_b,
                    connect_previous: prev_b,
                    connect_next: next_b,
                    is_pinned: pinned_b,
                    extra_read_by: extra_b,
                    ..
                },
            ) => {
                Arc::ptr_eq(a, b)
                    && show_a == show_b
                    && prev_a == prev_b
                    && next_a == next_b
                    && pinned_a == pinned_b
                    && extra_a == extra_b
            }
            (
                TimelineEvent::DateDivider { id: a, .. },
                TimelineEvent::DateDivider { id: b, .. },
            ) => a == b,
            (
                TimelineEvent::FailedToParseMessageLike(a),
                TimelineEvent::FailedToParseMessageLike(b),
            ) => a.id == b.id,
            (TimelineEvent::FailedToParseState(a), TimelineEvent::FailedToParseState(b)) => {
                a.id == b.id
            }
            (TimelineEvent::TimelineStart, TimelineEvent::TimelineStart) => true,
            (TimelineEvent::ReadMarker, TimelineEvent::ReadMarker) => true,
            (
                TimelineEvent::System {
                    events: a,
                    is_pinned: pinned_a,
                },
                TimelineEvent::System {
                    events: b,
                    is_pinned: pinned_b,
                },
            ) => {
                pinned_a == pinned_b
                    && a.len() == b.len()
                    && a.iter().zip(b).all(|(a, b)| a.id == b.id)
            }
            _ => false,
        }
    }

    pub fn event_id_ref(&self) -> Option<&Arc<OwnedEventId>> {
        match self {
            TimelineEvent::Message { message, .. } => message.event_id(),
            _ => None,
        }
    }

    pub fn event_id(&self) -> Option<Arc<OwnedEventId>> {
        self.event_id_ref().cloned()
    }

    /// The event id of any row backed by an event, so of system messages too.
    /// Used to tell how far a chat has been read.
    pub fn any_event_id(&self) -> Option<Arc<OwnedEventId>> {
        match self {
            TimelineEvent::Message { message, .. } => message.event_id().cloned(),
            TimelineEvent::System { events, .. } => events
                .last()
                .and_then(|event| event.event_id_ref().cloned()),
            _ => None,
        }
    }

    /// A small, `Copy` id for this event, stable for the lifetime of the
    /// timeline. `None` for `TimelineStart`/`ReadMarker`, which don't have an
    /// underlying `TimelineUniqueId`.
    pub fn numeric_id(&self) -> Option<u64> {
        match self.key() {
            TimelineEventId::Number(n) => Some(n),
            TimelineEventId::ReadMarker | TimelineEventId::TimelineStart => None,
        }
    }

    pub fn booleans(&self) -> (bool, bool, bool) {
        match self {
            TimelineEvent::Message { message, .. } => (
                message.is_own(),
                message.is_editable(),
                message.can_be_replied_to(),
            ),
            _ => (false, false, false),
        }
    }

    pub fn is_message(&self) -> bool {
        matches!(self, TimelineEvent::Message { .. })
    }

    pub fn as_message(&self) -> Option<Arc<Message>> {
        match self {
            TimelineEvent::Message { message, .. } => Some(message.clone()),
            _ => None,
        }
    }

    pub fn relevant_users(&self) -> Option<HashSet<Arc<OwnedUserId>>> {
        match self {
            TimelineEvent::Message {
                message,
                show_header,
                replies_to,
                extra_read_by,
                ..
            } => {
                let mut users = HashSet::new();
                if *show_header {
                    users.insert(message.sender.user_id.clone());
                }
                if let Some(replies) = replies_to {
                    for reply in replies.iter() {
                        if let TimelineDetails::Ready(event) = reply.event() {
                            users.insert(event.sender().user_id.clone());
                        }
                    }
                }
                users.extend(
                    message
                        .read_by()
                        .iter()
                        .chain(extra_read_by)
                        .map(|(member, _)| member.user_id.clone()),
                );
                Some(users)
            }
            TimelineEvent::System { events, .. } => Some(
                events
                    .iter()
                    .map(|event| event.sender().user_id.clone())
                    .collect(),
            ),
            TimelineEvent::RtcNotification(notification) => notification
                .active_members()
                .as_ref()
                .map(|members| members.iter().map(|m| m.user_id.clone()).collect()),
            _ => None,
        }
    }

    pub fn source(&self) -> Option<Arc<String>> {
        match self {
            TimelineEvent::Message { message, .. } => message.source(),
            TimelineEvent::System { events, .. } => events.last()?.source(),
            _ => None,
        }
    }

    pub fn copyable_text(&self) -> Option<Arc<String>> {
        match self {
            TimelineEvent::Message { message, .. } => message.copyable_text(),
            TimelineEvent::System { events, .. } => events.last()?.copyable_text(),
            _ => None,
        }
    }

    pub fn is_pinned(&self) -> bool {
        match self {
            TimelineEvent::System { is_pinned, .. } => *is_pinned,
            TimelineEvent::Message { is_pinned, .. } => *is_pinned,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeStamp {
    pub(crate) timestamp: SystemTime,
    pub(crate) timestamp_secs: u64,
}

impl From<MilliSecondsSinceUnixEpoch> for TimeStamp {
    fn from(timestamp: MilliSecondsSinceUnixEpoch) -> Self {
        let timestamp_millisecs: u64 = timestamp.get().into();
        let timestamp =
            SystemTime::UNIX_EPOCH + std::time::Duration::from_millis(timestamp_millisecs);
        Self {
            timestamp,
            timestamp_secs: timestamp_millisecs / 1000,
        }
    }
}

impl From<TimeStamp> for SystemTime {
    fn from(timestamp: TimeStamp) -> Self {
        timestamp.timestamp
    }
}

impl TimeStamp {
    pub(crate) fn is_within_seconds_after(&self, other: TimeStamp, seconds: u64) -> bool {
        self.timestamp_secs.saturating_sub(other.timestamp_secs) <= seconds
    }
}
