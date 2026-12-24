use std::collections::BTreeSet;

use chrono_tz::Tz;
use deplace_core::PaginationDirection;
use deplace_core::matrix_api::attachments::download_file_to_picked;
use deplace_core::matrix_api::messages::RoomSendingExt;
use deplace_core::settings::{DataSizeUnit, DateFormat, HourFormat, SystemMessageType};
use deplace_core::timeline::Timeline;
use deplace_core::timeline::event::message::Message;
use deplace_core::timeline::event::{TimelineEvent, TimelineEventId};
use enumset::EnumSet;
use iced::{
    Vector,
    advanced::widget::{
        operate,
        operation::scrollable::{AbsoluteOffset, scroll_by, scroll_to},
    },
    keyboard::Key::Character,
    widget::operation::scrollable::scroll_to_reveal,
};
use macros::iced_cache;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::{
    events::{MessageLikeEventType, StateEventType, room::power_levels::RoomPowerLevels},
    room_version_rules::AuthorizationRules,
};
use matrix_sdk_ui::eyeball_im::VectorDiff;
use message::{MessageUpdateExt, TimelineItemAction, TimelineItemMessage, render_event};
use sweeten::widget::list;

use crate::helpers::iced_clipboard_write;
use crate::modules::home::overlay::OverlayMediaType;
use crate::{
    common::*,
    components::{
        PushElement, fills_parent, skeleton,
        track_bounds::{track_bounds, track_bounds_after},
        track_scroll::{ScrollMetrics, track_scroll},
    },
    modules::home::{
        COPY_ICON, EDIT_ICON, PIN_ICON, REDACT_ICON, REPLY_ICON, SOURCE_ICON, UNPIN_ICON,
        overlay::{ContextMenu, ContextMenuKind, Modifymessage},
    },
};

pub mod formatted_body;
pub mod message;

const LIST_ID: iced::widget::Id = iced::widget::Id::new("list");

/// Whether a scroll was done by the user instead of by the app or a relayout.
fn scrolled_by_user(source: w::scrollable::Source) -> bool {
    matches!(
        source,
        w::scrollable::Source::Wheel
            | w::scrollable::Source::Touch
            | w::scrollable::Source::Scrollbar
            | w::scrollable::Source::AutoScroll
    )
}

#[derive(Clone)]
pub enum TimelineMessage {
    Item {
        id: TimelineEventId,
        message: TimelineItemMessage,
    },
    Loaded {
        timeline: Timeline,
        power_levels: Arc<RoomPowerLevels>,
    },
    Diffs(Vec<VectorDiff<Arc<TimelineEvent>>>),
    None,
    Scroll {
        position: AbsoluteOffset,
        by_user: bool,
    },
    ScrolledFromTop(ScrollMetrics),
    ButtonsHovered {
        item_id: TimelineEventId,
        hovered: bool,
    },
    /// Starts showing `id`'s inline edit box, switching over from whichever
    /// row was previously being edited (if any).
    SetIsEditing {
        id: TimelineEventId,
    },
    /// Sets `id` as the message the next sent message will reply to.
    SetIsReplyingTo {
        id: TimelineEventId,
    },
    ChatAreaBounds(Rectangle),
    /// Bounds of the list's viewport, the part of the timeline that is
    /// actually visible.
    ViewportBounds(Rectangle),
    /// Bounds of the placeholder shown while older messages are loading, used
    /// to paginate as soon as any of it scrolls into view.
    OlderSkeletonBounds(Rectangle),
    /// Same for the placeholder at the end of the timeline.
    ///
    /// This is effectively dead code until we allow jumps into the middle
    /// of the timeline.
    NewerSkeletonBounds(Rectangle),
    ContextMenu(Box<ContextMenu>),
    /// Sent whenever this room becomes the active one (whether freshly
    /// created or reused from the LRU cache) to explicitly snap the
    /// scrollable back to where this room was left -- its own widget state
    /// is tied to tree position, not to which room is showing, so without
    /// this it just keeps whatever position the previously active room left
    /// behind.
    RestoreScrollPosition,
    KeyboardEvent(iced::keyboard::Event),
    ScrollTo(Option<Rectangle>),
    FillsParentNot,
    /// A pagination finished without reaching an end of the timeline, so look
    /// again whether a placeholder is still in view.
    PaginationRetry,
    HelpHover(Option<HelpKey>),
    /// The newest message sent by someone else was that was rendered (and by
    /// extension seen by the user), if the window is focused
    /// or get's focused later, the whole room counts as read.
    LastMessageRendered {
        id: TimelineEventId,
    },
    /// The window regained focus, so a room whose newest message was
    /// rendered earlier may now count as read.
    WindowFocused,
    InputAction(bool),
}

impl std::fmt::Debug for TimelineMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Item { id, message } => {
                return f
                    .debug_struct("Item")
                    .field("id", id)
                    .field("message", message)
                    .finish();
            }
            Self::Loaded { .. } => "Loaded",
            Self::Diffs(..) => "Diffs",
            Self::None => "None",
            Self::Scroll { .. } => "Scroll",
            Self::ScrolledFromTop(..) => "ScrolledFromTop",
            Self::ButtonsHovered { .. } => "ButtonsHovered",
            Self::SetIsEditing { id } => {
                return f.debug_struct("SetIsEditing").field("id", id).finish();
            }
            Self::SetIsReplyingTo { id } => {
                return f.debug_struct("SetIsReplyingTo").field("id", id).finish();
            }
            Self::ChatAreaBounds(..) => "ChatAreaBounds",
            Self::ViewportBounds(..) => "ViewportBounds",
            Self::OlderSkeletonBounds(..) => "OlderSkeletonBounds",
            Self::NewerSkeletonBounds(..) => "NewerSkeletonBounds",
            Self::ContextMenu(..) => "ContextMenu",
            Self::RestoreScrollPosition => "RestoreScrollPosition",
            Self::KeyboardEvent(..) => "KeyboardEvent",
            Self::ScrollTo(..) => "ScrollTo",
            Self::FillsParentNot => "FillsParent",
            Self::PaginationRetry => "PaginationRetry",
            Self::HelpHover(..) => "HelpHover",
            Self::LastMessageRendered { id } => {
                return f
                    .debug_struct("LastMessageRendered")
                    .field("id", id)
                    .finish();
            }
            Self::WindowFocused => "WindowFocused",
            Self::InputAction(..) => "InputAction",
        };
        write!(f, "{name}")
    }
}

pub enum TimelineAction {
    SetIsReplyingTo {
        message: Arc<Message>,
        event_id: Arc<OwnedEventId>,
    },
    Run(Task<()>),
    Perform(Task<TimelineMessage>),
    Scroll {
        direction: PaginationDirection,
        task: Task<bool>,
    },
    OpenProfileOverlay {
        member: Member,
        bounds: Rectangle,
    },
    HelpHover(Option<HelpKey>),
    ContextMenu(Box<ContextMenu>),
    OpenModifyItem(Modifymessage),
    OpenMediaOverlay(OverlayMediaType),
    FocusInput,
    JoinCall,
    InputAction(bool),
}
const SCROLLABLE_ID: iced::widget::Id = iced::widget::Id::new("timeline-scrollable");
/// How much of the visible chat area a page scroll with shift+k and stuff moves.
const PAGE_SCROLL_RATIO: f32 = 0.4;
/// How many times in a row an empty pagination may be retried before giving up
/// until the user scrolls again.
const MAX_PAGINATION_RETRIES: u8 = 8;

/// Every new timeline needs a generation distinct from every previous one.
///
/// The widget tree, and with it the cached measurements, outlives a timeline,
/// so counting from zero would silently reuse a previous chat's measurement.
static MEASURE_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn next_measure_generation() -> u64 {
    MEASURE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[iced_cache(Clone)]
pub struct ChatTimeline {
    state: AppState,
    timeline: Option<Timeline>,

    // TODO: Add logic to update this
    power_levels: Arc<RoomPowerLevels>,
    user_can_send: bool,
    user_can_pin: bool,
    user_can_redact_own: bool,
    user_can_redact_other: bool,

    room: DePlaceRoom,

    // Stuff the messages depend on
    system_messages_to_show: Receiver<EnumSet<SystemMessageType>>,
    timezone: Receiver<Tz>,
    hour_format: Receiver<HourFormat>,
    date_format: Receiver<DateFormat>,
    data_size_unit: Receiver<DataSizeUnit>,

    scrolled_from_top: f32,
    /// How far from the newest message this room's scrollable was left, in
    /// pixels, so it can be restored and survives loading older messages.
    scroll_position: AbsoluteOffset,
    restored_scroll: bool,

    #[hash]
    room_id: Arc<OwnedRoomId>,
    own_user_id: OwnedUserId,

    #[hash]
    previous_pinned_event_ids: BTreeSet<OwnedEventId>,

    reached_top: bool,
    reached_bottom: bool,
    loading_top: bool,
    loading_bottom: bool,

    hovered_item: Option<(TimelineEventId, Rectangle)>,
    #[hash]
    hovered_media_item: Option<TimelineEventId>,
    #[hash]
    buttons_hovered: bool,
    #[hash]
    replying_to: Option<TimelineEventId>,

    tile_bounds: Rectangle,
    /// Bounds of the list's viewport, measured once it has been laid out.
    viewport_bounds: Rectangle,
    /// Bounds of the loading placeholders, while they exist.
    older_skeleton_bounds: Option<Rectangle>,
    newer_skeleton_bounds: Option<Rectangle>,
    /// Translation of the list, so how many pixels of content are scrolled
    /// past its top.
    last_translation: f32,
    /// Height of the list's content, which the scroll range follows.
    last_content_height: f32,
    /// Translation to keep while content grew below the view, which moved the
    /// end the offset is measured from. Rows are measured over a few frames, so
    /// this stays until the growing has stopped.
    holding: Option<f32>,
    /// Whether the content already changed since the view was held, so a report
    /// without a change means it has settled.
    hold_growth: bool,
    /// Whether the newest messages are on screen, in which case content below
    /// them should scroll along instead of being held still.
    at_bottom: bool,
    /// Whether the view was moved by hand, so content arriving below it should
    /// be held. Until then a chat stays on the newest message by itself.
    scrolled_by_user: bool,
    /// Consecutive pagination attempts that did not bring any content in, so a
    /// pagination that keeps coming back empty can't spin.
    pagination_retries: u8,
    /// Bumped when this timeline is reshown, to force the bounds trackers to
    /// measure again even if the bounds are identical to the previous chat's.
    measure_generation: u64,

    content: list::Content<TimelineEventId, Arc<TimelineEvent>>,
    #[hash]
    messages_version: u64,

    #[hash]
    focused_message_id: Option<TimelineEventId>,

    /// Row id of whichever message is currently showing the inline edit box, so
    /// that switching to a different message's edit box can poke just that one
    /// row back to plain text instead of touching every row in the timeline.
    #[hash]
    editing_item: Option<TimelineEventId>,

    /// Row id of the newest row that has been rendered since it arrived. Used
    /// to tell whether the user has seen the newest message yet.
    rendered_newest_id: Option<TimelineEventId>,
    /// Row id of the newest row the read indication was already sent for, so
    /// it is sent at most once per row.
    marked_newest_id: Option<TimelineEventId>,
    /// Whether this chat is the one currently displayed. Only the displayed
    /// chat may short-circuit read marking when a new message arrives.
    active: bool,

    send_read_receipts: Receiver<bool>,
}

impl ExtraHash for ChatTimeline {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.room.hash_selective(state, false, true, true, false);

        if let Some((id, _)) = &self.hovered_item {
            id.hash(state);
            self.scrolled_from_top.to_bits().hash(state);
            self.tile_bounds.x.to_bits().hash(state);
            self.tile_bounds.y.to_bits().hash(state);
            self.tile_bounds.width.to_bits().hash(state);
            self.tile_bounds.height.to_bits().hash(state);
        }

        self.system_messages_to_show.borrow().hash(state);
        self.timezone.borrow().hash(state);
        self.hour_format.borrow().hash(state);
        self.date_format.borrow().hash(state);
        self.data_size_unit.borrow().hash(state);
    }
}

impl ChatTimeline {
    pub fn new(
        state: &AppState,
        room: &DePlaceRoom,
        initial_pinned_event_ids: BTreeSet<OwnedEventId>,
    ) -> Self {
        let power_levels = Arc::new(RoomPowerLevels::new(
            matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsSource::None,
            &AuthorizationRules::V12,
            [],
        ));
        let own_user_id = room.own_user_id().to_owned();

        let settings = state.settings();

        let mut timeline = Self {
            state: state.clone(),
            timeline: None,

            room: room.clone(),

            system_messages_to_show: settings.system_messages_to_show.watch(),
            timezone: settings.timezone.watch(),
            hour_format: settings.hour_format.watch(),
            date_format: settings.date_format.watch(),
            data_size_unit: settings.data_size_unit.watch(),

            power_levels,
            user_can_send: false,
            user_can_pin: false,
            user_can_redact_own: false,
            user_can_redact_other: false,

            scrolled_from_top: 0.0,
            // `AbsoluteOffset` is measured from the end the list is anchored
            // at, so 0.0 means "at the newest message".
            scroll_position: AbsoluteOffset::default(),
            restored_scroll: false,

            room_id: room.room_id(),
            own_user_id,

            previous_pinned_event_ids: initial_pinned_event_ids,

            reached_top: false,
            reached_bottom: true,
            loading_top: false,
            loading_bottom: false,

            hovered_item: None,
            hovered_media_item: None,
            buttons_hovered: false,
            replying_to: None,

            // No-op until the first real measurement comes in via `ChatAreaBounds`.
            tile_bounds: Rectangle {
                x: -1_000_000.0,
                y: -1_000_000.0,
                width: 2_000_000.0,
                height: 2_000_000.0,
            },
            viewport_bounds: Rectangle::default(),
            older_skeleton_bounds: None,
            newer_skeleton_bounds: None,
            last_translation: 0.0,
            last_content_height: 0.0,
            holding: None,
            hold_growth: false,
            at_bottom: true,
            scrolled_by_user: false,
            pagination_retries: 0,
            measure_generation: next_measure_generation(),

            content: list::Content::default(),
            messages_version: 0,
            focused_message_id: None,
            editing_item: None,
            rendered_newest_id: None,
            marked_newest_id: None,
            active: false,

            send_read_receipts: settings.send_read_markers.watch(),
        };
        timeline.recalculate_with_power_levels();
        timeline
    }

    fn restore_scroll_task(&self) -> Task<()> {
        // Restoring in pixels keeps the distance to the newest message, so
        // loading older ones cannot leave the view pinned to the top.
        operate(scroll_to(
            SCROLLABLE_ID,
            self.scroll_position.into(),
            w::operation::Animation::Smooth,
        ))
    }

    /// Loads more messages as soon as a loading placeholder scrolls into view.
    ///
    /// Rows are laid out untranslated, so they are only shifted on screen by
    /// the scroll translation.
    fn pagination_for_visible_skeleton(&mut self) -> Option<TimelineAction> {
        let bounds = self.viewport_bounds;
        let translation = self.last_translation;

        let visible = |placeholder: Option<Rectangle>| {
            placeholder.is_some_and(|placeholder| {
                let top = placeholder.y - translation;

                top < bounds.y + bounds.height && top + placeholder.height > bounds.y
            })
        };

        let older_visible = visible(self.older_skeleton_bounds);

        if bounds.height <= 0.0 || self.pagination_retries >= MAX_PAGINATION_RETRIES {
            if older_visible {
                tracing::debug!(
                    "Older pagination blocked for {}: retries={} bounds={:?}",
                    self.room_id,
                    self.pagination_retries,
                    bounds
                );
            }

            return None;
        }

        if !self.reached_top && !self.loading_top && older_visible {
            tracing::debug!(
                "Older pagination for {} at translation {} with {} items (content={} viewport={:?} skeleton={:?} position={:?} at_bottom={})",
                self.room_id,
                translation,
                self.content.len(),
                self.last_content_height,
                bounds,
                self.older_skeleton_bounds,
                self.scroll_position,
                self.at_bottom
            );

            return self.pagination_task(PaginationDirection::Backward, 30);
        }

        if older_visible && !self.reached_top {
            tracing::debug!(
                "Older placeholder visible but skipped for {}: loading_top={}",
                self.room_id,
                self.loading_top
            );
        }

        if !self.reached_bottom && !self.loading_bottom && visible(self.newer_skeleton_bounds) {
            return self.pagination_task(PaginationDirection::Forward, 30);
        }

        None
    }

    /// Smoothly scrolls by part of a page, see [`PAGE_SCROLL_RATIO`].
    ///
    /// The list is anchored at the bottom, so its offset grows towards the top:
    /// scrolling back in time means a positive delta.
    fn scroll_page(&self, direction: PaginationDirection) -> Option<TimelineAction> {
        let page = (self.viewport_bounds.height * PAGE_SCROLL_RATIO).max(1.0);

        let delta = match direction {
            PaginationDirection::Backward => page,
            PaginationDirection::Forward => -page,
        };

        Some(TimelineAction::Run(operate(scroll_by(
            SCROLLABLE_ID,
            AbsoluteOffset { x: 0.0, y: delta },
            w::operation::Animation::Smooth,
        ))))
    }

    pub fn remove_replying(&mut self) {
        if let Some(item_id) = self.replying_to.as_ref() {
            self.content.get_mut(item_id);
        }
        self.replying_to = None;
    }

    pub fn clear_hover(&mut self) {
        if let Some((item_id, _)) = self.hovered_item.take() {
            self.content.get_mut(&item_id);
        }
        self.buttons_hovered = false;
    }

    // TODO: Actually use this
    pub fn recalculate_with_power_levels(&mut self) {
        self.user_can_send = self
            .power_levels
            .user_can_send_message(&self.own_user_id, MessageLikeEventType::RoomMessage);
        self.user_can_pin = self
            .power_levels
            .user_can_send_state(&self.own_user_id, StateEventType::RoomPinnedEvents);
        self.user_can_redact_own = self
            .power_levels
            .user_can_redact_own_event(&self.own_user_id);
        self.user_can_redact_other = self
            .power_levels
            .user_can_redact_event_of_other(&self.own_user_id);
    }

    /// Pokes every row to trigger re-examination -- see `touch_media` for
    /// why this is necessary. Used when something outside `self.content`
    /// that every row's view depends on changes, e.g. `system_messages_to_show`.
    ///
    /// Only the rows on screen are rebuilt. Poking every row would queue a
    /// rebuild per row, and the list replays the whole queue in one frame.
    pub fn touch_all(&mut self) {
        self.content.refresh_visible();
    }

    pub fn set_scroll_finished(&mut self, direction: PaginationDirection, finished: bool) {
        match direction {
            PaginationDirection::Forward => {
                self.reached_bottom = finished;
                self.loading_bottom = false;

                if finished {
                    self.newer_skeleton_bounds = None;
                }
            }
            PaginationDirection::Backward => {
                self.reached_top = finished;
                self.loading_top = false;

                if finished {
                    self.older_skeleton_bounds = None;
                }
            }
        }
    }

    /// Marks this chat as the one currently displayed or not. Only the
    /// displayed chat short-circuits read marking when new messages arrive
    /// so that no indicator flashes.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;

        if active {
            // A new message counts as seen the moment it arrives only while
            // the newest one is on screen, which the next sync asks about.
            self.state
                .set_room_at_bottom(self.room_id.clone(), self.at_bottom);
        }
    }

    /// Records whether the newest message is on screen, and tells the app state,
    /// which decides from it whether a new message still needs a badge.
    fn set_at_bottom(&mut self, at_bottom: bool) {
        self.state
            .set_room_at_bottom(self.room_id.clone(), at_bottom);

        if self.at_bottom != at_bottom {
            self.at_bottom = at_bottom;
            self.poke_read_marker();
        }
    }

    /// Rebuilds the unread line although its content did not change, so it
    /// follows whether it is shown or hidden right now.
    fn poke_read_marker(&mut self) {
        self.content.get_mut(&TimelineEventId::ReadMarker);
    }

    /// The index of the bottom-most item that is an actual message,
    /// skipping trailing non-message items (e.g. the read marker) --
    /// used to seed initial focus so `j`/`k` start on a real message.
    fn last_message_index(&self) -> Option<usize> {
        let mut index = self.content.len().checked_sub(1)?;
        loop {
            if self
                .content
                .index_map()
                .get_index(index)
                .is_some_and(|(_, item)| item.is_message())
            {
                return Some(index);
            }
            index = index.checked_sub(1)?;
        }
    }

    /// The bottom-most row that carries an event, so the newest thing the chat
    /// shows. A system message like a name change counts, it also raises the
    /// unread line and has to be markable as read.
    fn newest_row(&self) -> Option<(TimelineEventId, Arc<OwnedEventId>)> {
        (0..self.content.len()).rev().find_map(|index| {
            let items = self.content.index_map();
            let (id, item) = items.get_index(index)?;
            Some((*id, item.any_event_id()?))
        })
    }

    /// Whether the newest row was already marked read, so the unread line
    /// stays hidden even when scrolled up or unfocused. A newer row shows it
    /// again, and this is what keeps it from coming back on its own.
    fn read_up_to_newest(&self) -> bool {
        self.newest_row()
            .is_some_and(|(id, _)| Some(id) == self.marked_newest_id)
    }

    /// Read tracking: a room counts as read once the newest row it shows has
    /// been rendered and the window was focused at that point or later. Then
    /// the read marker and the read receipt are sent for that row.
    fn try_mark_remote_message_read(&mut self) -> Option<TimelineAction> {
        if !*self.send_read_receipts.borrow() {
            return None;
        }

        let timeline = self.timeline.clone()?;
        let (item_id, event_id) = self.newest_row()?;

        // The newest row hasn't been rendered yet, so the room can't count as
        // read.
        if self.rendered_newest_id != Some(item_id) {
            return None;
        }
        // Already marked so sending again wouldn't move the receipts forward.
        if self.marked_newest_id == Some(item_id) {
            return None;
        }
        // Not focused at rendering time, wait until the window regains focus.
        if !self.state.window_focused() {
            return None;
        }
        // Reading older messages means the newest one isn't seen yet, and
        // moving the unread line now would drag the messages out of place.
        if !self.at_bottom {
            return None;
        }

        self.marked_newest_id = Some(item_id);

        // Everything up to the newest row counts as read, a trailing system
        // message included. The seen marker keeps stale counts from the sync
        // from bringing the badge back before our receipt lands.
        self.state
            .mark_room_seen(self.room.room_id(), event_id.clone());
        self.room.clear_notification_counts();

        if !self.state.settings().get_send_read_markers() {
            return None;
        }

        Some(TimelineAction::Run(Task::future(async move {
            let receipts = matrix_sdk::room::Receipts::new()
                .fully_read_marker(Some((*event_id).clone()))
                .public_read_receipt(Some((*event_id).clone()));
            if let Err(e) = timeline.send_multiple_receipts(receipts).await {
                tracing::warn!("Failed to send read receipts: {e}");
            }
        })))
    }

    fn pagination_task(
        &mut self,
        direction: PaginationDirection,
        amount: u16,
    ) -> Option<TimelineAction> {
        let already_loading = match direction {
            PaginationDirection::Forward => self.loading_bottom,
            PaginationDirection::Backward => self.loading_top,
        };

        if already_loading {
            return None;
        }

        let timeline = self.timeline.clone()?;

        match direction {
            PaginationDirection::Forward => self.loading_bottom = true,
            PaginationDirection::Backward => self.loading_top = true,
        };
        self.pagination_retries = self.pagination_retries.saturating_add(1);

        let room_id = self.room_id.clone();

        Some(TimelineAction::Scroll {
            direction,
            task: Task::future(async move {
                let started = std::time::Instant::now();

                let result = match direction {
                    PaginationDirection::Forward => timeline.paginate_forwards(amount).await,
                    PaginationDirection::Backward => timeline.paginate_backwards(amount).await,
                };

                tracing::debug!(
                    "Pagination {:?} for {} returned in {:?}",
                    direction,
                    room_id,
                    started.elapsed()
                );

                result
                    .map_err(|e| {
                        tracing::error!("Failed to paginate: {}", e);
                    })
                    // A failure is not the end of the timeline, so it has to
                    // stay retryable instead of being reported as finished.
                    .unwrap_or(false)
            }),
        })
    }

    pub fn load_timeline(
        &mut self,
        timeline: Timeline,
        power_levels: Arc<RoomPowerLevels>,
    ) -> Option<TimelineAction> {
        tracing::debug!("ChatTimeline for room {} loaded", self.room_id,);
        self.timeline = Some(timeline);
        self.power_levels = power_levels;
        self.recalculate_with_power_levels();
        // The skeleton was measured before the timeline existed, so its bounds
        // were reported while nothing could be loaded for them. Report again,
        // otherwise the room stays on the skeleton until the next interaction.
        self.measure_generation = next_measure_generation();

        self.messages_version += 1;

        self.restored_scroll = true;
        Some(TimelineAction::Run(self.restore_scroll_task()))
    }

    fn find_event(&self, event_id: &EventId) -> Option<(usize, TimelineEventId)> {
        self.content
            .index_map()
            .iter()
            .enumerate()
            .find(|(_, (_, item))| item.event_id_ref().is_some_and(|e| e.as_ref() == event_id))
            .map(|(index, (id, _))| (index, *id))
    }
}

impl IcedWidget<TimelineMessage, TimelineAction> for ChatTimeline {
    fn update(&mut self, message: TimelineMessage) -> Option<TimelineAction> {
        match message {
            TimelineMessage::InputAction(typing) => Some(TimelineAction::InputAction(typing)),
            TimelineMessage::ContextMenu(menu) => Some(TimelineAction::ContextMenu(menu)),
            TimelineMessage::HelpHover(help_key) => Some(TimelineAction::HelpHover(help_key)),
            TimelineMessage::ButtonsHovered {
                item_id: id,
                hovered,
            } => {
                if let Some((old_id, _)) = self.hovered_item
                    && old_id != id
                {
                    self.content.get_mut(&old_id);
                    return None;
                }

                self.buttons_hovered = hovered;

                if !hovered {
                    self.hovered_item = None;
                }
                self.content.get_mut(&id);
                None
            }
            TimelineMessage::Item { id, message } => {
                let timeline = self.timeline.clone()?;

                let Some(item) = self.content.get_mut(&id) else {
                    tracing::warn!("No item found for id {:?}", id);
                    return None;
                };

                match item.update(message)? {
                    TimelineItemAction::EditAction(action) => {
                        let ptr = editing_content_ptr(&self.room_id)?;
                        let content = unsafe { &mut *ptr };
                        content.perform(action);
                        let typing = !content.text().trim().is_empty();
                        Some(TimelineAction::InputAction(typing))
                    }
                    TimelineItemAction::JoinCall => Some(TimelineAction::JoinCall),
                    TimelineItemAction::CopyText(text) => {
                        Some(TimelineAction::Run(iced_clipboard_write((*text).clone())))
                    }
                    TimelineItemAction::DownloadFile { source, file_name } => {
                        let state = self.state.clone();
                        Some(TimelineAction::Run(Task::future(async move {
                            download_file_to_picked(source, (*file_name).clone(), state).await
                        })))
                    }
                    TimelineItemAction::OpenMediaOverlay(params) => {
                        Some(TimelineAction::OpenMediaOverlay(params))
                    }
                    TimelineItemAction::LinkClick(link) => {
                        tracing::trace!("Link click: {}", link);
                        Some(TimelineAction::Run(Task::future(async move {
                            if let Err(e) = open::that(&link) {
                                tracing::error!("Failed to open link: {e}");
                            }
                        })))
                    }
                    TimelineItemAction::Mention(mention) => {
                        tracing::trace!("Mention click: {:?}", mention);
                        None
                    }
                    TimelineItemAction::OpenDeleteMenu(message) => Some(
                        TimelineAction::OpenModifyItem(Modifymessage::delete(timeline, message)),
                    ),
                    TimelineItemAction::OpenPinMenu {
                        event_id,
                        message,
                        is_pinned,
                    } => Some(TimelineAction::OpenModifyItem(Modifymessage::pin(
                        timeline, event_id, message, is_pinned,
                    ))),
                    TimelineItemAction::HelpHover(help) => Some(TimelineAction::HelpHover(help)),
                    TimelineItemAction::OpenProfileOverlay { member, bounds } => {
                        Some(TimelineAction::OpenProfileOverlay {
                            member,
                            bounds: Rectangle {
                                y: bounds.y - self.scrolled_from_top,
                                ..bounds
                            },
                        })
                    }
                    TimelineItemAction::HoverEntered(bounds) => {
                        if let Some((old_id, _)) = self.hovered_item
                            && old_id != id
                        {
                            self.content.get_mut(&old_id); // mark for rerender
                            self.buttons_hovered = false;
                        }
                        self.hovered_item = Some((id, bounds));
                        None
                    }
                    TimelineItemAction::HoverExited => {
                        if self
                            .hovered_item
                            .as_ref()
                            .is_some_and(|(old_id, _)| old_id == &id)
                            && !self.buttons_hovered
                        {
                            self.hovered_item = None;
                        }
                        self.messages_version += 1;
                        None
                    }
                    TimelineItemAction::MediaHoverEntered => {
                        if let Some(old_id) = self.hovered_media_item
                            && old_id != id
                        {
                            self.content.get_mut(&old_id); // mark for rerender
                        }
                        self.hovered_media_item = Some(id);
                        self.messages_version += 1;
                        None
                    }
                    TimelineItemAction::MediaHoverExited => {
                        self.hovered_media_item = None;
                        self.messages_version += 1;
                        None
                    }
                    TimelineItemAction::ToggleReaction {
                        reaction,
                        identifier,
                    } => Some(TimelineAction::Run(Task::future(async move {
                        if let Err(e) = timeline
                            .toggle_reaction(identifier.as_ref(), reaction.as_ref())
                            .await
                        {
                            tracing::error!("Failed to toggle reaction: {}", e);
                        }
                    }))),
                    TimelineItemAction::SubmitEdit => {
                        let event_id = item.event_id()?;
                        let event_id = (*event_id).clone();
                        let text = editing_content_ptr(&self.room_id)
                            .map(|ptr| unsafe { &*ptr }.text())
                            .unwrap_or_default();

                        cancel_editing(&self.room_id);
                        self.editing_item = None;

                        Some(TimelineAction::Run(Task::future(async move {
                            if let Err(e) = timeline.edit_message(event_id, text).await {
                                tracing::warn!("Failed to edit message: {}", e);
                            }
                        })))
                    }
                    TimelineItemAction::CancelEdit => {
                        cancel_editing(&self.room_id);
                        self.editing_item = None;
                        None
                    }
                    TimelineItemAction::MessageReplyPressed(event_id) => {
                        let (index, id) = self.find_event(&event_id)?;

                        if let Some(old_id) = self.focused_message_id.take() {
                            self.content.get_mut(&old_id); // mark for rerender
                        }
                        self.content.get_mut(&id);
                        self.focused_message_id = Some(id);

                        let task = operate(sweeten::widget::list::FindItemBounds::new(
                            Some(LIST_ID),
                            index,
                        ))
                        .map(TimelineMessage::ScrollTo);
                        Some(TimelineAction::Perform(task))
                    }
                }
            }
            TimelineMessage::SetIsEditing { id } => {
                let item = self.content.get(&id)?;
                let message = item.as_message()?;
                let event_id = item.event_id()?;
                let text = message
                    .copyable_text()
                    .map(|t| (*t).clone())
                    .unwrap_or_default();

                if let Some(old_id) = self.editing_item.replace(id)
                    && old_id != id
                {
                    self.content.get_mut(&old_id); // back to plain text
                }
                self.content.get_mut(&id); // switch to the edit box

                start_editing(self.room_id.clone(), (*event_id).clone(), &text);

                Some(TimelineAction::Run(iced::widget::operation::focus::<()>(
                    EDIT_INPUT_ID,
                )))
            }
            TimelineMessage::SetIsReplyingTo { id } => {
                let item = self.content.get(&id)?;
                let message = item.as_message()?;
                let event_id = item.event_id()?;

                if let Some(old_id) = self.replying_to.replace(id)
                    && old_id != id
                {
                    self.content.get_mut(&old_id);
                }
                self.content.get_mut(&id);

                Some(TimelineAction::SetIsReplyingTo { message, event_id })
            }
            TimelineMessage::Loaded {
                timeline,
                power_levels,
            } => {
                tracing::debug!("ChatTimeline for room {} loaded", self.room_id,);
                self.timeline = Some(timeline);
                self.power_levels = power_levels;
                self.recalculate_with_power_levels();
                // Fresh content means the placeholders are new, so measure them
                // again even if their bounds match the previous chat's.
                self.measure_generation = next_measure_generation();

                self.messages_version += 1;

                self.restored_scroll = true;
                Some(TimelineAction::Run(self.restore_scroll_task()))
            }
            TimelineMessage::Diffs(diffs) => {
                tracing::debug!(
                    "ChatTimeline for room {} applying {} diff(s)",
                    self.room_id,
                    diffs.len(),
                );

                let mut prepended = false;
                let mut appended = false;

                for diff in &diffs {
                    match diff {
                        VectorDiff::PushFront { .. } => prepended = true,
                        VectorDiff::Insert { index, .. } if *index == 0 => prepended = true,
                        // An insert at the very end lands below the view just
                        // like a push back does.
                        VectorDiff::Insert { index, .. } if *index >= self.content.len() => {
                            appended = true;
                        }
                        VectorDiff::PushBack { .. } | VectorDiff::Append { .. } => appended = true,
                        _ => {}
                    }
                }

                // Messages inserted above or below the view move the end the
                // offset is measured from, so the view would drift up by their
                // height. The scroll handler holds the view where it was, but
                // only once it was moved by hand, since a chat that was never
                // scrolled belongs on the newest message.
                if (prepended || appended) && !self.at_bottom && self.scrolled_by_user {
                    self.holding = Some(self.last_translation);
                    self.hold_growth = false;
                } else if prepended {
                    self.holding = None;
                }

                if prepended || appended {
                    self.pagination_retries = 0;
                }

                // A row is only rebuilt when something asks for it, so remember
                // the one that stops being last and rebuild it below.
                let previous_last = if appended {
                    self.content.len().checked_sub(1)
                } else {
                    None
                };

                for diff in diffs {
                    match diff {
                        VectorDiff::Append { values } => {
                            for value in values {
                                self.content.push(value.key(), value);
                            }
                        }
                        VectorDiff::Clear => self.content = list::Content::new(),
                        VectorDiff::Insert { index, value } => {
                            self.content.insert(index, value.key(), value);
                        }
                        VectorDiff::PopBack => {
                            if !self.content.is_empty() {
                                self.content.remove(self.content.len() - 1);
                            }
                        }
                        VectorDiff::PopFront => {
                            if !self.content.is_empty() {
                                self.content.remove(0);
                            }
                        }
                        VectorDiff::PushBack { value } => {
                            self.content.push(value.key(), value);
                        }
                        VectorDiff::PushFront { value } => {
                            self.content.insert(0, value.key(), value);
                        }
                        VectorDiff::Remove { index } => {
                            self.content.remove(index);
                        }
                        VectorDiff::Reset { values } => {
                            self.content = list::Content::with_items(
                                values
                                    .into_iter()
                                    .map(|event| (event.key(), event))
                                    .collect(),
                            );
                        }
                        VectorDiff::Set { index, value } => {
                            if let Some(slot) = self.content.get_index_mut(index) {
                                *slot = value;
                            }
                        }
                        VectorDiff::Truncate { length } => {
                            while self.content.len() > length {
                                self.content.remove(self.content.len() - 1);
                            }
                        }
                    }
                }

                // It still has the padding and spacing of a last message, so
                // rebuild it now that it is not the last one anymore.
                if let Some(index) = previous_last
                    && index + 1 < self.content.len()
                {
                    self.content.get_index_mut(index);
                }

                self.messages_version += 1;

                if !self.restored_scroll && !self.content.is_empty() {
                    self.restored_scroll = true;
                    Some(TimelineAction::Run(self.restore_scroll_task()))
                } else {
                    None
                }
            }
            TimelineMessage::Scroll { position, by_user } => {
                // Whether the newest message is on screen is measured
                // from the list's geometry below, which every frame reports.
                self.scroll_position = position;
                self.pagination_retries = 0;

                if by_user {
                    self.scrolled_by_user = true;
                }

                None
            }
            TimelineMessage::ScrolledFromTop(metrics) => {
                let previous_content = self.last_content_height;

                self.scrolled_from_top = metrics.translation;
                self.last_translation = metrics.translation;
                self.last_content_height = metrics.content;

                // The offset counts from the bottom, so how far the list sits
                // from it says whether the newest message is on screen.
                let was_at_bottom = self.at_bottom;
                let viewport = self.viewport_bounds.height;
                if viewport > 0.0 {
                    let scroll_range = (metrics.content - viewport).max(0.0);
                    self.set_at_bottom(scroll_range - metrics.translation <= 0.5);
                }
                let reached_bottom = self.at_bottom && !was_at_bottom;

                // The offset is measured from the newest message, so content
                // growing below the view slides the rows on screen up with it.
                let content_changed = (metrics.content - previous_content).abs() >= 0.5;

                if self.at_bottom {
                    self.holding = None;
                } else if let Some(held) = self.holding {
                    if content_changed {
                        self.hold_growth = true;

                        let delta = metrics.translation - held;

                        if delta.abs() >= 0.5 {
                            return Some(TimelineAction::Run(operate(scroll_by(
                                SCROLLABLE_ID,
                                AbsoluteOffset { x: 0.0, y: delta },
                                w::operation::Animation::Instant,
                            ))));
                        }
                    } else if self.hold_growth {
                        self.holding = None;
                    }
                }

                if let Some(action) = self.pagination_for_visible_skeleton() {
                    return Some(action);
                }

                // Scrolled back down to the newest message, which read tracking
                // had to hold back while older ones were on screen.
                if reached_bottom {
                    return self.try_mark_remote_message_read();
                }

                None
            }
            TimelineMessage::ChatAreaBounds(bounds) => {
                self.tile_bounds = bounds;
                None
            }
            TimelineMessage::ViewportBounds(bounds) => {
                self.viewport_bounds = bounds;
                None
            }
            TimelineMessage::OlderSkeletonBounds(bounds) => {
                self.older_skeleton_bounds = Some(bounds);
                self.pagination_for_visible_skeleton()
            }
            TimelineMessage::NewerSkeletonBounds(bounds) => {
                self.newer_skeleton_bounds = Some(bounds);
                self.pagination_for_visible_skeleton()
            }
            TimelineMessage::RestoreScrollPosition => {
                // This timeline is being shown, and the widget tree it draws
                // into may have been left behind by another room, whose
                // measurements would not be reported again. Ask for fresh ones.
                self.measure_generation = next_measure_generation();

                if self.content.is_empty() {
                    // Nothing loaded yet -- `Loaded`/`Diffs` will snap once
                    // there's actually content to snap against.
                    return None;
                }

                self.restored_scroll = true;
                Some(TimelineAction::Run(self.restore_scroll_task()))
            }
            TimelineMessage::KeyboardEvent(event) => {
                if let iced::keyboard::Event::KeyPressed { key, modifiers, .. } = event {
                    let length = self.content.len();

                    if key == Character("i".into()) {
                        return Some(TimelineAction::FocusInput);
                    }

                    if key == Character("r".into()) {
                        let id = self.focused_message_id?;
                        return self.update(TimelineMessage::SetIsReplyingTo { id });
                    }

                    if key == Character("t".into()) {
                        let timeline_item = self.content.get(self.focused_message_id.as_ref()?)?;

                        if let Some(message) = timeline_item.as_message() {
                            let event_id = timeline_item.event_id()?;
                            let is_pinned = timeline_item.is_pinned();
                            return Some(TimelineAction::OpenModifyItem(Modifymessage::pin(
                                self.timeline.clone()?,
                                event_id,
                                message,
                                is_pinned,
                            )));
                        }
                    }

                    if key == Character("d".into()) {
                        let timeline_item = self.content.get(self.focused_message_id.as_ref()?)?;
                        let message = timeline_item.as_message()?;
                        return Some(TimelineAction::OpenModifyItem(Modifymessage::delete(
                            self.timeline.clone()?,
                            message,
                        )));
                    }

                    if key == Character("e".into()) {
                        let id = self.focused_message_id?;
                        let can_edit = self.user_can_send
                            && self.content.get(&id).is_some_and(|item| item.booleans().1);

                        if can_edit {
                            return self.update(TimelineMessage::SetIsEditing { id });
                        }

                        return None;
                    }

                    if key == iced::keyboard::Key::Character("k".into()) {
                        if modifiers.shift() {
                            return self.scroll_page(PaginationDirection::Backward);
                        }

                        let mut new_focus_index = match self
                            .focused_message_id
                            .as_ref()
                            .and_then(|id| self.content.index_map().get_index_of(id))
                        {
                            Some(focus) if focus > 0 => focus - 1,
                            Some(_) => {
                                // Already on the topmost row, so there is
                                // nothing older to focus. Scroll up instead so
                                // the list paginates backward.
                                return self.scroll_page(PaginationDirection::Backward);
                            }
                            None => self.last_message_index()?,
                        };

                        while let Some((id, item)) =
                            self.content.index_map().get_index(new_focus_index)
                        {
                            if item.is_message() {
                                tracing::debug!("Focusing message on index {new_focus_index}");

                                // Mark the previously and newly focused message to be updated
                                // by calling the get_mut method. The messages will then be
                                // internally marked as updated and be rerendered.
                                if let Some(old_id) = self.focused_message_id.take() {
                                    self.content.get_mut(&old_id);
                                }
                                self.content.get_mut(id);

                                self.focused_message_id = Some(*id);

                                // A focused last message means the viewport
                                // is on the room's end: nothing left to load
                                // forward, and messages arriving now are
                                // being watched.
                                // if Some(new_focus_index) == self.last_message_index() {
                                //     self.reached_bottom = true;
                                // }

                                let task = operate(sweeten::widget::list::FindItemBounds::new(
                                    Some(LIST_ID),
                                    new_focus_index,
                                ))
                                .map(TimelineMessage::ScrollTo);
                                return Some(TimelineAction::Perform(task));
                            }
                            if new_focus_index == 0 {
                                break;
                            }
                            new_focus_index -= 1;
                        }

                        // Nothing older is loaded. Scroll up instead, so the
                        // list reaches its top edge and paginates backward.
                        return self.scroll_page(PaginationDirection::Backward);
                    }

                    if key == iced::keyboard::Key::Character("j".into()) {
                        if modifiers.shift() {
                            return self.scroll_page(PaginationDirection::Forward);
                        }

                        let mut new_focus_index = match self
                            .focused_message_id
                            .as_ref()
                            .and_then(|id| self.content.index_map().get_index_of(id))
                        {
                            Some(focus) if focus + 1 >= length => {
                                return self.scroll_page(PaginationDirection::Forward);
                            }
                            Some(focus) => focus + 1,
                            None => self.last_message_index()?,
                        };

                        while let Some((id, item)) =
                            self.content.index_map().get_index(new_focus_index)
                        {
                            if item.is_message() {
                                tracing::debug!("Focusing message on index {new_focus_index}");

                                // Mark the previously and newly focused message to be updated
                                // by calling the get_mut method. The messages will then be
                                // internally marked as updated and be rerendered.
                                if let Some(old_id) = self.focused_message_id.take() {
                                    self.content.get_mut(&old_id);
                                }
                                self.content.get_mut(id);

                                self.focused_message_id = Some(*id);

                                // A focused last message means the viewport
                                // is on the room's end: nothing left to load
                                // forward, and messages arriving now are
                                // being watched.
                                // if Some(new_focus_index) == self.last_message_index() {
                                //     self.reached_bottom = true;
                                // }

                                let task = operate(sweeten::widget::list::FindItemBounds::new(
                                    Some(LIST_ID),
                                    new_focus_index,
                                ))
                                .map(TimelineMessage::ScrollTo);
                                return Some(TimelineAction::Perform(task));
                            }
                            if new_focus_index >= length - 1 {
                                break;
                            }
                            new_focus_index += 1;
                        }

                        // Nothing newer is loaded, so scroll down to reach the
                        // bottom edge and let it paginate forward.
                        self.scroll_page(PaginationDirection::Forward)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            TimelineMessage::ScrollTo(opt_rect) => {
                let rect = opt_rect?;
                tracing::debug!("Item to scroll to is at y: {}", rect.y);
                Some(TimelineAction::Run(scroll_to_reveal::<()>(
                    SCROLLABLE_ID,
                    rect,
                    w::operation::Animation::Smooth,
                )))
            }
            TimelineMessage::PaginationRetry => self.pagination_for_visible_skeleton(),
            TimelineMessage::FillsParentNot => {
                if self.reached_top {
                    None
                } else {
                    self.pagination_task(PaginationDirection::Backward, 30)
                }
            }
            TimelineMessage::LastMessageRendered { id } => {
                self.rendered_newest_id = Some(id);
                self.try_mark_remote_message_read()
            }
            TimelineMessage::WindowFocused => {
                self.poke_read_marker();
                self.try_mark_remote_message_read()
            }
            TimelineMessage::None => None,
        }
    }

    fn view(&self) -> iced::Element<'static, TimelineMessage> {
        let theme = theme();
        let structure = structure();

        let reached_top = self.reached_top;
        let reached_bottom = self.reached_bottom;

        let focused_id = self.focused_message_id;

        // Only the newest row carries the read indication, so mark it to
        // report being rendered. A system message counts here too.
        let newest_id = self.newest_row().map(|(id, _)| id);

        let help_state = help_state();

        let timezone = *self.timezone.borrow();
        let hour_format = *self.hour_format.borrow();
        let date_format = *self.date_format.borrow();
        let data_size_unit = *self.data_size_unit.borrow();

        let room = self.room.clone();

        let hovered_item = self.hovered_item;
        let hovered_media_item = self.hovered_media_item;
        let editing_item = self.editing_item;
        let replying_to = self.replying_to;

        let length = self.content.len();

        // Focused and at the bottom means everything is in view anyway, so the
        // unread line is hidden instead of flashing until our receipt arrives.
        // Once the newest row is marked read it stays hidden while scrolled up
        // too, until a newer row arrives.
        let hide_read_marker =
            (self.at_bottom && self.state.window_focused()) || self.read_up_to_newest();

        let skeleton_row =
            |padding: Padding| w::container(skeleton(structure, theme.text.dim)).padding(padding);

        let mut column = w::Column::new();

        if !reached_top {
            column = column.push_element(track_bounds_after(
                skeleton_row(padding::bottom(structure.small_gap)),
                self.measure_generation,
                TimelineMessage::OlderSkeletonBounds,
            ));
        }

        column = column.push_element(fills_parent(
            list(self.content.clone(), move |index, id, item| {
                if hide_read_marker && matches!(&**item, TimelineEvent::ReadMarker) {
                    return EMPTY_WIDGET.boxed();
                }

                let is_focused = focused_id.as_ref().is_some_and(|i| *i == id);
                let is_hovered = hovered_item.as_ref().is_some_and(|(i, _)| *i == id);
                let media_hovered = hovered_media_item.as_ref().is_some_and(|i| *i == id);
                let is_editing = editing_item.as_ref().is_some_and(|i| *i == id);
                let is_being_replied_to = replying_to.as_ref().is_some_and(|i| *i == id);
                let room = room.clone();
                let content = lazy_editing(
                    (
                        item.clone(),
                        is_focused,
                        is_hovered,
                        media_hovered,
                        timezone,
                        hour_format,
                        date_format,
                        data_size_unit,
                    ),
                    move |(
                        item,
                        is_focused,
                        is_hovered,
                        media_hovered,
                        timezone,
                        hour_format,
                        date_format,
                        data_size_unit,
                    )| {
                        // Safe the same way `ChatInput`'s own content pointer is: the only other place this
                        // gets dereferenced mutably is `TimelineItem::update`, which never runs concurrently
                        // with this view construction.
                        let editing_content = if is_editing {
                            unsafe { editing_content_ptr(&room.room_id()).map(|ptr| &*ptr) }
                        } else {
                            None
                        };

                        render_event(
                            item,
                            theme,
                            structure,
                            *is_focused,
                            *is_hovered,
                            *media_hovered,
                            help_state,
                            index,
                            &room,
                            editing_content,
                            is_being_replied_to,
                            *timezone,
                            *hour_format,
                            *date_format,
                            *data_size_unit,
                        )
                        .map_el(move |message| TimelineMessage::Item { id, message })
                        // item.view(theme, structure, *is_focused, help_state, index, &room)
                        //     .map_el(move |msg| TimelineMessage::Item {
                        //         id: id.clone(),
                        //         message: msg,
                        //     })
                    },
                );
                // Bottom padding on the last row, so the newest
                // message isn't flush against the input box. The
                // wrapper must keep the same widget type whether
                // or not the row is last because of the virtualized list
                //  tree, and swapping container
                // for bare content changes the tree shape.
                let row = w::container(content)
                    .padding(if index == length - 1 {
                        padding::bottom(structure.gap * 3.0)
                    } else {
                        iced::Padding::ZERO
                    })
                    .boxed();

                // Only the newest row reports being rendered; the others
                // report a harmless no-op.
                let message = if newest_id == Some(id) {
                    TimelineMessage::LastMessageRendered { id }
                } else {
                    TimelineMessage::None
                };
                crate::components::on_appear(row, message).into()
            })
            .id(LIST_ID),
            || TimelineMessage::FillsParentNot,
        ));

        if !reached_bottom {
            column = column.push_element(track_bounds_after(
                skeleton_row(padding::top(structure.small_gap)),
                self.measure_generation,
                TimelineMessage::NewerSkeletonBounds,
            ));
        }

        let mut stack = w::stack![
            w::container(track_scroll(
                track_bounds_after(
                    themed_scrollable(
                        w::container(column)
                            .clip(true)
                            .width(Fill)
                            .height(Fill)
                            .align_bottom(Fill),
                        theme,
                        structure,
                    )
                    .spacing(structure.small_gap)
                    .width(Fill)
                    .anchor_bottom()
                    .smooth_scroll(true)
                    .on_scroll(move |scroll| {
                        let viewport = scroll.destination();
                        let position = viewport.absolute_offset();

                        TimelineMessage::Scroll {
                            position,
                            by_user: scrolled_by_user(scroll.source),
                        }
                    })
                    .id(SCROLLABLE_ID),
                    self.measure_generation,
                    TimelineMessage::ViewportBounds,
                ),
                SCROLLABLE_ID,
                TimelineMessage::ScrolledFromTop,
            ))
            .width(Fill)
            .align_bottom(Fill),
        ]
        .height(Fill);

        let Some(timeline) = self.timeline.clone() else {
            return track_bounds(stack, TimelineMessage::ChatAreaBounds).boxed();
        };
        let Some((hovered_item_id, bounds)) = self.hovered_item else {
            return track_bounds(stack, TimelineMessage::ChatAreaBounds).boxed();
        };
        let Some(item) = self.content.get(&hovered_item_id) else {
            return track_bounds(stack, TimelineMessage::ChatAreaBounds).boxed();
        };
        let event_id = item.event_id();
        let (is_own, is_editable, can_be_replied_to) = item.booleans();
        let is_pinned = item.is_pinned();
        let message = item.as_message();
        let copyable_text = item.copyable_text();
        let source = item.source();

        let can_edit = is_editable && self.user_can_send;
        let can_reply = can_be_replied_to && self.user_can_send;
        let can_pin = if self.user_can_pin
            && let Some(event_id) = event_id.clone()
        {
            Some(event_id)
        } else {
            None
        };
        let can_redact = if is_own {
            self.user_can_redact_own
        } else {
            self.user_can_redact_other
        };

        let scrolled_from_top = self.scrolled_from_top;
        let tile_bounds = self.tile_bounds;

        let menu_timeline = timeline.clone();
        let menu_room_id = self.room_id.clone();
        let menu_message = message.clone();

        let menu_can_pin = can_pin.clone();

        let menu_copyable_text = copyable_text.clone();
        let menu_source = source.clone();

        let context_menu_catcher: Element<'static, ContextMenu> = w::float(
            sweeten::widget::mouse_area(
                Space::new()
                    .width(bounds.width)
                    .height(bounds.height)
                    .boxed(),
            )
            .on_right_press(move |position, _| ContextMenu {
                // `position` is local to this catcher's own bounds (per
                // sweeten's `position_in`), so shift it by the row's
                // absolute position to land in the same window-space
                // coordinates as `bounds`.
                position: Point::new(
                    bounds.x + position.x,
                    bounds.y - scrolled_from_top + position.y,
                ),
                direction: iced::overlay::Position::BottomLeft,
                kind: ContextMenuKind::message(
                    menu_timeline.clone(),
                    menu_message.clone(),
                    menu_source.clone(),
                    menu_copyable_text.clone(),
                    hovered_item_id,
                    menu_room_id.clone(),
                    is_pinned,
                    can_edit,
                    can_reply,
                    menu_can_pin.clone(),
                    can_redact,
                ),
            }),
        )
        .translate(move |own_bounds, _| {
            let target_x = bounds.x;
            let target_y = bounds.y - scrolled_from_top;

            Vector::new(target_x - own_bounds.x, target_y - own_bounds.y)
        })
        .boxed();

        stack = stack
            .push_element(
                context_menu_catcher.map_el(|menu| TimelineMessage::ContextMenu(Box::new(menu))),
            )
            .push_element(
                w::float(render_timeline_item_buttons(
                    structure,
                    theme,
                    message.clone(),
                    hovered_item_id,
                    is_pinned,
                    can_edit,
                    can_reply,
                    can_pin,
                    can_redact,
                    copyable_text.clone(),
                    source.clone(),
                ))
                .translate(move |own_bounds, _| {
                    let target_x = bounds.x + bounds.width - own_bounds.width;
                    let target_y = bounds.y - scrolled_from_top - own_bounds.height * 0.75;

                    // Never let the buttons render outside the chat tile --
                    // clamp the target into `tile_bounds` before converting
                    // it into an offset from the float's own position.
                    let min_x = tile_bounds.x;
                    let max_x = (tile_bounds.x + tile_bounds.width - own_bounds.width).max(min_x);
                    let min_y = tile_bounds.y;
                    let max_y = (tile_bounds.y + tile_bounds.height - own_bounds.height).max(min_y);

                    let clamped_x = target_x.clamp(min_x, max_x);
                    let clamped_y = target_y.clamp(min_y, max_y);

                    Vector::new(clamped_x - own_bounds.x, clamped_y - own_bounds.y)
                }),
            );

        track_bounds(stack, TimelineMessage::ChatAreaBounds).boxed()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_timeline_item_buttons(
    structure: Structure,
    theme: Theme,
    message: Option<Arc<Message>>,
    item_id: TimelineEventId,
    is_pinned: bool,
    can_edit: bool,
    can_reply: bool,
    can_pin: Option<Arc<OwnedEventId>>,
    can_redact: bool,
    copyable_text: Option<Arc<String>>,
    source: Option<Arc<String>>,
) -> Element<'static, TimelineMessage> {
    let mut buttons = Vec::new();

    let button_size = structure.chat.small_icon_size;
    let convert_message = |message| TimelineMessage::Item {
        id: item_id,
        message,
    };

    let button = move |icon: &'static str,
                       message: TimelineItemMessage,
                       hover_bg: DePlaceColor,
                       color: DePlaceColor,
                       hover_color: DePlaceColor| {
        animated_button(phosphor_icon(icon).size(button_size))
            .padding(structure.small_gap / 2.0)
            .on_press(convert_message(message))
            .style(
                ButtonStyle::default()
                    .with_hovered_background(hover_bg)
                    .text_colors(color, hover_color)
                    .both_borders(border::rounded(structure.semi_small_border_radius())),
            )
    };

    let button_direct = move |icon: &'static str,
                              message: TimelineMessage,
                              hover_bg: DePlaceColor,
                              color: DePlaceColor,
                              hover_color: DePlaceColor| {
        animated_button(phosphor_icon(icon).size(button_size))
            .padding(structure.small_gap / 2.0)
            .on_press(message)
            .style(
                ButtonStyle::default()
                    .with_hovered_background(hover_bg)
                    .text_colors(color, hover_color)
                    .both_borders(border::rounded(structure.semi_small_border_radius())),
            )
    };

    if can_edit {
        buttons.push(button_direct(
            EDIT_ICON,
            TimelineMessage::SetIsEditing { id: item_id },
            theme.solid_hover_bg,
            theme.text.dim,
            theme.text.normal,
        ));
    }

    if can_reply {
        buttons.push(button_direct(
            REPLY_ICON,
            TimelineMessage::SetIsReplyingTo { id: item_id },
            theme.solid_hover_bg,
            theme.text.dim,
            theme.text.normal,
        ));
    }

    if let Some(copyable_text) = copyable_text {
        buttons.push(button(
            COPY_ICON,
            TimelineItemMessage::CopyText(copyable_text.clone()),
            theme.solid_hover_bg,
            theme.text.dim,
            theme.text.normal,
        ));
    }

    if let Some(source) = source {
        buttons.push(button(
            SOURCE_ICON,
            TimelineItemMessage::CopyText(source.clone()),
            theme.solid_hover_bg,
            theme.text.dim,
            theme.text.normal,
        ));
    }

    if let Some(event_id) = can_pin
        && let Some(message) = message.clone()
    {
        buttons.push(button(
            if is_pinned { UNPIN_ICON } else { PIN_ICON },
            TimelineItemMessage::OpenPinMenu {
                event_id,
                message,
                is_pinned,
            },
            theme.colors.pins,
            theme.colors.pins,
            theme.solid_bg,
        ));
    }

    if can_redact && let Some(message) = message {
        buttons.push(button(
            REDACT_ICON,
            TimelineItemMessage::OpenDeleteMenu(message),
            theme.colors.error,
            theme.colors.error,
            theme.solid_bg,
        ));
    }

    if !buttons.is_empty() {
        w::mouse_area(
            w::container(w::Row::with_children(buttons).spacing(structure.small_gap / 2.0))
                .style(move |_| ContainerStyle {
                    background: Some(theme.solid_bg.into()),
                    border: Border {
                        color: theme.border.into(),
                        width: structure.border_thickness,
                        radius: structure.semi_large_border_radius().into(),
                    },
                    ..Default::default()
                })
                .padding(structure.small_gap / 2.0),
        )
        .interaction(mouse::Interaction::Idle)
        .on_enter(TimelineMessage::ButtonsHovered {
            item_id,
            hovered: true,
        })
        .on_exit(TimelineMessage::ButtonsHovered {
            item_id,
            hovered: false,
        })
        .boxed()
    } else {
        EMPTY_WIDGET.boxed()
    }
}
