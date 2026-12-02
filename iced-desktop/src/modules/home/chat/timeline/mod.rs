use std::collections::BTreeSet;
use std::rc::Rc;

use chrono_tz::Tz;
use deplace_core::PaginationDirection;
use deplace_core::matrix_api::attachments::download_file_to_picked;
use deplace_core::matrix_api::messages::RoomSendingExt;
use deplace_core::settings::{DataSizeUnit, DateFormat, HourFormat, SystemMessageType};
use enumset::EnumSet;
use iced::{
    Vector,
    advanced::widget::{
        operate,
        operation::scrollable::{AbsoluteOffset, RelativeOffset, scroll_by, snap_to},
    },
    keyboard::Key::Character,
    widget::operation::{self, scrollable::scroll_to_reveal},
};
use macros::iced_cache;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::{
    events::{MessageLikeEventType, StateEventType, room::power_levels::RoomPowerLevels},
    room_version_rules::AuthorizationRules,
};
use matrix_sdk_ui::{Timeline, eyeball_im::VectorDiff, timeline::TimelineEventItemId};
use messages::{MessageEvent, TimelineItem, TimelineItemAction, TimelineItemMessage};
use sweeten::widget::list;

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
        overlay::{ContextMenu, ContextMenuKind, ModifyItem},
    },
};

pub mod messages;

const LIST_ID: iced::widget::Id = iced::widget::Id::new("list");

#[derive(Clone)]
pub enum TimelineMessage {
    Item {
        id: String,
        message: TimelineItemMessage,
    },
    PinnedEventIds(BTreeSet<OwnedEventId>),
    Loaded {
        timeline: Arc<Timeline>,
        initial: Arc<IndexMap<String, Arc<TimelineItem>>>,
        power_levels: Arc<RoomPowerLevels>,
    },
    Diffs(Vec<VectorDiff<(String, Arc<TimelineItem>)>>),
    None,
    Scroll {
        position: RelativeOffset,
    },
    ScrolledFromTop(ScrollMetrics),
    ButtonsHovered {
        id: String,
        hovered: bool,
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
        id: String,
    },
    /// The window regained focus, so a room whose newest message was
    /// rendered earlier may now count as read.
    WindowFocused,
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
            Self::PinnedEventIds(..) => "PinnedEventIds",
            Self::Loaded { .. } => "Loaded",
            Self::Diffs(..) => "Diffs",
            Self::None => "None",
            Self::Scroll { .. } => "Scroll",
            Self::ScrolledFromTop(..) => "ScrolledFromTop",
            Self::ButtonsHovered { .. } => "ButtonsHovered",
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
        };
        write!(f, "{name}")
    }
}

pub enum TimelineAction {
    SetIsReplyingTo {
        message: Arc<MessageEvent>,
        event_id: OwnedEventId,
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
    OpenModifyItem(ModifyItem),
    OpenMediaOverlay(OverlayMediaType),
    FocusInput,
    JoinCall,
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

/// Where the view was before content grew below it.
#[derive(Clone, Copy)]
struct ContentAnchor {
    translation: f32,
    content: f32,
}

#[iced_cache(Clone)]
pub struct ChatTimeline {
    state: AppState,
    timeline: Option<Arc<Timeline>>,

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
    /// Where this room's scrollable was left, so it can be restored
    scroll_position: RelativeOffset,
    restored_scroll: bool,

    #[hash]
    room_id: OwnedRoomId,
    own_user_id: OwnedUserId,

    #[hash]
    previous_pinned_event_ids: BTreeSet<OwnedEventId>,

    reached_top: bool,
    reached_bottom: bool,
    loading_top: bool,
    loading_bottom: bool,

    hovered_item: Option<(String, Rectangle)>,
    #[hash]
    buttons_hovered: bool,
    #[hash]
    replying_to: Option<String>,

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
    /// Content grew below the view while it was scrolled up, so the view has to
    /// be held still: the offset is measured from the end, and the end moved.
    pending_append: Option<ContentAnchor>,
    /// Whether the newest messages are on screen, in which case content below
    /// them should scroll along instead of being held still.
    at_bottom: bool,
    /// Consecutive pagination attempts that did not bring any content in, so a
    /// pagination that keeps coming back empty can't spin.
    pagination_retries: u8,
    /// Bumped when this timeline is reshown, to force the bounds trackers to
    /// measure again even if the bounds are identical to the previous chat's.
    measure_generation: u64,

    content: list::Content<String, Arc<TimelineItem>>,
    #[hash]
    messages_version: u64,

    #[hash]
    focused_message_id: Option<String>,

    /// Row id of whichever message is currently showing the inline edit box, so
    /// that switching to a different message's edit box can poke just that one
    /// row back to plain text instead of touching every row in the timeline.
    editing_row_id: Option<String>,

    /// Row id of the newest message from someone else that has been rendered
    /// since it arrived, this is used to determine whether the user has read
    /// the newest messages and then to set local and remote read indicators
    rendered_last_message_id: Option<String>,
    /// Row id of the newest message from someone else that the read indication
    /// was already sent for, so it is sent at most once per message.
    marked_last_message_id: Option<String>,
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
            // `RelativeOffset` is anchor-relative: 0.0 (`START`) means "at
            // rest, at the anchor" -- the bottom, for `anchor_bottom()`.
            scroll_position: RelativeOffset::START,
            restored_scroll: false,

            room_id: room.room_id().to_owned(),
            own_user_id,

            previous_pinned_event_ids: initial_pinned_event_ids,

            reached_top: false,
            reached_bottom: true,
            loading_top: false,
            loading_bottom: false,

            hovered_item: None,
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
            pending_append: None,
            at_bottom: true,
            pagination_retries: 0,
            measure_generation: next_measure_generation(),

            content: list::Content::default(),
            messages_version: 0,
            focused_message_id: None,
            editing_row_id: None,
            rendered_last_message_id: None,
            marked_last_message_id: None,
            active: false,

            send_read_receipts: settings.send_read_markers.watch(),
        };
        timeline.recalculate_with_power_levels();
        timeline
    }

    fn restore_scroll_task(&self) -> Task<()> {
        operate(snap_to(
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
                "Older pagination for {} at translation {} with {} items",
                self.room_id,
                translation,
                self.content.len()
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
        if let Some(item_id) = self.replying_to.as_ref()
            && let Some(item) = self.content.get_mut(item_id)
        {
            Arc::make_mut(item).remove_replying();
        }
        self.replying_to = None;
    }

    // The hover buttons are rendered via `w::float`, which uses iced's overlay
    // system and always draws above the rest of the view -- including modal
    // overlays that are logically stacked on top. Clear hover state whenever a
    // modal opens so the floating buttons don't visually leak above it.
    pub fn clear_hover(&mut self) {
        if let Some((item_id, _)) = self.hovered_item.take()
            && let Some(item) = self.content.get_mut(&item_id)
        {
            Arc::make_mut(item).set_is_hovered(false);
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
    pub fn touch_all(&mut self) {
        // for index in 0..self.content.len() {
        //     self.content.get_index_mut(index);
        // }
    }

    /// Recomputes `connects_previous`/`previous_is_text_message` for a
    /// single index, applying the update only where it actually changed.
    /// Both only depend on the *previous* neighbor.
    fn refresh_previous_linkage(&mut self, index: usize) {
        let previous = index
            .checked_sub(1)
            .and_then(|p| self.content.get_index(p))
            .cloned();

        let Some(current) = self.content.get_index(index) else {
            return;
        };

        let connection = current.compute_connection(previous.as_deref());
        let prev_is_text = current.compute_prev_is_event(previous.as_deref());

        if connection.is_none() && prev_is_text.is_none() {
            return;
        }

        if let Some(item) = self.content.get_index_mut(index) {
            let item = Arc::make_mut(item);
            if let Some(connects_before) = connection {
                item.set_connection(connects_before);
            }
            if let Some(prev_is_text) = prev_is_text {
                item.set_previous_is_event(prev_is_text);
            }
        }
    }

    /// After a structural change at `index` (insert/remove/push/pop),
    /// refreshes `index` and the item right after it -- since the linkage
    /// only ever looks backward, those are the only two items whose
    /// `previous` neighbor could possibly have changed.
    fn refresh_previous_linkage_near(&mut self, index: usize) {
        self.refresh_previous_linkage(index);
        self.refresh_previous_linkage(index + 1);
    }

    /// Recomputes the previous-neighbor linkage for every item -- used
    /// after bulk operations (initial load, reset) where structure changed
    /// too broadly to target specific indices.
    fn refresh_all_previous_linkage(&mut self) {
        for index in 0..self.content.len() {
            self.refresh_previous_linkage(index);
        }
    }

    /// Index of the nearest `DateDivider` at or before `index`, if any.
    fn nearest_datedivider_at_or_before(&self, index: usize) -> Option<usize> {
        (0..=index).rev().find(|&i| {
            self.content
                .get_index(i)
                .is_some_and(|item| item.is_date_divider())
        })
    }

    /// Index of the nearest `DateDivider` strictly after `index`, if any.
    fn nearest_datedivider_after(&self, index: usize) -> Option<usize> {
        ((index + 1)..self.content.len()).find(|&i| {
            self.content
                .get_index(i)
                .is_some_and(|item| item.is_date_divider())
        })
    }

    /// Recomputes `depends_on_system_messages` for the `DateDivider` at
    /// `divider_index`, from a snapshot of the items after it, up to (not
    /// including) the next divider -- the only range it depends on.
    /// Snapshotting first avoids borrowing `self.content` both mutably and
    /// immutably at once.
    fn recompute_datedivider(&mut self, divider_index: usize) {
        let mut rest = Vec::new();
        for i in (divider_index + 1)..self.content.len() {
            let Some(item) = self.content.get_index(i) else {
                break;
            };
            if item.is_date_divider() {
                break;
            }
            rest.push(item.clone());
        }

        if let Some(item) = self.content.get_index_mut(divider_index) {
            Arc::make_mut(item).recompute_datedivider_types(rest.iter().map(Arc::as_ref));
        }
    }

    /// After a structural change at `index` (insert/remove), refreshes the
    /// nearest `DateDivider` at or before `index` -- since a divider's scan
    /// only ever looks forward from its own position, that's the only one
    /// whose range could reach `index`. If a `DateDivider` landed exactly at
    /// `index` (freshly inserted, or shifted there by a removal), it's a
    /// boundary the divider after it now depends on, so that one is
    /// refreshed too.
    fn refresh_datedivider_near(&mut self, index: usize) {
        let Some(divider_index) = self.nearest_datedivider_at_or_before(index) else {
            return;
        };
        self.recompute_datedivider(divider_index);

        if divider_index == index
            && let Some(next_index) = self.nearest_datedivider_after(index)
        {
            self.recompute_datedivider(next_index);
        }
    }

    /// Recomputes `depends_on_system_messages` for every `DateDivider` --
    /// used after bulk operations (initial load, reset) where structure
    /// changed too broadly to target specific indices.
    fn refresh_all_datedividers(&mut self) {
        for index in 0..self.content.len() {
            if self
                .content
                .get_index(index)
                .is_some_and(|item| item.is_date_divider())
            {
                self.recompute_datedivider(index);
            }
        }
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
    ///
    /// TODO: This still needs to be implemented, the sidebar and timeline
    /// must coordinate so that if the window is focused and the timeline
    /// is at the bottom, then the unread message marker shouldn't flash or
    /// something.
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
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
                .is_some_and(|(_, item)| item.message_event().is_some())
            {
                return Some(index);
            }
            index = index.checked_sub(1)?;
        }
    }

    /// The row id and event id of the newest message sent by someone else.
    fn last_remote_message(&self) -> Option<(String, OwnedEventId)> {
        (0..self.content.len()).rev().find_map(|index| {
            let items = self.content.index_map();
            let (id, item) = items.get_index(index)?;
            let (is_own, ..) = item.booleans();
            if is_own {
                return None;
            }
            Some((id.clone(), item.event_id()?))
        })
    }

    /// Read tracking: a room counts as fully read once the newest message
    /// from someone else has been rendered and the window was focused at
    /// that point or afterwards. When that happens, everything up to that
    /// message is marked read by sending the read marker (`m.fully_read`,
    /// ocal red marker) and the public read receipt
    /// (`m.read`, what other users see) in a single request.
    fn try_mark_remote_message_read(&mut self) -> Option<TimelineAction> {
        if !*self.send_read_receipts.borrow() {
            return None;
        }

        let timeline = self.timeline.clone()?;
        let (item_id, event_id) = self.last_remote_message()?;

        // The newest message from someone else hasn't been rendered yet, so
        // the room can't count as read.
        if self.rendered_last_message_id.as_deref() != Some(item_id.as_str()) {
            return None;
        }
        // Already marked so sending again wouldn't move the receipts forward.
        if self.marked_last_message_id.as_deref() == Some(item_id.as_str()) {
            return None;
        }
        // Not focused at rendering time, wait until the window regains focus.
        if !self.state.window_focused() {
            return None;
        }

        self.marked_last_message_id = Some(item_id);

        // Remember how far we read, and clear the badges right away, waiting
        // for the next sync to confirm the receipts would leave them up for a
        // round trip, and the marker keeps the stale ones from coming back.
        self.state
            .mark_room_seen(self.room.room_id().to_owned(), event_id.clone());
        self.room.clear_notification_counts();

        if !self.state.settings().get_send_read_markers() {
            return None;
        }

        Some(TimelineAction::Run(Task::future(async move {
            let receipts = matrix_sdk::room::Receipts::new()
                .fully_read_marker(event_id.clone())
                .public_read_receipt(event_id);
            if let Err(e) = timeline.send_multiple_receipts(receipts).await {
                tracing::warn!("Failed to send read receipts: {e}");
            }
        })))
    }

    fn fetch_missing_replies<'a>(
        &self,
        items: impl IntoIterator<Item = &'a Arc<TimelineItem>>,
    ) -> Option<Task<()>> {
        let timeline = self.timeline.clone()?;

        let tasks: Vec<Task<()>> = items
            .into_iter()
            .filter_map(|item| item.reply_to_fetch().cloned())
            .map(|event_id| {
                let timeline = timeline.clone();
                Task::future(async move {
                    if let Err(e) = timeline.fetch_details_for_event(&event_id).await {
                        tracing::warn!("Failed to fetch reply details for {event_id}: {e}");
                    }
                })
            })
            .collect();

        (!tasks.is_empty()).then(|| Task::batch(tasks))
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

        // Cloned first: bailing out after setting the flag would leave this
        // direction marked as loading forever, and it would never paginate
        // again.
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
        timeline: Arc<Timeline>,
        initial: Arc<IndexMap<String, Arc<TimelineItem>>>,
        power_levels: Arc<RoomPowerLevels>,
    ) -> Option<TimelineAction> {
        let length = initial.len();
        tracing::debug!(
            "ChatTimeline for room {} loaded with {} initial items",
            self.room_id,
            length
        );
        self.timeline = Some(timeline);
        self.power_levels = power_levels;
        self.recalculate_with_power_levels();

        self.content = list::Content::with_items((*initial).clone());
        self.refresh_all_previous_linkage();
        self.refresh_all_datedividers();
        self.messages_version += 1;

        self.restored_scroll = true;
        let fetch_replies = self.fetch_missing_replies(initial.values());
        Some(TimelineAction::Run(Task::batch(
            [Some(self.restore_scroll_task()), fetch_replies]
                .into_iter()
                .flatten(),
        )))
    }

    fn find_event(&self, event_id: &EventId) -> Option<(usize, String)> {
        self.content
            .index_map()
            .iter()
            .enumerate()
            .find(|(_, (_, item))| item.event_id_ref().is_some_and(|e| e == event_id))
            .map(|(index, (id, _))| (index, id.clone()))
    }
}

impl IcedWidget<TimelineMessage, TimelineAction> for ChatTimeline {
    fn update(&mut self, message: TimelineMessage) -> Option<TimelineAction> {
        match message {
            TimelineMessage::PinnedEventIds(pinned_ids) => {
                for event_id in self
                    .previous_pinned_event_ids
                    .symmetric_difference(&pinned_ids)
                {
                    let Some(id) = self.content.index_map().values().find_map(|item| {
                        if item.event_id_ref() == Some(event_id) {
                            Some(item.id.clone())
                        } else {
                            None
                        }
                    }) else {
                        continue;
                    };

                    if let Some(item) = self.content.get_mut(&id) {
                        Arc::make_mut(item).set_pinned(pinned_ids.contains(event_id));
                    }
                }

                self.previous_pinned_event_ids = pinned_ids;

                None
            }
            TimelineMessage::ContextMenu(menu) => Some(TimelineAction::ContextMenu(menu)),
            TimelineMessage::HelpHover(help_key) => Some(TimelineAction::HelpHover(help_key)),
            TimelineMessage::ButtonsHovered { id, hovered } => {
                if self
                    .hovered_item
                    .as_ref()
                    .is_some_and(|(old_id, _)| old_id != id.as_str())
                {
                    return None;
                }

                self.buttons_hovered = hovered;

                if !hovered {
                    self.hovered_item = None;
                    if let Some(item) = self.content.get_mut(&id) {
                        Arc::make_mut(item).set_is_hovered(false);
                    }
                }
                None
            }
            TimelineMessage::Item { id, message } => {
                let timeline = self.timeline.clone()?;

                let Some(item) = self.content.get_mut(&id) else {
                    tracing::warn!("No item found for id {}", id);
                    return None;
                };

                let res = match Arc::make_mut(item).update(message)? {
                    TimelineItemAction::JoinCall => Some(TimelineAction::JoinCall),
                    TimelineItemAction::CopyText(text) => {
                        Some(TimelineAction::Run(iced::clipboard::write(text).map(|r| {
                            if let Err(e) = r {
                                tracing::error!("Failed to write to clipboard: {:?}", e);
                            }
                        })))
                    }
                    TimelineItemAction::DownloadFile { source, file_name } => {
                        let state = self.state.clone();
                        Some(TimelineAction::Run(Task::future(async move {
                            download_file_to_picked(source, file_name, state).await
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
                    TimelineItemAction::OpenDeleteMenu(identifier) => {
                        item.message_event().map(|event| {
                            TimelineAction::OpenModifyItem(ModifyItem::delete(
                                timeline, identifier, event,
                            ))
                        })
                    }
                    TimelineItemAction::OpenPinMenu {
                        event_id,
                        is_pinned,
                    } => {
                        if let Some(identifier) = item.identifier() {
                            item.message_event().map(|event| {
                                TimelineAction::OpenModifyItem(ModifyItem::pin(
                                    timeline, identifier, event_id, event, is_pinned,
                                ))
                            })
                        } else {
                            None
                        }
                    }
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
                        if let Some((old_id, _)) = &self.hovered_item
                            && old_id != &id
                            && let Some(old_item) = self.content.get_mut(old_id)
                        {
                            Arc::make_mut(old_item).set_is_hovered(false);
                        }

                        if self
                            .hovered_item
                            .as_ref()
                            .is_some_and(|(old_id, _)| old_id != &id)
                        {
                            self.buttons_hovered = false;
                        }
                        self.hovered_item = Some((id.clone(), bounds));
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
                    TimelineItemAction::Update => {
                        self.messages_version += 1;
                        None
                    }
                    TimelineItemAction::SetIsReplyingTo { message, event_id } => {
                        if let Some(prev_replying_to_id) = self.replying_to.as_ref()
                            && let Some(item) = self.content.get_mut(prev_replying_to_id)
                        {
                            Arc::make_mut(item).remove_replying();
                        }
                        self.replying_to = Some(id.clone());
                        Some(TimelineAction::SetIsReplyingTo { message, event_id })
                    }
                    TimelineItemAction::ToggleReaction { reaction, event_id } => {
                        Some(TimelineAction::Run(Task::future(async move {
                            if let Err(e) = timeline
                                .toggle_reaction(
                                    &matrix_sdk_ui::timeline::TimelineEventItemId::EventId(
                                        event_id,
                                    ),
                                    reaction.as_ref(),
                                )
                                .await
                            {
                                tracing::error!("Failed to toggle reaction: {}", e);
                            }
                        })))
                    }
                    TimelineItemAction::SubmitEdit { event_id, text } => {
                        Arc::make_mut(item).remove_editing();
                        self.editing_row_id = None;
                        Some(TimelineAction::Run(Task::future(async move {
                            if let Err(e) = timeline.edit_message(event_id, text).await {
                                tracing::warn!("Failed to edit message: {}", e);
                            }
                        })))
                    }
                    TimelineItemAction::FocusEditBox => {
                        tracing::trace!("Starting edit");
                        // `id`'s own row is already poked for free by the `get_mut`
                        // above, but the *previous* edit box (if any) needs its own
                        // targeted poke to revert back to plain text, since it isn't
                        // the target of this message.
                        if let Some(old_id) = self.editing_row_id.replace(id.clone())
                            && old_id != id
                            && let Some(item) = self.content.get_mut(&old_id)
                        {
                            Arc::make_mut(item).remove_editing();
                        }
                        Some(TimelineAction::Run(operation::focus::<()>(EDIT_INPUT_ID)))
                    }
                    TimelineItemAction::CancelEdit => {
                        Arc::make_mut(item).remove_editing();
                        self.editing_row_id = None;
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
                };

                if self
                    .hovered_item
                    .as_ref()
                    .is_some_and(|(hover_id, _)| hover_id == &id)
                    && self.buttons_hovered
                    && let Some(item) = self.content.get_mut(&id)
                {
                    Arc::make_mut(item).set_is_hovered(true);
                }

                res
            }
            TimelineMessage::Loaded {
                timeline,
                initial,
                power_levels,
            } => {
                let length = initial.len();
                tracing::debug!(
                    "ChatTimeline for room {} loaded with {} initial items",
                    self.room_id,
                    length
                );
                self.timeline = Some(timeline);
                self.power_levels = power_levels;
                self.recalculate_with_power_levels();
                // Fresh content means the placeholders are new, so measure them
                // again even if their bounds match the previous chat's.
                self.measure_generation = next_measure_generation();

                self.content = list::Content::with_items((*initial).clone());
                self.refresh_all_previous_linkage();
                self.refresh_all_datedividers();
                self.messages_version += 1;

                self.restored_scroll = true;
                let fetch_replies = self.fetch_missing_replies(initial.values());
                Some(TimelineAction::Run(Task::batch(
                    [Some(self.restore_scroll_task()), fetch_replies]
                        .into_iter()
                        .flatten(),
                )))
            }
            TimelineMessage::Diffs(diffs) => {
                tracing::debug!(
                    "ChatTimeline for room {} applying {} diff(s)",
                    self.room_id,
                    diffs.len(),
                );

                // The list is anchored at the end, so prepending moves the offset
                // and the rows together and the placeholder scrolls off by itself.
                let mut prepended = false;
                let mut appended = false;

                for diff in &diffs {
                    match diff {
                        VectorDiff::PushFront { .. } => prepended = true,
                        VectorDiff::Insert { index, .. } if *index == 0 => prepended = true,
                        VectorDiff::PushBack { .. } | VectorDiff::Append { .. } => appended = true,
                        _ => {}
                    }
                }

                // New messages below the view move the end the offset is
                // measured from, so the view would drift up by their height.
                self.pending_append = if appended && !self.at_bottom {
                    Some(ContentAnchor {
                        translation: self.last_translation,
                        content: self.last_content_height,
                    })
                } else {
                    None
                };

                if prepended || appended {
                    self.pagination_retries = 0;
                }

                let fetch_replies = self.fetch_missing_replies(diffs.iter().flat_map(|diff| {
                    let values: Box<dyn Iterator<Item = &Arc<TimelineItem>>> = match diff {
                        VectorDiff::Append { values } | VectorDiff::Reset { values } => {
                            Box::new(values.iter().map(|(_, v)| v))
                        }
                        VectorDiff::Insert { value: (_, v), .. }
                        | VectorDiff::PushBack { value: (_, v) }
                        | VectorDiff::PushFront { value: (_, v) }
                        | VectorDiff::Set { value: (_, v), .. } => Box::new(std::iter::once(v)),
                        _ => Box::new(std::iter::empty()),
                    };
                    values
                }));

                for diff in diffs {
                    match diff {
                        VectorDiff::Append { values } => {
                            for (key, value) in values {
                                // The diff already hands us the value, so no
                                // search is needed -- it can only affect a
                                // `DateDivider` if it's one itself (needing
                                // its own first scan); it can never reach
                                // back into an earlier divider's range.
                                let is_new_divider = value.is_date_divider();
                                self.content.push(key, value);
                                // Last item only: appending never has
                                // anything after it whose `previous` could
                                // change.
                                self.refresh_previous_linkage(self.content.len() - 1);
                                if is_new_divider {
                                    self.recompute_datedivider(self.content.len() - 1);
                                }
                            }
                        }
                        VectorDiff::Clear => self.content = list::Content::new(),
                        VectorDiff::Insert {
                            index,
                            value: (key, value),
                        } => {
                            self.content.insert(index, key, value);
                            self.refresh_previous_linkage_near(index);
                            self.refresh_datedivider_near(index);
                        }
                        // Removing from the end can't change any remaining
                        // item's `previous` neighbor. The diff doesn't carry
                        // the removed value, though, so unlike `Append` we
                        // can't shortcut straight to "was it a divider" --
                        // do the general search instead.
                        VectorDiff::PopBack => {
                            if !self.content.is_empty() {
                                self.content.remove(self.content.len() - 1);
                                self.refresh_datedivider_near(self.content.len());
                            }
                        }
                        VectorDiff::PopFront => {
                            if !self.content.is_empty() {
                                self.content.remove(0);
                                self.refresh_previous_linkage(0);
                                self.refresh_datedivider_near(0);
                            }
                        }
                        VectorDiff::PushBack {
                            value: (key, value),
                        } => {
                            let is_new_divider = value.is_date_divider();
                            self.content.push(key, value);
                            self.refresh_previous_linkage(self.content.len() - 1);
                            if is_new_divider {
                                self.recompute_datedivider(self.content.len() - 1);
                            }
                        }
                        VectorDiff::PushFront {
                            value: (key, value),
                        } => {
                            self.content.insert(0, key, value);
                            self.refresh_previous_linkage_near(0);
                            self.refresh_datedivider_near(0);
                        }
                        VectorDiff::Remove { index } => {
                            self.content.remove(index);
                            self.refresh_previous_linkage(index);
                            self.refresh_datedivider_near(index);
                        }
                        VectorDiff::Reset { values } => {
                            self.content = list::Content::with_items(values.into_iter().collect());
                            self.refresh_all_previous_linkage();
                            self.refresh_all_datedividers();
                        }
                        // Matrix timeline updates (edits, reactions,
                        // redactions-in-place) never change an item's
                        // sender, timestamp, or whether it's a message at
                        // all -- the only things the linkage depends on --
                        // and don't shift any other item's position either.
                        // But the replacement `value` is freshly converted
                        // and always carries `connects_previous`/
                        // `previous_is_event: false`, so the linkage still
                        // needs recomputing against the unchanged neighbor.
                        VectorDiff::Set {
                            index,
                            value: (_, value),
                        } => {
                            if let Some(slot) = self.content.get_index_mut(index) {
                                *slot = value;
                            }
                            self.refresh_previous_linkage(index);
                        }
                        // Truncating only removes from the end, which can't
                        // change any remaining item's `previous` neighbor or
                        // any `DateDivider`'s dependencies.
                        VectorDiff::Truncate { length } => {
                            while self.content.len() > length {
                                self.content.remove(self.content.len() - 1);
                            }
                        }
                    }
                }

                self.messages_version += 1;

                let restore = if !self.restored_scroll && !self.content.is_empty() {
                    self.restored_scroll = true;
                    Some(self.restore_scroll_task())
                } else {
                    None
                };

                match (restore, fetch_replies) {
                    (None, None) => None,
                    (restore, fetch) => Some(TimelineAction::Run(Task::batch(
                        restore.into_iter().chain(fetch),
                    ))),
                }
            }
            TimelineMessage::Scroll { position } => {
                self.scroll_position = position;
                // Relative offset zero is the bottom of a list anchored there.
                self.at_bottom = !(position.y > 0.001);
                self.pagination_retries = 0;

                None
            }
            TimelineMessage::ScrolledFromTop(metrics) => {
                self.scrolled_from_top = metrics.translation;
                self.last_translation = metrics.translation;
                self.last_content_height = metrics.content;

                // Content landed below the view while it was scrolled up, so put
                // the messages that were on screen back where they were.
                if let Some(anchor) = self.pending_append {
                    if metrics.content - anchor.content > 0.5 {
                        self.pending_append = None;

                        let delta = metrics.translation - anchor.translation;

                        if delta.abs() >= 0.5 {
                            return Some(TimelineAction::Run(operate(scroll_by(
                                SCROLLABLE_ID,
                                AbsoluteOffset { x: 0.0, y: delta },
                                w::operation::Animation::Instant,
                            ))));
                        }
                    } else if (metrics.translation - anchor.translation).abs() >= 0.5 {
                        self.pending_append = None;
                    }
                }

                self.pagination_for_visible_skeleton()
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
                        let timeline_item = self.content.get(self.focused_message_id.as_ref()?)?;
                        let event = timeline_item.message_event()?;
                        let event_id = timeline_item.event_id()?;

                        return Some(TimelineAction::SetIsReplyingTo {
                            message: event,
                            event_id,
                        });
                    }

                    if key == Character("t".into()) {
                        let timeline_item = self.content.get(self.focused_message_id.as_ref()?)?;

                        if let Some(identifier) = timeline_item.identifier() {
                            let event = timeline_item.message_event()?;
                            let event_id = timeline_item.event_id()?;
                            let is_pinned = timeline_item.is_pinned();
                            return Some(TimelineAction::OpenModifyItem(ModifyItem::pin(
                                self.timeline.clone()?,
                                identifier,
                                event_id,
                                event,
                                is_pinned,
                            )));
                        }
                    }

                    if key == Character("d".into()) {
                        let timeline_item = self.content.get(self.focused_message_id.as_ref()?)?;
                        let event = timeline_item.message_event()?;
                        let event_id = timeline_item.event_id()?;
                        return Some(TimelineAction::OpenModifyItem(ModifyItem::delete(
                            self.timeline.clone()?,
                            TimelineEventItemId::EventId(event_id),
                            event,
                        )));
                    }

                    if key == Character("e".into()) {
                        let id = self.focused_message_id.clone()?;
                        let can_edit = self.user_can_send
                            && self.content.get(&id).is_some_and(|item| item.booleans().1);

                        if can_edit {
                            return self.update(TimelineMessage::Item {
                                id,
                                message: TimelineItemMessage::SetIsEditing(true),
                            });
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
                            if item.message_event().is_some() {
                                tracing::debug!("Focusing message on index {new_focus_index}");

                                // Mark the previously and newly focused message to be updated
                                // by calling the get_mut method. The messages will then be
                                // internally marked as updated and be rerendered.
                                if let Some(old_id) = self.focused_message_id.take() {
                                    self.content.get_mut(&old_id);
                                }
                                self.content.get_mut(id);

                                self.focused_message_id = Some(id.clone());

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
                            if item.message_event().is_some() {
                                tracing::debug!("Focusing message on index {new_focus_index}");

                                // Mark the previously and newly focused message to be updated
                                // by calling the get_mut method. The messages will then be
                                // internally marked as updated and be rerendered.
                                if let Some(old_id) = self.focused_message_id.take() {
                                    self.content.get_mut(&old_id);
                                }
                                self.content.get_mut(id);

                                self.focused_message_id = Some(id.clone());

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
                self.rendered_last_message_id = Some(id);
                self.try_mark_remote_message_read()
            }
            TimelineMessage::WindowFocused => self.try_mark_remote_message_read(),
            TimelineMessage::None => None,
        }
    }

    fn view(&self) -> iced::Element<'static, TimelineMessage> {
        let theme = theme();
        let structure = structure();

        let reached_top = self.reached_top;
        let reached_bottom = self.reached_bottom;

        let focused_id = Rc::new(self.focused_message_id.clone());

        // Only the newest message from someone else carries the read
        // indication, so mark its row so it reports being rendered.
        let last_remote_id = Rc::new(self.last_remote_message().map(|(id, _)| id));

        let help_state = help_state();
        let room = self.room.clone();

        let length = self.content.len();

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
                let is_focused = focused_id.as_ref().as_ref().is_some_and(|i| *i == id);
                let room = room.clone();
                let row_id = id.clone();
                let content =
                    lazy_editing((item.clone(), is_focused), move |(item, is_focused)| {
                        let id = id.clone();
                        item.view(theme, structure, *is_focused, help_state, index, &room)
                            .map_el(move |msg| TimelineMessage::Item {
                                id: id.clone(),
                                message: msg,
                            })
                    });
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

                // Only the newest message from someone else reports
                // being rendered; the others report a harmless no-op.
                let message = if last_remote_id.as_ref().as_deref() == Some(row_id.as_str()) {
                    TimelineMessage::LastMessageRendered { id: row_id }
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
                        let position = viewport.relative_offset();

                        TimelineMessage::Scroll { position }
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

        if let Some(timeline) = self.timeline.clone()
            && let Some((hovered_item_id, bounds)) = self.hovered_item.clone()
            && let Some((
                Some(identifier),
                event_id,
                (is_own, is_editable, can_be_replied_to),
                is_pinned,
                Some(message),
                copyable_text,
                source,
            )) = self.content.get(&hovered_item_id).map(|item| {
                (
                    item.identifier(),
                    item.event_id(),
                    item.booleans(),
                    item.is_pinned(),
                    item.message_event(),
                    item.copyable_text(),
                    item.source(),
                )
            })
        {
            let can_edit = if is_editable
                && self.user_can_send
                && let Some(event_id) = event_id.clone()
            {
                Some(event_id)
            } else {
                None
            };
            let can_reply = if can_be_replied_to
                && self.user_can_send
                && let Some(event_id) = event_id.clone()
            {
                Some(event_id)
            } else {
                None
            };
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
            let menu_identifier = identifier.clone();
            let menu_item_id = hovered_item_id.clone();
            let menu_event = message.clone();

            let menu_can_edit = can_edit.clone();
            let menu_can_reply = can_reply.clone();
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
                    kind: ContextMenuKind::message(
                        menu_timeline.clone(),
                        menu_event.clone(),
                        menu_room_id.clone(),
                        menu_identifier.clone(),
                        menu_item_id.clone(),
                        is_pinned,
                        menu_can_edit.clone(),
                        menu_can_reply.clone(),
                        menu_can_pin.clone(),
                        can_redact,
                        menu_copyable_text.clone(),
                        menu_source.clone(),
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
                    context_menu_catcher
                        .map_el(|menu| TimelineMessage::ContextMenu(Box::new(menu))),
                )
                .push_element(
                    w::float(render_timeline_item_buttons(
                        structure,
                        theme,
                        identifier.clone(),
                        hovered_item_id.clone(),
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
                        let target_y = bounds.y - scrolled_from_top - own_bounds.height / 2.0;

                        // Never let the buttons render outside the chat tile --
                        // clamp the target into `tile_bounds` before converting
                        // it into an offset from the float's own position.
                        let min_x = tile_bounds.x;
                        let max_x =
                            (tile_bounds.x + tile_bounds.width - own_bounds.width).max(min_x);
                        let min_y = tile_bounds.y;
                        let max_y =
                            (tile_bounds.y + tile_bounds.height - own_bounds.height).max(min_y);

                        let clamped_x = target_x.clamp(min_x, max_x);
                        let clamped_y = target_y.clamp(min_y, max_y);

                        Vector::new(clamped_x - own_bounds.x, clamped_y - own_bounds.y)
                    }),
                );
        }

        track_bounds(stack, TimelineMessage::ChatAreaBounds).boxed()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_timeline_item_buttons(
    structure: Structure,
    theme: Theme,
    identifier: TimelineEventItemId,
    item_id: String,
    is_pinned: bool,
    can_edit: Option<OwnedEventId>,
    can_reply: Option<OwnedEventId>,
    can_pin: Option<OwnedEventId>,
    can_redact: bool,
    copyable_text: Option<Arc<String>>,
    source: Option<Arc<String>>,
) -> Element<'static, TimelineMessage> {
    let mut buttons = Vec::new();

    let button_size = structure.chat.small_icon_size;
    let convert_message = |message| TimelineMessage::Item {
        id: item_id.clone(),
        message,
    };

    let button = move |icon: &'static str,
                       message: TimelineItemMessage,
                       hover_bg: DePlaceColor,
                       color: DePlaceColor,
                       hover_color: DePlaceColor| {
        animated_button(phosphor_icon(icon, button_size))
            .padding(structure.small_gap / 2.0)
            .on_press(convert_message(message))
            .style(move |hovered| ButtonStyle {
                background: if hovered { Some(hover_bg.into()) } else { None },
                text_color: if hovered { hover_color } else { color }.into(),
                border: border::rounded(structure.semi_large_border_radius()),
                ..Default::default()
            })
    };

    if can_edit.is_some() {
        buttons.push(button(
            EDIT_ICON,
            TimelineItemMessage::SetIsEditing(true),
            theme.solid_hover_bg,
            theme.text.dim,
            theme.text.normal,
        ));
    }

    if let Some(event_id) = can_reply {
        buttons.push(button(
            REPLY_ICON,
            TimelineItemMessage::SetIsReplyingTo(event_id),
            theme.solid_hover_bg,
            theme.text.dim,
            theme.text.normal,
        ));
    }

    if let Some(copyable_text) = copyable_text {
        buttons.push(button(
            COPY_ICON,
            TimelineItemMessage::CopyText((*copyable_text).clone()),
            theme.solid_hover_bg,
            theme.text.dim,
            theme.text.normal,
        ));
    }

    if let Some(source) = source {
        buttons.push(button(
            SOURCE_ICON,
            TimelineItemMessage::CopyText((*source).clone()),
            theme.solid_hover_bg,
            theme.text.dim,
            theme.text.normal,
        ));
    }

    if let Some(event_id) = can_pin {
        buttons.push(button(
            if is_pinned { UNPIN_ICON } else { PIN_ICON },
            TimelineItemMessage::OpenPinMenu {
                event_id,
                is_pinned,
            },
            theme.colors.pins,
            theme.colors.pins,
            theme.solid_bg,
        ));
    }

    if can_redact {
        buttons.push(button(
            REDACT_ICON,
            TimelineItemMessage::OpenDeleteMenu(identifier),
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
            id: item_id.clone(),
            hovered: true,
        })
        .on_exit(TimelineMessage::ButtonsHovered {
            id: item_id,
            hovered: false,
        })
        .boxed()
    } else {
        EMPTY_WIDGET.boxed()
    }
}
