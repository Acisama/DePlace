use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use super::event::{
    NumericIdInterner, SimpleTimelineEvent, TimeStamp, TimelineEvent, TimelineEventId,
    message::Message,
};
use enumset::EnumSet;
use matrix_sdk_ui::{
    eyeball_im::{Vector, VectorDiff},
    timeline::TimelineItem,
};

use ruma::{OwnedEventId, OwnedRoomId, OwnedUserId};
use tokio::sync::mpsc::UnboundedSender;

use crate::{Member, settings::SystemMessageType, state::AppState};

pub struct TimelineState {
    sender: UnboundedSender<Vec<VectorDiff<Arc<TimelineEvent>>>>,
    room_id: Arc<OwnedRoomId>,
    own_user_id: OwnedUserId,
    state: AppState,

    total_ui_events: Vector<Arc<SimpleTimelineEvent>>,
    visible: Vector<Arc<TimelineEvent>>,

    user_id_to_events: HashMap<Arc<OwnedUserId>, Vec<usize>>,

    numeric_ids: NumericIdInterner,
    system_messages_to_show: EnumSet<SystemMessageType>,
    pinned_event_ids: HashSet<OwnedEventId>,
}

impl TimelineState {
    pub fn new(
        sender: UnboundedSender<Vec<VectorDiff<Arc<TimelineEvent>>>>,
        room_id: Arc<OwnedRoomId>,
        own_user_id: OwnedUserId,
        state: AppState,
    ) -> Self {
        Self {
            sender,
            room_id,
            own_user_id,
            state,

            total_ui_events: Vector::new(),
            visible: Vector::new(),

            user_id_to_events: HashMap::new(),
            system_messages_to_show: EnumSet::new(),
            pinned_event_ids: HashSet::new(),
            numeric_ids: NumericIdInterner::default(),
        }
    }

    /// Returns the event ids of any replies among `initial` whose target
    /// hasn't loaded yet, so the caller can fetch them -- see
    /// `missing_reply_event_id`.
    pub fn initialize(&mut self, initial: Vec<Arc<TimelineItem>>) -> Vec<OwnedEventId> {
        let mut missing_replies = Vec::new();
        for item in initial.into_iter() {
            if let Some(event_id) = missing_reply_event_id(&item) {
                missing_replies.push(event_id);
            }
            let event = SimpleTimelineEvent::from_sdk(
                item,
                &self.room_id,
                &self.own_user_id,
                &mut self.numeric_ids,
                &self.state,
            );
            self.total_ui_events.push_back(Arc::new(event));
        }
        missing_replies
    }

    pub fn set_system_messages(&mut self, system_messages_to_show: EnumSet<SystemMessageType>) {
        self.system_messages_to_show = system_messages_to_show;
    }

    pub fn update_member(&mut self, user_id: Arc<OwnedUserId>) {
        if let Some(event_indices) = self.user_id_to_events.get_mut(&user_id) {
            let diffs = event_indices
                .iter()
                .map(|index| VectorDiff::Set {
                    index: *index,
                    value: self.visible[*index].clone(),
                })
                .collect();
            self.send(diffs);
        }
    }

    pub fn set_pinned_event_ids(&mut self, pinned_event_ids: Vec<OwnedEventId>) {
        self.pinned_event_ids = pinned_event_ids.into_iter().collect();
    }

    /// Returns the event ids of any replies among `diffs` whose target
    /// hasn't loaded yet, so the caller can fetch them
    pub fn apply_vector_diffs(
        &mut self,
        diffs: Vec<VectorDiff<Arc<TimelineItem>>>,
    ) -> Vec<OwnedEventId> {
        let mut missing_replies = Vec::new();
        for diff in diffs {
            diff.map(|item| {
                if let Some(event_id) = missing_reply_event_id(&item) {
                    missing_replies.push(event_id);
                }
                Arc::new(SimpleTimelineEvent::from_sdk(
                    item,
                    &self.room_id,
                    &self.own_user_id,
                    &mut self.numeric_ids,
                    &self.state,
                ))
            })
            .apply(&mut self.total_ui_events);
        }
        missing_replies
    }

    pub fn build_visible(&self) -> Vector<Arc<TimelineEvent>> {
        let mut visible = Vec::new();
        // The anchor message of the run of consecutive, same-sender messages
        let mut current_run: Option<(Arc<Message>, TimeStamp)> = None;

        // Receipts of system rows, keyed by the message that draws them.
        let mut extra_read_by: HashMap<u64, Vec<(Member, Arc<String>)>> = HashMap::new();
        // The message above, a system row hands its receipts to it.
        let mut message_above: Option<&Arc<Message>> = None;

        for event in self.total_ui_events.iter() {
            match event.as_ref() {
                SimpleTimelineEvent::Message { message, .. } => message_above = Some(message),
                SimpleTimelineEvent::System(system) => {
                    if system.read_by().is_empty() {
                        continue;
                    }
                    let Some(message) = message_above else {
                        continue;
                    };

                    let extra = extra_read_by.entry(message.id).or_default();
                    for receipt in system.read_by() {
                        let known = message
                            .read_by()
                            .iter()
                            .chain(extra.iter())
                            .any(|(member, _)| member.user_id == receipt.0.user_id);

                        if !known {
                            extra.push(receipt.clone());
                        }
                    }
                }
                _ => {}
            }
        }

        let filtered_events: Vec<&Arc<SimpleTimelineEvent>> = self
            .total_ui_events
            .iter()
            .filter(|event| {
                if let SimpleTimelineEvent::System(system) = event.as_ref() {
                    system.should_show(self.system_messages_to_show)
                } else {
                    true
                }
            })
            .collect();

        // A day that holds nothing but system messages gets no divider, those
        // messages join the block above, but only when the day above ended on a
        // system message.
        let mut above_ends_on_system = vec![false; filtered_events.len()];
        let mut last_was_system = false;

        for (index, event) in filtered_events.iter().enumerate() {
            above_ends_on_system[index] = last_was_system;

            match event.as_ref() {
                SimpleTimelineEvent::System(_) => last_was_system = true,
                SimpleTimelineEvent::ReadMarker => {}
                _ => last_was_system = false,
            }
        }

        let mut system_only_day = vec![false; filtered_events.len()];
        let mut only_system_since_divider = true;

        for (index, event) in filtered_events.iter().enumerate().rev() {
            match event.as_ref() {
                SimpleTimelineEvent::DateDivider { .. } => {
                    system_only_day[index] =
                        only_system_since_divider && above_ends_on_system[index];
                    only_system_since_divider = true;
                }
                SimpleTimelineEvent::System(_) | SimpleTimelineEvent::ReadMarker => {}
                _ => only_system_since_divider = false,
            }
        }

        let curr_iter = filtered_events.iter().copied();
        // The read marker sits inside a run of messages, so every row looks
        // past it. Otherwise the row above it draws the gap of a last message.
        let next_of: Vec<Option<&Arc<SimpleTimelineEvent>>> = {
            let mut nexts = vec![None; filtered_events.len()];
            let mut upcoming = None;

            for (index, event) in filtered_events.iter().copied().enumerate().rev() {
                nexts[index] = upcoming;

                if !matches!(event.as_ref(), SimpleTimelineEvent::ReadMarker) {
                    upcoming = Some(event);
                }
            }

            nexts
        };

        let next_iter = next_of.into_iter();

        // Rows up to here are already part of a group pushed before.
        let mut grouped_until = 0;

        for (index, (curr, next)) in curr_iter.zip(next_iter).enumerate() {
            if index < grouped_until {
                continue;
            }

            match curr.as_ref() {
                SimpleTimelineEvent::Message {
                    message,
                    replies_to,
                } => {
                    let joins_run = replies_to.is_none()
                        && current_run.as_ref().is_some_and(|(anchor, start)| {
                            anchor.sender_id() == message.sender_id()
                                && message.timestamp.is_within_seconds_after(*start, 300)
                        });

                    if !joins_run {
                        current_run = Some((message.clone(), message.timestamp));
                    }

                    let connect_next = if let Some(SimpleTimelineEvent::Message {
                        message,
                        replies_to,
                    }) = next.map(Arc::as_ref)
                    {
                        replies_to.is_none()
                            && current_run.as_ref().is_some_and(|(anchor, start)| {
                                anchor.sender_id() == message.sender_id()
                                    && message.timestamp.is_within_seconds_after(*start, 300)
                            })
                    } else {
                        false
                    };

                    let is_pinned = message
                        .event_id()
                        .is_some_and(|id| self.pinned_event_ids.contains(id.as_ref()));

                    visible.push(TimelineEvent::Message {
                        message: message.clone(),
                        show_header: !joins_run,
                        replies_to: replies_to.clone(),
                        connect_previous: joins_run,
                        connect_next,
                        is_pinned,
                        extra_read_by: extra_read_by.remove(&message.id).unwrap_or_default(),
                    });
                }
                SimpleTimelineEvent::DateDivider { id, date } => {
                    current_run = None;

                    if system_only_day[index] {
                        continue;
                    }

                    if next.is_none_or(|event| {
                        matches!(event.as_ref(), SimpleTimelineEvent::DateDivider { .. })
                    }) {
                        continue;
                    }

                    visible.push(TimelineEvent::DateDivider {
                        id: *id,
                        date: *date,
                    })
                }
                SimpleTimelineEvent::System(system) => {
                    let mut events = vec![system.clone()];
                    let mut cursor = index + 1;

                    while let Some(following) = filtered_events.get(cursor) {
                        match following.as_ref() {
                            SimpleTimelineEvent::System(following) => {
                                events.push(following.clone())
                            }
                            SimpleTimelineEvent::DateDivider { .. } if system_only_day[cursor] => {}
                            _ => break,
                        }

                        cursor += 1;
                    }

                    grouped_until = cursor;

                    let is_pinned = events.iter().any(|event| {
                        event
                            .event_id_ref()
                            .is_some_and(|id| self.pinned_event_ids.contains(id.as_ref()))
                    });

                    current_run = None;
                    visible.push(TimelineEvent::System { events, is_pinned })
                }
                SimpleTimelineEvent::TimelineStart => {
                    if next.is_none() {
                        continue;
                    }

                    current_run = None;
                    visible.push(TimelineEvent::TimelineStart)
                }
                SimpleTimelineEvent::ReadMarker => {
                    // Nothing unread follows the read marker, so it would sit
                    // below the newest message. The sdk only keeps it off the
                    // last item, and that can be one we don't show.
                    if next.is_none() {
                        continue;
                    }

                    // The read marker only sits between two messages, so a run
                    // continues over it. Else the message below it briefly shows
                    // a name and avatar of its own.
                    visible.push(TimelineEvent::ReadMarker)
                }
                SimpleTimelineEvent::FailedToParseMessageLike(err) => {
                    current_run = None;
                    visible.push(TimelineEvent::FailedToParseMessageLike(err.clone()))
                }
                SimpleTimelineEvent::FailedToParseState(err) => {
                    current_run = None;
                    visible.push(TimelineEvent::FailedToParseState(err.clone()))
                }
                SimpleTimelineEvent::RtcNotification(rtc) => {
                    current_run = None;
                    visible.push(TimelineEvent::RtcNotification(rtc.clone()))
                }
            }
        }

        visible.into_iter().map(Arc::new).collect()
    }

    pub fn compute_and_send_ui_events(&mut self) {
        let new = self.build_visible();

        let diffs = diff(&self.visible, &new);
        if diffs.is_empty() {
            return;
        }

        let ids_per_message: HashMap<usize, HashSet<Arc<OwnedUserId>>> = new
            .iter()
            .enumerate()
            .filter_map(|(i, m)| m.relevant_users().map(|u| (i, u)))
            .collect();
        self.user_id_to_events =
            ids_per_message
                .into_iter()
                .fold(HashMap::new(), |mut acc, (i, u)| {
                    for user in u {
                        acc.entry(user).or_default().push(i);
                    }
                    acc
                });

        self.visible = new.into_iter().collect();

        self.send(diffs);
    }

    pub fn send(&self, event: Vec<VectorDiff<Arc<TimelineEvent>>>) {
        if let Err(e) = self.sender.send(event) {
            tracing::error!("Failed to send timeline event: {}", e);
        }
    }
}

fn missing_reply_event_id(item: &TimelineItem) -> Option<OwnedEventId> {
    let event = item.as_event()?;
    let reply = event
        .content()
        .as_msglike()
        .and_then(|m| m.in_reply_to.as_ref())?;
    if !reply.event.is_unavailable() {
        return None;
    }
    event.event_id().map(ToOwned::to_owned)
}

fn diff(
    old: &Vector<Arc<TimelineEvent>>,
    new: &Vector<Arc<TimelineEvent>>,
) -> Vec<VectorDiff<Arc<TimelineEvent>>> {
    let mut old_left: HashSet<TimelineEventId> = old.iter().map(|e| e.key()).collect();
    let mut new_left: HashSet<TimelineEventId> = new.iter().map(|e| e.key()).collect();

    let (mut i, mut j, mut k) = (0, 0, 0);
    let mut out = Vec::new();

    while i < old.len() || j < new.len() {
        match (old.get(i), new.get(j)) {
            (Some(o), Some(n)) if o.key() == n.key() => {
                if !o.same(n) {
                    out.push(VectorDiff::Set {
                        index: k,
                        value: n.clone(),
                    });
                }
                old_left.remove(&o.key());
                new_left.remove(&n.key());
                i += 1;
                j += 1;
                k += 1;
            }
            (Some(o), _) if !new_left.contains(&o.key()) => {
                out.push(VectorDiff::Remove { index: k });
                old_left.remove(&o.key());
                i += 1;
            }
            (_, Some(n)) if !old_left.contains(&n.key()) => {
                out.push(VectorDiff::Insert {
                    index: k,
                    value: n.clone(),
                });
                new_left.remove(&n.key());
                j += 1;
                k += 1;
            }
            // Both still exist, but in a different order: drop the old one here,
            // it gets re-inserted when the walk reaches it in `new`.
            (Some(o), Some(_)) => {
                out.push(VectorDiff::Remove { index: k });
                old_left.remove(&o.key());
                i += 1;
            }
            (None, _) | (_, None) => {
                tracing::error!("This should not be reachable")
            }
        }
    }
    out
}
