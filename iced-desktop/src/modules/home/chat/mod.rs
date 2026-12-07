use std::collections::BTreeSet;
use std::future;
use std::path::PathBuf;

use call::render_call_members;
use deplace_core::PaginationDirection;
use deplace_core::settings::NameDecoration;
use deplace_core::state::UserDevice;
use header::{Header, HeaderAction, HeaderMessage};
use iced::Length;
use iced::futures::{StreamExt, stream};
use iced::widget::text_editor;
use input::{ChatInput, InputAction, InputMessage};
use invited::render_room_chat_invited;
use macros::iced_cache;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk_ui::Timeline;
use sidebar::{Sidebar, SidebarAction, SidebarMessage};
use timeline::messages::{TimelineItem, ToTimelineItem};
use timeline::{ChatTimeline, TimelineAction};

use crate::common::*;
use crate::components::CopyTextExt;
use crate::components::help_mode::ChatHelpKey;
use crate::components::profile::OpenMediaOverlayExt;
use crate::components::volume_bar::Direction;
mod call;
pub(super) mod empty;
mod header;
mod input;
mod invited;
mod sidebar;
mod timeline;

pub use sidebar::render_member_numbers;
pub use timeline::{
    TimelineMessage,
    messages::{ImageMessage, MessageEvent, TimelineItemMessage, VideoMessage},
};

use super::overlay::{ContextMenu, ModifyItem, OverlayMediaType};

#[derive(Clone)]
pub enum ChatMessage {
    None,
    Header(HeaderMessage),
    Timeline(TimelineMessage),
    Input(InputMessage),
    Sidebar(SidebarMessage),
    ToggleOverview,
    KeyboardEvent(iced::keyboard::Event),
    TimelinesLoaded {
        timeline: Arc<Timeline>,
        pinned_timeline: Arc<Timeline>,
        initial: Arc<IndexMap<String, Arc<TimelineItem>>>,
        pinned_initial: Arc<IndexMap<String, Arc<TimelineItem>>>,
        power_levels: Arc<RoomPowerLevels>,
    },
    /// Open the right-click menu of a call participant.
    ContextMenu(ContextMenu),
    HelpHover(Option<HelpKey>),
    JoinCall,
    LeaveCall,
    OpenMediaOverlay(OverlayMediaType),
    CopyText(String),
    AcceptInvite,
    DeclineInvite,
}

impl std::fmt::Debug for ChatMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChatMessage::CopyText(text) => f.debug_struct("CopyText").field("text", text).finish(),
            ChatMessage::None => f.debug_struct("None").finish(),
            ChatMessage::Header(msg) => f.debug_struct("Header").field("msg", msg).finish(),
            ChatMessage::Timeline(msg) => f.debug_struct("Timeline").field("msg", msg).finish(),
            ChatMessage::Input(msg) => f.debug_struct("Input").field("msg", msg).finish(),
            ChatMessage::Sidebar(msg) => f.debug_struct("Sidebar").field("msg", msg).finish(),
            ChatMessage::ToggleOverview => f.debug_struct("ToggleOverview").finish(),
            ChatMessage::KeyboardEvent(msg) => {
                f.debug_struct("KeyboardEvent").field("msg", msg).finish()
            }
            ChatMessage::TimelinesLoaded { .. } => f.debug_struct("TimelinesLoaded").finish(),
            ChatMessage::ContextMenu(msg) => {
                f.debug_struct("ContextMenu").field("msg", msg).finish()
            }
            ChatMessage::HelpHover(msg) => f.debug_struct("HelpHover").field("msg", msg).finish(),
            ChatMessage::JoinCall => f.debug_struct("JoinCall").finish(),
            ChatMessage::LeaveCall => f.debug_struct("LeaveCall").finish(),
            ChatMessage::OpenMediaOverlay(msg) => f
                .debug_struct("OpenMediaOverlay")
                .field("msg", msg)
                .finish(),
            ChatMessage::AcceptInvite => f.debug_struct("AcceptInvite").finish(),
            ChatMessage::DeclineInvite => f.debug_struct("DeclineInvite").finish(),
        }
    }
}

impl HelpOverMessage for ChatMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        ChatMessage::HelpHover(help)
    }
}

impl OpenMediaOverlayExt for ChatMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        ChatMessage::OpenMediaOverlay(media)
    }
}

impl CopyTextExt for ChatMessage {
    fn copy_text(text: String) -> Self {
        ChatMessage::CopyText(text)
    }
}

pub enum ChatAction {
    Run(Task<()>),
    Perform(Task<ChatMessage>),
    TimelineScroll {
        direction: PaginationDirection,
        task: Task<bool>,
    },
    JoinCall,
    LeaveCall,
    ShowProfile {
        member: Member,
        bounds: Rectangle,
    },
    HelpHover(Option<HelpKey>),
    OpenHelpMenu,
    ContextMenu(Box<ContextMenu>),
    OpenModifyItem(ModifyItem),
    OpenMediaOverlay(OverlayMediaType),
}

#[iced_cache(Clone)]
pub struct Chat {
    pub room: DePlaceRoom,
    state: AppState,
    own_device: Arc<UserDevice>,

    name_decoration: Receiver<NameDecoration>,

    #[hash]
    header: Header,
    #[hash]
    timeline: ChatTimeline,
    #[hash]
    input: ChatInput,
    #[hash]
    sidebar: Sidebar,

    #[hash]
    pub room_id: OwnedRoomId,
}

impl ExtraHash for Chat {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.room.hash_selective(state, true, false, false, true);
        self.name_decoration.borrow().hash(state);
    }
}

impl Chat {
    pub fn new(state: &AppState, room: DePlaceRoom) -> (Self, Task<(OwnedRoomId, ChatMessage)>) {
        let sdk_room = room.room.clone();

        let room_id = room.room_id().to_owned();

        let state_clone = state.clone();

        let initial_pinned_event_ids: BTreeSet<OwnedEventId> = sdk_room
            .pinned_event_ids()
            .unwrap_or_default()
            .into_iter()
            .collect();

        let pinned_ids_clone = initial_pinned_event_ids.clone();

        let room_id_clone = room_id.clone();
        let own_user_id = state.own_id();
        let profile_store = state.profile_store();
        let timelines_room = room.clone();

        let stream = stream::once(async move {
            tracing::debug!("Loading timelines for room {}", room_id_clone);
            let timelines = match timelines_room.timelines().await {
                Ok(t) => t,
                Err(e) => {
                    tracing::error!(
                        "Failed to build timelines for room {}: {:?}",
                        room_id_clone,
                        e
                    );
                    return stream::pending().left_stream(); // never resolves; room stays empty
                }
            };
            let timeline = timelines.live;
            let pinned_timeline = timelines.pinned;

            let (initial, updates) = timeline.subscribe().await;
            for item in &initial {
                spawn_missing_reply_fetch(&timeline, item);
            }
            tracing::debug!(
                "Subscribed to timeline for room {} with {} initial items",
                room_id_clone,
                initial.len()
            );

            let (pinned_initial, pinned_updates) = pinned_timeline.subscribe().await;
            tracing::debug!(
                "Subscribed to pinned timeline for room {} with {} initial items",
                room_id_clone,
                initial.len()
            );

            let power_levels = Arc::new(sdk_room.power_levels_or_default().await);

            let initial = Arc::new(
                initial
                    .into_iter()
                    .map(|m| {
                        (
                            m.unique_id().0.clone(),
                            Arc::new(m.convert(
                                &state_clone,
                                profile_store.clone(),
                                room_id_clone.clone(),
                                &pinned_ids_clone,
                                &own_user_id,
                            )),
                        )
                    })
                    .collect(),
            );

            let pinned_initial = Arc::new(
                pinned_initial
                    .into_iter()
                    .map(|m| {
                        (
                            m.unique_id().0.clone(),
                            Arc::new(m.convert(
                                &state_clone,
                                profile_store.clone(),
                                room_id_clone.clone(),
                                &pinned_ids_clone,
                                &own_user_id,
                            )),
                        )
                    })
                    .collect(),
            );

            let room_id_clone_clone = room_id_clone.clone();
            let state_clone_clone = state_clone.clone();
            let pinned_ids_clone_clone = pinned_ids_clone.clone();
            let pinned_own_user_id = own_user_id.clone();
            let profile_store_clone = profile_store.clone();
            let pinned_profile_store_clone = profile_store.clone();
            let fetch_timeline = timeline.clone();
            stream::once(future::ready(ChatMessage::TimelinesLoaded {
                timeline,
                pinned_timeline,
                initial,
                pinned_initial,
                power_levels,
            }))
            .chain(stream::select(
                updates.map(move |diffs| {
                    let diffs = diffs
                        .into_iter()
                        .map(|diff| {
                            diff.map(|item| {
                                spawn_missing_reply_fetch(&fetch_timeline, &item);
                                (
                                    item.unique_id().0.clone(),
                                    Arc::new(item.convert(
                                        &state_clone,
                                        profile_store_clone.clone(),
                                        room_id_clone.clone(),
                                        &pinned_ids_clone,
                                        &own_user_id,
                                    )),
                                )
                            })
                        })
                        .collect();

                    ChatMessage::Timeline(TimelineMessage::Diffs(diffs))
                }),
                stream::select(
                    pinned_updates.map(move |diffs| {
                        let diffs = diffs
                            .into_iter()
                            .map(|diff| {
                                diff.map(|item| {
                                    (
                                        item.unique_id().0.clone(),
                                        Arc::new(item.convert(
                                            &state_clone_clone,
                                            pinned_profile_store_clone.clone(),
                                            room_id_clone_clone.clone(),
                                            &pinned_ids_clone_clone,
                                            &pinned_own_user_id,
                                        )),
                                    )
                                })
                            })
                            .collect();
                        ChatMessage::Sidebar(SidebarMessage::PinnedDiffs(diffs))
                    }),
                    sdk_room.pinned_event_ids_stream().map(|ids| {
                        ChatMessage::Timeline(TimelineMessage::PinnedEventIds(
                            ids.into_iter().collect(),
                        ))
                    }),
                ),
            ))
            .right_stream()
        })
        .flatten();

        (
            Self {
                header: Header::new(state, &room),
                timeline: ChatTimeline::new(state, &room, initial_pinned_event_ids),
                input: ChatInput::new(state, &room),
                sidebar: Sidebar::new(&room),
                state: state.clone(),
                own_device: state.own_device(),

                name_decoration: state.settings().watch_name_decoration(),

                room_id: room.room_id().to_owned(),
                room: room.clone(),
            },
            Task::stream(stream).map(move |msg| (room_id.clone(), msg)),
        )
    }

    pub fn get_input_pointer(&self) -> *mut text_editor::Content {
        self.input.get_raw_content_pointer()
    }

    /// Marks this chat as the one currently displayed or not and the
    /// timeline uses it to decide whether new messages may be marked read
    /// immediately. All other timelines never immediately mark the latest
    /// message as read. This will be needed for short-circuiting read
    /// notifs in the ui
    pub fn set_active(&mut self, active: bool) {
        self.timeline.set_active(active);
    }

    pub fn focus_input<T>(&self) -> Task<T> {
        self.input.focus()
    }

    pub fn set_timeline_scroll_finished(&mut self, direction: PaginationDirection, finished: bool) {
        self.timeline.set_scroll_finished(direction, finished);
    }

    pub fn touch_all(&mut self) {
        self.timeline.touch_all();
    }

    pub fn clear_hover(&mut self) {
        self.timeline.clear_hover();
    }

    pub fn add_hovered_file(&mut self, path: PathBuf) {
        self.input.add_hovered_file(path);
    }

    pub fn clear_hovered_files(&mut self) {
        self.input.clear_hovered_files();
    }

    pub fn commit_hovered_file(&mut self, path: PathBuf) -> Task<ChatMessage> {
        self.input.commit_hovered_file(path).map(ChatMessage::Input)
    }

    fn handle_timeline_message(&mut self, message: TimelineMessage) -> Option<ChatAction> {
        match self.timeline.update(message)? {
            TimelineAction::JoinCall => Some(ChatAction::JoinCall),
            TimelineAction::OpenMediaOverlay(params) => Some(ChatAction::OpenMediaOverlay(params)),
            TimelineAction::SetIsReplyingTo { event_id, message } => {
                self.input.set_replies_to(message, event_id);
                Some(ChatAction::Run(self.focus_input()))
            }
            TimelineAction::Run(task) => Some(ChatAction::Run(task)),
            TimelineAction::Perform(task) => {
                Some(ChatAction::Perform(task.map(ChatMessage::Timeline)))
            }
            TimelineAction::Scroll { direction, task } => {
                Some(ChatAction::TimelineScroll { direction, task })
            }
            TimelineAction::OpenProfileOverlay { member, bounds } => {
                Some(ChatAction::ShowProfile { member, bounds })
            }
            TimelineAction::HelpHover(help_key) => Some(ChatAction::HelpHover(help_key)),
            TimelineAction::ContextMenu(menu) => Some(ChatAction::ContextMenu(menu)),
            TimelineAction::OpenModifyItem(modify) => Some(ChatAction::OpenModifyItem(modify)),
            TimelineAction::FocusInput => Some(ChatAction::Run(self.focus_input())),
            TimelineAction::InputAction(typing) => self.handle_input_action(typing),
        }
    }

    fn handle_input_action(&mut self, typing: bool) -> Option<ChatAction> {
        if self.state.settings().send_typing_indicators.value() {
            let room = self.room.room.clone();
            Some(ChatAction::Run(Task::future(async move {
                if let Err(e) = room.typing_notice(typing).await {
                    tracing::error!("Failed to send typing notice: {e}");
                }
            })))
        } else {
            None
        }
    }
}

impl IcedWidget<ChatMessage, ChatAction> for Chat {
    fn update(&mut self, msg: ChatMessage) -> Option<ChatAction> {
        match msg {
            ChatMessage::JoinCall => Some(ChatAction::JoinCall),
            ChatMessage::CopyText(text) => Some(ChatAction::Run(
                iced::clipboard::write(text)
                    .map_err(|e| tracing::error!("Failed to copy to clipboard: {e:?}"))
                    .discard(),
            )),
            ChatMessage::LeaveCall => Some(ChatAction::LeaveCall),
            ChatMessage::None => None,
            ChatMessage::HelpHover(help) => Some(ChatAction::HelpHover(help)),
            ChatMessage::ToggleOverview => {
                self.sidebar.toggle_member_list();
                None
            }
            ChatMessage::OpenMediaOverlay(media) => Some(ChatAction::OpenMediaOverlay(media)),
            ChatMessage::TimelinesLoaded {
                timeline,
                pinned_timeline,
                initial,
                pinned_initial,
                power_levels,
            } => {
                self.input.timeline = Some(timeline.clone());
                self.sidebar.load_timeline(pinned_timeline, pinned_initial);
                match self.timeline.load_timeline(timeline, initial, power_levels) {
                    Some(TimelineAction::Run(task)) => Some(ChatAction::Run(task)),
                    Some(TimelineAction::Scroll { direction, task }) => {
                        Some(ChatAction::TimelineScroll { direction, task })
                    }
                    _ => None,
                }
            }
            ChatMessage::ContextMenu(menu) => Some(ChatAction::ContextMenu(Box::new(menu))),
            ChatMessage::Header(msg) => match self.header.update(msg)? {
                HeaderAction::OpenHelpMenu => Some(ChatAction::OpenHelpMenu),
                HeaderAction::TogglePins => {
                    self.sidebar.toggle_pins();
                    None
                }
                HeaderAction::ToggleSearch => {
                    self.sidebar.toggle_search();
                    None
                }
                HeaderAction::ToggleList => {
                    self.sidebar.toggle_member_list();
                    None
                }
                HeaderAction::JoinCall => Some(ChatAction::JoinCall),
                HeaderAction::LeaveCall => Some(ChatAction::LeaveCall),
                HeaderAction::HelpHover(help) => Some(ChatAction::HelpHover(help)),
                HeaderAction::OpenMediaOverlay(media) => Some(ChatAction::OpenMediaOverlay(media)),
            },
            ChatMessage::Sidebar(msg) => match self.sidebar.update(msg)? {
                SidebarAction::Run(task) => Some(ChatAction::Run(task)),
                SidebarAction::OpenMediaOverlay(media) => Some(ChatAction::OpenMediaOverlay(media)),
                SidebarAction::ShowProfile { member, bounds } => {
                    Some(ChatAction::ShowProfile { member, bounds })
                }
                SidebarAction::HelpHover(key) => Some(ChatAction::HelpHover(key)),
            },
            ChatMessage::Timeline(msg) => self.handle_timeline_message(msg),
            ChatMessage::Input(msg) => match self.input.update(msg)? {
                InputAction::SendMessage(task) => {
                    self.timeline.remove_replying();
                    Some(ChatAction::Perform(task))
                }
                InputAction::RemoveReplying => {
                    self.timeline.remove_replying();
                    Some(ChatAction::Perform(self.focus_input()))
                }
                InputAction::HelpOver(help) => Some(ChatAction::HelpHover(help)),
                InputAction::Perform(task) => {
                    Some(ChatAction::Perform(task.map(ChatMessage::Input)))
                }
                InputAction::TextThing(typing) => self.handle_input_action(typing),
            },
            ChatMessage::KeyboardEvent(event) => {
                self.handle_timeline_message(TimelineMessage::KeyboardEvent(event))
            }
            ChatMessage::AcceptInvite => {
                let room = self.room.room.clone();
                tracing::trace!("Accepting invite for room: {}", room.room_id());

                Some(ChatAction::Run(Task::future(async move {
                    if let Err(e) = room.join().await {
                        tracing::error!("Failed to accept invite: {:?}", e);
                    }
                })))
            }
            ChatMessage::DeclineInvite => {
                let state = self.state.clone();
                let room_id = self.room.room_id().to_owned();
                let sdk_room = self.room.room.clone();
                tracing::trace!("Declining invite for room: {}", room_id);

                Some(ChatAction::Run(Task::future(async move {
                    if let Err(e) = sdk_room.leave().await {
                        tracing::error!("Failed to decline invite: {:?}", e);
                        return;
                    }

                    let previous_room = state
                        .breadcrumbs()
                        .recent_rooms()
                        .iter()
                        .skip_while(|id| *id != &room_id)
                        .nth(1)
                        .and_then(|id| state.room_store().get_room_by_id(id));

                    state
                        .set_active_server(state.set_active_room(previous_room).await, false)
                        .await;
                })))
            }
        }
    }

    fn view(&self) -> Element<'static, ChatMessage> {
        let theme = theme();
        let structure = structure();

        let help_view = HelpView::new(theme);

        let timeline_with_input = if let Some(member) = self.room.is_invited_by() {
            render_room_chat_invited(self.room.clone(), member, theme, structure)
        } else {
            w::column![
                lazy_view(self.timeline.clone(), ChatMessage::Timeline),
                lazy_view(self.input.clone(), ChatMessage::Input)
            ]
            .padding(Padding {
                top: structure.border_thickness,
                left: structure.small_gap,
                right: structure.small_gap,
                bottom: structure.small_gap + structure.border_thickness,
            })
            .height(Fill)
            .width(Fill)
            .boxed()
        };

        let show_call = self.room.has_call()
            || self.room.call().join_progress().is_some()
            || self.room.call_started_at().is_some();

        // The call area keeps its slot in the layout whether it is shown or not
        let call_panel: Element<'static, ChatMessage> =
            if show_call || self.room.room_type().is_call() {
                render_call_members(
                    self.room.clone(),
                    self.room.call().call_participants(),
                    &self.own_device,
                    theme,
                    structure,
                    if self.room.room_type().is_call() {
                        Direction::Right
                    } else {
                        Direction::Bottom
                    },
                    *self.name_decoration.borrow(),
                )
            } else {
                w::container(w::Space::new()).width(0).height(0).boxed()
            };

        let main_content = floating_tile(
            theme,
            structure,
            if self.room.room_type().is_call() {
                w::row![
                    w::container(call_panel)
                        .width(Length::FillPortion(3))
                        .height(Fill),
                    w::container(timeline_with_input)
                        .width(Length::FillPortion(1))
                        .height(Fill)
                ]
                .height(Fill)
                .width(Fill)
                .boxed()
            } else {
                w::column![
                    w::container(call_panel).width(Fill).height(if show_call {
                        Length::FillPortion(1)
                    } else {
                        Length::Fixed(0.0)
                    }),
                    w::container(timeline_with_input)
                        .height(Length::FillPortion(3))
                        .width(Fill)
                ]
                .height(Fill)
                .width(Fill)
                .boxed()
            },
        )
        .height(Fill)
        .width(Fill);

        let main_content = help_view
            .call(
                HelpKey::Chat(ChatHelpKey::MainPanel),
                "The main chat panel",
                main_content,
            )
            .radius(structure.outer_border_radius);

        let sidebar = self
            .sidebar
            .is_visible()
            .then(|| lazy_view(self.sidebar.clone(), ChatMessage::Sidebar));

        let mut main_row = w::row![main_content]
            .height(Fill)
            .spacing(structure.small_gap);

        if let Some(sidebar) = sidebar {
            main_row = main_row.push(sidebar);
        }

        help_view
            .call(
                HelpKey::Chat(ChatHelpKey::Chat),
                "The chat in the active room",
                w::column![
                    lazy_view(self.header.clone(), ChatMessage::Header),
                    main_row
                ]
                .height(Fill)
                .spacing(structure.small_gap),
            )
            .radius(structure.outer_border_radius)
            .boxed()
    }
}

/// The SDK only looks for a replied-to event among the items loaded when the
/// reply arrives, and never revisits it once the original shows up later.
/// Replies processed before their target (e.g. during back-pagination) thus
/// stay `Unavailable` until explicitly fetched. The SDK marks the item
/// `Pending` and emits a `Set` diff with the result, so a reply in flight or
/// already resolved is never fetched twice.
fn spawn_missing_reply_fetch(
    timeline: &Arc<Timeline>,
    item: &matrix_sdk_ui::timeline::TimelineItem,
) {
    let Some(event) = item.as_event() else {
        return;
    };
    let Some(reply) = event
        .content()
        .as_msglike()
        .and_then(|m| m.in_reply_to.as_ref())
    else {
        return;
    };
    if !reply.event.is_unavailable() {
        return;
    }
    let Some(event_id) = event.event_id().map(ToOwned::to_owned) else {
        return;
    };

    let timeline = timeline.clone();
    tokio::spawn(async move {
        if let Err(e) = timeline.fetch_details_for_event(&event_id).await {
            tracing::warn!("Failed to fetch reply details for {event_id}: {e}");
        }
    });
}
