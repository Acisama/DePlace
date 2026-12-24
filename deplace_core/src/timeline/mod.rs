use std::{ops::Deref, sync::Arc};

use enumset::EnumSet;
use event::TimelineEvent;
use futures::{Stream, StreamExt, future::join_all, stream::poll_fn};
use matrix_sdk_ui::{
    Timeline as SdkTimeline,
    eyeball_im::VectorDiff,
    timeline::{
        DateDividerMode, TimelineBuilder, TimelineFocus, TimelineItem, TimelineReadReceiptTracking,
    },
};

use ruma::{OwnedEventId, OwnedRoomId, OwnedUserId};
use state::TimelineState;
use tokio::sync::mpsc::UnboundedSender;

use crate::{DePlaceRoom, settings::SystemMessageType, state::AppState};

pub mod event;
mod state;

#[derive(Clone)]
pub struct Timeline {
    pub(crate) inner: Arc<DePlaceTimelineInner>,
}

impl std::fmt::Debug for Timeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Timeline({})", self.inner.room_id)
    }
}

pub(crate) struct DePlaceTimelineInner {
    pub(crate) timeline: Arc<SdkTimeline>,
    pub(crate) room_id: Arc<OwnedRoomId>,
    pub(crate) own_user_id: OwnedUserId,
    pub(crate) state: AppState,
    pub(crate) room: DePlaceRoom,
    pub(crate) handle: tokio::runtime::Handle,
}

enum TimelineUpdate {
    Diffs(Vec<VectorDiff<Arc<TimelineItem>>>),
    SystemMessagesChanged(EnumSet<SystemMessageType>),
    PinnedEventIdsChanged(Vec<OwnedEventId>),
    MemberUpdate(Arc<OwnedUserId>),
}

impl Timeline {
    /// Also returns the update stream, for feeding into `iced::Task::run`/`Subscription::run`.
    pub fn new(
        timeline: SdkTimeline,
        room_id: Arc<OwnedRoomId>,
        own_user_id: OwnedUserId,
        state: AppState,
        room: DePlaceRoom,
        handle: tokio::runtime::Handle,
    ) -> (
        Self,
        impl Stream<Item = Vec<VectorDiff<Arc<TimelineEvent>>>>,
    ) {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();

        let tl = Self {
            inner: Arc::new(DePlaceTimelineInner {
                timeline: Arc::new(timeline),
                room_id,
                own_user_id,
                state,
                room,
                handle,
            }),
        };
        tl.spawn_update_task(sender);

        (tl, poll_fn(move |cx| receiver.poll_recv(cx)))
    }

    pub fn spawn_update_task(&self, sender: UnboundedSender<Vec<VectorDiff<Arc<TimelineEvent>>>>) {
        let timeline = self.inner.timeline.clone();
        let room_id = self.inner.room_id.clone();
        let own_user_id = self.inner.own_user_id.clone();

        let state = self.inner.state.clone();

        let mut system_messages_receiver = state.settings().watch_system_messages_to_show();
        let mut member_update_receiver = state.profile_store_ref().changed.subscribe();
        let mut pinned_stream = self.inner.room.room.pinned_event_ids_stream();

        let initial_pinned_event_ids = self.inner.room.room.pinned_event_ids().unwrap_or_default();

        tokio::spawn(async move {
            let mut state = TimelineState::new(sender, room_id.clone(), own_user_id, state);

            let (initial, mut stream) = timeline.subscribe().await;
            state.set_system_messages(*system_messages_receiver.borrow());
            state.set_pinned_event_ids(initial_pinned_event_ids);
            let missing_replies = state.initialize(initial.into_iter().collect());
            spawn_missing_reply_fetches(timeline.clone(), missing_replies);
            state.compute_and_send_ui_events();

            loop {
                let update = tokio::select! {
                    _ = system_messages_receiver.changed() => TimelineUpdate::SystemMessagesChanged(*system_messages_receiver.borrow()),
                    t = stream.next() => match t {
                        Some(diffs) => TimelineUpdate::Diffs(diffs),
                        None => break,
                    },
                    _ = member_update_receiver.changed() => match member_update_receiver.borrow().clone() {
                        Some((None, id)) => TimelineUpdate::MemberUpdate(id),
                        Some((Some(member_room_id), id)) if &member_room_id == room_id.as_ref() => TimelineUpdate::MemberUpdate(id),
                        _ => continue,
                    },
                    ids = pinned_stream.next() => TimelineUpdate::PinnedEventIdsChanged(ids.unwrap_or_default()),
                };

                match update {
                    TimelineUpdate::Diffs(diffs) => {
                        let missing_replies = state.apply_vector_diffs(diffs);
                        spawn_missing_reply_fetches(timeline.clone(), missing_replies);
                    }
                    TimelineUpdate::SystemMessagesChanged(system_messages_to_show) => {
                        state.set_system_messages(system_messages_to_show)
                    }
                    TimelineUpdate::PinnedEventIdsChanged(ids) => state.set_pinned_event_ids(ids),
                    TimelineUpdate::MemberUpdate(user_id) => {
                        state.update_member(user_id);
                        continue;
                    }
                }

                state.compute_and_send_ui_events();
            }
        });
    }

    pub fn state(&self) -> &AppState {
        &self.inner.state
    }
}

/// Fetches details for a batch of replies whose target wasn't loaded yet
/// (see `missing_reply_event_id`), concurrently, in one task instead of one
/// per event.
fn spawn_missing_reply_fetches(timeline: Arc<SdkTimeline>, event_ids: Vec<OwnedEventId>) {
    if event_ids.is_empty() {
        return;
    }

    tokio::spawn(async move {
        join_all(event_ids.iter().map(|event_id| {
            let timeline = &timeline;
            async move {
                if let Err(e) = timeline.fetch_details_for_event(event_id).await {
                    tracing::warn!("Failed to fetch reply details for {event_id}: {e}");
                }
            }
        }))
        .await;
    });
}

impl Deref for Timeline {
    type Target = Arc<SdkTimeline>;

    fn deref(&self) -> &Self::Target {
        &self.inner.timeline
    }
}

pub async fn build_timelines(
    room: DePlaceRoom,
    state: AppState,
) -> Option<(
    Timeline,
    impl Stream<Item = Vec<VectorDiff<Arc<TimelineEvent>>>>,
    Timeline,
    impl Stream<Item = Vec<VectorDiff<Arc<TimelineEvent>>>>,
)> {
    let room_id = room.room_id();
    let own_user_id = room.own_user_id().to_owned();

    tracing::debug!("Loading timelines for room {}", room_id);
    let live_builder = TimelineBuilder::new(&room.room)
        .with_date_divider_mode(DateDividerMode::Daily)
        .with_focus(TimelineFocus::Live {
            hide_threaded_events: false,
        })
        .track_read_marker_and_receipts(TimelineReadReceiptTracking::MessageLikeEvents)
        .add_failed_to_parse(true);

    let pinned_builder = TimelineBuilder::new(&room.room)
        .with_date_divider_mode(DateDividerMode::Daily)
        .with_focus(TimelineFocus::PinnedEvents)
        .track_read_marker_and_receipts(TimelineReadReceiptTracking::Disabled)
        .add_failed_to_parse(true);

    let (live, pinned) = match tokio::try_join!(live_builder.build(), pinned_builder.build()) {
        Ok((live, pinned)) => (live, pinned),
        Err(e) => {
            tracing::warn!("Failed to build timelines: {}", e);
            return None;
        }
    };

    let handle = state.inner.tokio_handle.clone();

    let (timeline, updates) = Timeline::new(
        live,
        room_id.clone(),
        own_user_id.clone(),
        state.clone(),
        room.clone(),
        handle.clone(),
    );
    let (pinned_timeline, pinned_updates) =
        Timeline::new(pinned, room_id.clone(), own_user_id, state, room, handle);

    tracing::debug!("Subscribed to timeline for room {}", room_id);

    Some((timeline, updates, pinned_timeline, pinned_updates))
}
