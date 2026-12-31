use std::{path::PathBuf, process::exit};

use crate::common::*;
use chat::{
    Chat, ChatAction, ChatMessage,
    empty::{EmptyChat, EmptyChatMessage},
    timeline::TimelineMessage,
};
use deplace_core::{
    PaginationDirection,
    keybinds::{KeybindAction, Keybinds},
    settings::SettingsSection,
    state::ActiveServer,
};
use iced::{
    advanced::widget::{operate, operation::focusable::unfocus},
    widget::stack,
};
use lru::LruCache;
use macros::{iced_cache, nonzero_usize};
use sidebar::{Sidebar, SidebarAction, SidebarMessage};

pub mod overlay;

use overlay::{Overlay, OverlayAction, OverlayMessage};
use phosphor_svgs::icon as icons;

mod chat;
mod sidebar;

pub const COPY_ICON: &str = icons::copy::BOLD;
pub const EDIT_ICON: &str = icons::pencil_simple::BOLD;
pub const REPLY_ICON: &str = icons::arrow_bend_up_left::BOLD;
pub const PIN_ICON: &str = icons::push_pin::BOLD;
pub const UNPIN_ICON: &str = icons::push_pin_slash::BOLD;
pub const REDACT_ICON: &str = icons::trash::BOLD;
pub const DISCONNECT: &str = phosphor_svgs::icon::phone_disconnect::REGULAR;
pub const CONNECT: &str = phosphor_svgs::icon::phone::REGULAR;

pub const HELP_ICON: &str = icons::question::REGULAR;

pub const SPEAKER_ICON: &str = icons::speaker_high::FILL;
pub const SPACE_ICON: &str = icons::house_simple::BOLD;
pub const DEFAULT_ROOM_ICON: &str = icons::hash::BOLD;
pub const MIC_ICON: &str = icons::microphone::FILL;
pub const MUTE_ICON: &str = icons::microphone_slash::FILL;
pub const KEY_ICON: &str = icons::key::FILL;

pub const HEADPHONES_ICON: &str = icons::headphones::FILL;

pub const SCREENSHARING_ICON: &str = icons::monitor::BOLD;

pub const CHECKMARK_ICON: &str = icons::check::BOLD;

pub const SOURCE_ICON: &str = icons::code::BOLD;
pub const DOWNLOAD_ICON: &str = icons::download_simple::BOLD;

pub const FULLSCREEN_ICON: &str = icons::corners_out::BOLD;
pub const EXIT_FULLSCREEN_ICON: &str = icons::corners_in::BOLD;

pub const INVITE_ICON: &str = icons::envelope::FILL;
pub const EMOJI_ICON: &str = icons::smiley::FILL;

#[derive(Clone, Debug)]
pub enum HomeMessage {
    Chat {
        room_id: Arc<OwnedRoomId>,
        message: ChatMessage,
    },
    EmptyChat(EmptyChatMessage),
    Sidebar(SidebarMessage),
    ActiveRoomChanged(Option<DePlaceRoom>),
    KeyboardEvent(iced::keyboard::Event),
    Overlay(OverlayMessage),
    TimelineScrollFinished {
        room_id: Arc<OwnedRoomId>,
        direction: PaginationDirection,
        finished: bool,
    },
    SettingsChanged,
    FocusInput,

    FileHovered(PathBuf),
    FileDropped(PathBuf),
    FileHoverLeft,

    WindowFocused,
    /// Notify of updated call state
    CallTick,
    SyncTick,
    /// A room member's profile (display name, avatar, ...) changed somewhere.
    /// No payload: this only exists to wake `view()` back up so that
    /// `lazy_view`-gated widgets (e.g. the sidebar) get a chance to re-hash
    /// and notice the live member data they read has changed. The timeline
    /// itself updates through its own diff stream instead, see
    /// `TimelineState::update_member`.
    MemberUpdated,
    MediaProgressTick,
    HelpToggle,
    HelpHover(Option<HelpKey>),
    HelpExit,
}

pub enum HomeAction {
    /// A Task that doesn't produce an output
    ///
    /// This is mostly used to run matrix sdk async functions,
    /// which don't produce an output but alter the client and
    /// it's internal state directly.
    Run(Task<()>),
    /// A Task that produces an output
    ///
    /// The ouput will be fed into the app as a message after
    /// completion.
    Perform(Task<HomeMessage>),
    LoadTimeline(Task<(Arc<OwnedRoomId>, ChatMessage)>),
    TimelineScroll {
        room_id: Arc<OwnedRoomId>,
        direction: PaginationDirection,
        task: Task<bool>,
    },
    /// Requests that the OS window enter or exit fullscreen, driven by a
    /// video media overlay opening or closing.
    SetFullscreen(bool),
}

#[iced_cache(Clone)]
pub struct Home {
    state: AppState,
    keybinds: Receiver<Keybinds>,

    #[hash]
    sidebar: Sidebar,

    active_room_id: Option<Arc<OwnedRoomId>>,

    chats: LruCache<Arc<OwnedRoomId>, Chat>,
    /// Used when active Room is None
    #[hash]
    empty_chat: EmptyChat,

    window_title: Receiver<String>,

    #[hash]
    overlay: Overlay,

    #[hash]
    help: HelpState<HelpKey>,
}

impl ExtraHash for Home {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        if let Some(chat) = self
            .active_room_id
            .as_ref()
            .and_then(move |id| self.chats.peek(id))
        {
            chat.hash(state);
        } else {
            self.empty_chat.hash(state);
        }
    }
}

impl Home {
    pub fn state(&self) -> &AppState {
        &self.state
    }
    pub fn new(state: AppState) -> (Self, Task<HomeMessage>) {
        let active_room = state.active_room();
        let initial_room = active_room.borrow().clone();
        let (overlay, overlay_task) = Overlay::new(&state);

        let home = Self {
            sidebar: Sidebar::new(&state),
            overlay,
            keybinds: state.keybinds(),

            window_title: state.window_title(),

            active_room_id: initial_room.as_ref().map(|r| r.room_id().to_owned()),
            chats: LruCache::new(nonzero_usize!(100)),

            empty_chat: EmptyChat::new(),

            help: HelpState::default(),

            state: state.clone(),
        };

        let initial_load = Task::done(HomeMessage::ActiveRoomChanged(initial_room));

        let watch_task = Task::stream(iced::futures::stream::unfold(
            active_room,
            |mut rx| async move {
                rx.changed().await.ok()?;
                let room = rx.borrow().clone();
                Some((HomeMessage::ActiveRoomChanged(room), rx))
            },
        ));

        let settings_watch_task = Task::stream(iced::futures::stream::unfold(
            state.settings().watch_any_change(),
            |mut rx| async move {
                rx.changed().await.ok()?;
                Some((HomeMessage::SettingsChanged, rx))
            },
        ));

        let sync_tick_task = Task::stream(iced::futures::stream::unfold(
            state.sync_tick(),
            |mut rx| async move {
                rx.changed().await.ok()?;
                Some((HomeMessage::SyncTick, rx))
            },
        ));

        // The processor bumps the tick after every downloaded chunk, which can be
        // thousands of times per second. Coalesce them so that poking the
        // timeline rows on every tick stays cheap.
        const MEDIA_PROGRESS_TICK_INTERVAL: std::time::Duration =
            std::time::Duration::from_millis(100);

        let media_progress_tick_task = Task::stream(iced::futures::stream::unfold(
            (
                state.media_processor().progress_tick(),
                std::time::Instant::now(),
            ),
            |(mut rx, last_emit)| async move {
                rx.changed().await.ok()?;

                let now = std::time::Instant::now();
                let earliest = last_emit + MEDIA_PROGRESS_TICK_INTERVAL;
                if now < earliest {
                    tokio::time::sleep_until(earliest.into()).await;
                }

                Some((
                    HomeMessage::MediaProgressTick,
                    (rx, std::time::Instant::now()),
                ))
            },
        ));

        let member_update_task = Task::stream(iced::futures::stream::unfold(
            state.member_update_receiver(),
            |mut rx| async move {
                rx.changed().await.ok()?;
                Some((HomeMessage::MemberUpdated, rx))
            },
        ));

        let room_update_task = Task::stream(iced::futures::stream::unfold(
            state.room_update_receiver(),
            |mut rx| async move {
                rx.changed().await.ok()?;
                Some((HomeMessage::SyncTick, rx))
            },
        ));

        let calls_tick_task = Task::stream(iced::futures::stream::unfold(
            state.calls_tick_receiver(),
            |mut rx| async move {
                rx.changed().await.ok()?;
                Some((HomeMessage::CallTick, rx))
            },
        ));

        // Pings when the sound device lists change; nothing reads the
        // payload, widgets just re-read `AudioThread::output_devices`/
        // `input_devices` on the next view() this causes.
        let device_tick_task = match state.audio() {
            Some(audio) => Task::stream(iced::futures::stream::unfold(
                audio.devices_changed(),
                |mut rx| async move {
                    rx.changed().await.ok()?;
                    Some((HomeMessage::SyncTick, rx))
                },
            )),
            None => Task::none(),
        };

        // Fires when a call is joined or left (per-call changes arrive
        // through each call's own state channel on top of this)
        let call_registry = state.call_registry();
        let call_watch_task = Task::stream(iced::futures::stream::unfold(
            call_registry.watch(),
            |mut rx| async move {
                rx.changed().await.ok()?;
                Some((HomeMessage::CallTick, rx))
            },
        ));

        (
            home,
            Task::batch([
                overlay_task.map(HomeMessage::Overlay),
                initial_load,
                watch_task,
                settings_watch_task,
                sync_tick_task,
                media_progress_tick_task,
                member_update_task,
                room_update_task,
                call_watch_task,
                calls_tick_task,
                device_tick_task,
            ]),
        )
    }

    pub fn set_frontend_focused(&mut self, focused: bool) {
        self.state.set_window_focused(focused);
    }

    pub fn title(&self) -> String {
        self.window_title.borrow().clone()
    }

    fn load_room(&mut self, room: DePlaceRoom) -> Option<HomeAction> {
        let id = room.room_id();
        let previous = self.active_room_id.replace(id.clone());

        // Keep chats aware of which one is displayed, so only that one
        // short-circuits read marking when new messages arrive.
        if previous != Some(id.clone())
            && let Some(previous) = &previous
            && let Some(chat) = self.chats.peek_mut(previous)
        {
            chat.set_active(false);
        }
        if let Some(chat) = self.chats.peek_mut(&id) {
            chat.set_active(true);
        }

        let restore_scroll = Task::done((
            id.clone(),
            ChatMessage::Timeline(TimelineMessage::RestoreScrollPosition),
        ));

        if self.chats.promote(&id) {
            return Some(HomeAction::LoadTimeline(Task::batch([
                restore_scroll,
                self.focus_input_task(id.clone()),
            ])));
        }

        let (chat, task) = Chat::new(&self.state, room);

        // Use `push` instead of `put` in order to receive the old chat entry
        // and manually drop the `text_input::Content` behind the raw pointer
        // to avoid memory leaks
        // TODO: Also implement this for the whole chat
        if let Some((old_room_id, chat)) = self.chats.push(id.clone(), chat) {
            unsafe { std::mem::drop(Box::from_raw(chat.get_input_pointer())) };
            remove_editing_content(&old_room_id);
        };
        self.chats.promote(&id);
        if let Some(chat) = self.chats.peek_mut(&id) {
            chat.set_active(true);
        }

        Some(HomeAction::LoadTimeline(Task::batch([
            task,
            restore_scroll,
            self.focus_input_task(id),
        ])))
    }

    fn focus_input_task(&self, id: Arc<OwnedRoomId>) -> Task<(Arc<OwnedRoomId>, ChatMessage)> {
        let Some(chat) = self.chats.peek(&id) else {
            return Task::none();
        };

        // If this room has a message mid-edit, `RestoreScrollPosition`'s handler
        // focuses that edit box instead, once the scroll position (and thus the
        // edit box's row existing in the virtualized list at all) is restored --
        // which happens strictly after this, overriding the focus set here.
        chat.focus_input::<()>()
            .map(move |_| (id.clone(), ChatMessage::None))
    }

    fn set_help_hovered(&mut self, key: Option<HelpKey>) -> Option<HomeAction> {
        self.help.hovered = key;
        None
    }

    fn set_active_server(&mut self, server: ActiveServer) -> Option<HomeAction> {
        let state = self.state.clone();
        state.set_active_server(server, true);
        None
    }

    fn set_active_room_and_server(&mut self, server: DePlaceRoom) -> Option<HomeAction> {
        let state = self.state.clone();
        state.set_active_server(ActiveServer::Server(Box::new(server.clone())), false);
        state.set_active_room(Some(server));
        None
    }

    fn set_active_room(&mut self, room: Option<DePlaceRoom>) -> Option<HomeAction> {
        let state = self.state.clone();
        state.set_active_room(room);
        None
    }

    fn clear_active_chat_hover(&mut self) {
        if let Some(room_id) = &self.active_room_id
            && let Some(chat) = self.chats.peek_mut(room_id)
        {
            chat.clear_hover();
        }
    }

    fn active_chat(&mut self) -> Option<&mut Chat> {
        self.active_room_id
            .as_ref()
            .and_then(|id| self.chats.get_mut(id))
    }

    fn dispatch_to_chat(
        &mut self,
        room_id: Arc<OwnedRoomId>,
        msg: ChatMessage,
    ) -> Option<HomeAction> {
        let Some(chat) = self.chats.get_mut(&room_id) else {
            tracing::warn!(
                "Dropping message for room {}: no chat cached for it",
                room_id
            );
            return None;
        };

        if let Some(action) = chat.update(msg) {
            match action {
                ChatAction::ContextMenu(menu) => {
                    // The hover stays, so a right click can open another menu
                    // while this one is displayed.
                    self.overlay.open_context_menu(*menu);
                    None
                }
                ChatAction::OpenHelpMenu => {
                    self.help.active = true;
                    None
                }
                ChatAction::HelpHover(help) => {
                    self.set_help_hovered(help);
                    None
                }
                ChatAction::Run(task) => Some(HomeAction::Run(task)),
                ChatAction::TimelineScroll { direction, task } => {
                    Some(HomeAction::TimelineScroll {
                        room_id: chat.room_id.clone(),
                        direction,
                        task,
                    })
                }
                ChatAction::Perform(task) => Some(HomeAction::Perform(task.map(move |message| {
                    HomeMessage::Chat {
                        room_id: room_id.clone(),
                        message,
                    }
                }))),
                ChatAction::JoinCall => {
                    self.state.spawn_call_join(chat.room.clone());
                    None
                }
                ChatAction::LeaveCall => {
                    self.state.spawn_call_leave(&chat.room);
                    None
                }
                ChatAction::ShowProfile { member, bounds } => {
                    chat.clear_hover();
                    self.overlay.open_profile(member, bounds);
                    None
                }
                ChatAction::OpenModifyItem(modify) => {
                    chat.clear_hover();
                    self.overlay.open_modify_item(modify);
                    Some(HomeAction::Run(operate(unfocus())))
                }
                ChatAction::OpenMediaOverlay(media) => {
                    chat.clear_hover();
                    let wants_fullscreen = media.wants_fullscreen();
                    self.overlay.open_media_overlay(media);
                    wants_fullscreen.then_some(HomeAction::SetFullscreen(true))
                }
            }
        } else {
            None
        }
    }

    fn handle_overlay_message(&mut self, message: OverlayMessage) -> Option<HomeAction> {
        match self.overlay.update(message)? {
            OverlayAction::HomeMessage(message) => self.update(*message),
            OverlayAction::HelpHover(help_key) => {
                self.set_help_hovered(help_key);
                None
            }
            OverlayAction::OpenMediaOverlay(media) => {
                self.overlay.open_media_overlay(media);
                None
            }
            OverlayAction::Perform(task) => {
                Some(HomeAction::Perform(task.map(HomeMessage::Overlay)))
            }
            OverlayAction::Run(task) => Some(HomeAction::Run(task)),
            OverlayAction::ExitFullscreen => Some(HomeAction::SetFullscreen(false)),
            OverlayAction::ChangeRoom(room) => self.set_active_room(room),
            OverlayAction::SetIsReplyingTo { item_id, room_id } => self.dispatch_to_chat(
                room_id,
                ChatMessage::Timeline(TimelineMessage::SetIsReplyingTo { id: item_id }),
            ),
            OverlayAction::SetIsEditing { item_id, room_id } => self.dispatch_to_chat(
                room_id,
                ChatMessage::Timeline(TimelineMessage::SetIsEditing { id: item_id }),
            ),
        }
    }
}

impl IcedWidget<HomeMessage, HomeAction> for Home {
    fn update(&mut self, message: HomeMessage) -> Option<HomeAction> {
        match message {
            HomeMessage::FileHovered(path) => {
                tracing::debug!("FileHovered: {:?}", path);
                if let Some(chat) = self.active_chat() {
                    chat.add_hovered_file(path);
                }
                None
            }
            HomeMessage::FileDropped(path) => {
                tracing::debug!("FileDropped: {:?}", path);
                self.active_chat().map(|chat| {
                    let room_id = chat.room_id.clone();
                    let task = chat.commit_hovered_file(path);
                    HomeAction::Perform(task.map(move |message| HomeMessage::Chat {
                        room_id: room_id.clone(),
                        message,
                    }))
                })
            }
            HomeMessage::FileHoverLeft => {
                tracing::debug!("FileHoverLeft");
                if let Some(chat) = self.active_chat() {
                    chat.clear_hovered_files();
                }
                None
            }
            HomeMessage::Sidebar(msg) => match self.sidebar.update(msg)? {
                SidebarAction::JoinCall(room) => {
                    self.state.spawn_call_join(room);
                    None
                }
                SidebarAction::ParticipantMenu(menu) => {
                    self.overlay.open_context_menu(menu);
                    None
                }
                SidebarAction::OpenMediaOverlay(media) => {
                    self.overlay.open_media_overlay(media);
                    None
                }
                SidebarAction::ChangeRoom(room) => self.set_active_room(room),
                SidebarAction::ChangeServer(server) => self.set_active_server(server),
                SidebarAction::HelpHover(key) => self.set_help_hovered(key),
                SidebarAction::OpenSettings(section) => {
                    self.overlay.toggle_settings(section);
                    if self.overlay.is_open() {
                        self.clear_active_chat_hover();
                    }
                    None
                }
                SidebarAction::OpenQuickselect => {
                    self.overlay.toggle_quick_select();
                    if self.overlay.is_open() {
                        self.clear_active_chat_hover();
                    }
                    None
                }
                SidebarAction::OpenRoomSearch(params) => {
                    Some(HomeAction::Run(self.overlay.open_room_search(Some(params))))
                }
                SidebarAction::ShowProfile { member, bounds } => {
                    self.overlay.open_profile(member, bounds);
                    None
                }
                SidebarAction::SetActiveRoomAndServer(room_id) => {
                    self.set_active_room_and_server(room_id)
                }
            },
            HomeMessage::ActiveRoomChanged(Some(room)) => self.load_room(room),
            HomeMessage::ActiveRoomChanged(None) => {
                // Nothing is displayed anymore, so no chat may short-circuit
                // read marking until a room is opened again.
                if let Some(room_id) = &self.active_room_id
                    && let Some(chat) = self.chats.peek_mut(room_id)
                {
                    chat.set_active(false);
                }
                None
            }
            HomeMessage::Chat { room_id, message } => self.dispatch_to_chat(room_id, message),
            // TODO: Implement empty chat
            HomeMessage::EmptyChat(_) => {
                tracing::warn!("Empty chat not yet implemented");
                None
            }
            HomeMessage::KeyboardEvent(event) => {
                let keybinds = self.keybinds.borrow();

                if let Some(action) = keybinds.action_for_event(&event) {
                    drop(keybinds);
                    match action {
                        KeybindAction::ToggleQuickselect => {
                            let task = self.overlay.toggle_quick_select();
                            if self.overlay.is_open() {
                                self.clear_active_chat_hover();
                            }
                            return task.map(HomeAction::Run);
                        }
                        KeybindAction::ToggleSettings => {
                            let task = self.overlay.toggle_settings(SettingsSection::General);
                            if self.overlay.is_open() {
                                self.clear_active_chat_hover();
                            }
                            return task.map(HomeAction::Run);
                        }
                        KeybindAction::ToggleOverview => {
                            if let Some(room_id) = &self.active_room_id {
                                return self.dispatch_to_chat(
                                    room_id.clone(),
                                    ChatMessage::ToggleOverview,
                                );
                            }
                        }
                        KeybindAction::ToggleHelp => {
                            self.help.active = !self.help.active;
                            return None;
                        }
                        KeybindAction::CloseApp => {
                            exit(1);
                            // iced::exit() doesn't close the window
                            // return Some(HomeAction::Run(iced::exit()));
                        }
                    };
                } else {
                    drop(keybinds);
                }

                if self.overlay.is_open() {
                    return self.handle_overlay_message(OverlayMessage::KeyboardEvent(event));
                }

                let id = self.active_room_id.clone()?;
                self.dispatch_to_chat(id, ChatMessage::KeyboardEvent(event))
            }
            HomeMessage::Overlay(message) => self.handle_overlay_message(message),
            HomeMessage::TimelineScrollFinished {
                room_id,
                direction,
                finished,
            } => {
                self.chats
                    .peek_mut(&room_id)?
                    .set_timeline_scroll_finished(direction, finished);

                // Not the end of the timeline so the pagination may have only
                // adjusted how much is loaded lazily, so ask again while the
                // placeholder is still on screen.
                if finished {
                    None
                } else {
                    self.dispatch_to_chat(
                        room_id,
                        ChatMessage::Timeline(TimelineMessage::PaginationRetry),
                    )
                }
            }
            HomeMessage::SettingsChanged => {
                let chat = self
                    .active_room_id
                    .as_ref()
                    .and_then(|id| self.chats.peek_mut(id))?;

                chat.touch_all();
                None
            }
            HomeMessage::FocusInput => {
                let chat = self.chats.peek(self.active_room_id.as_ref()?)?;
                Some(HomeAction::Run(chat.focus_input()))
            }
            HomeMessage::WindowFocused => {
                let room_id = self.active_room_id.clone()?;
                self.dispatch_to_chat(
                    room_id,
                    ChatMessage::Timeline(TimelineMessage::WindowFocused),
                )
            }
            HomeMessage::SyncTick => None,
            HomeMessage::MemberUpdated => None,
            HomeMessage::CallTick => None,
            HomeMessage::MediaProgressTick => {
                // The virtualized list only re-examines a row's (lazy) hash when
                // poked, and video message hashes embed the download progress,
                // so poke the rows to refresh the progress display while media
                // is downloading.
                if let Some(room_id) = &self.active_room_id
                    && let Some(chat) = self.chats.peek_mut(room_id)
                {
                    chat.touch_all();
                }
                None
            }
            HomeMessage::HelpToggle => {
                self.help.active = true;
                None
            }
            HomeMessage::HelpHover(key) => self.set_help_hovered(key),
            HomeMessage::HelpExit => {
                self.help.active = false;
                self.help.hovered = None;
                None
            }
        }
    }

    fn view(&self) -> Element<'static, HomeMessage> {
        set_help_state(self.help);

        let sidebar = lazy_view(self.sidebar.clone(), HomeMessage::Sidebar);

        let structure = structure();

        let chat = match self
            .active_room_id
            .as_ref()
            .and_then(|id| self.chats.peek(id))
        {
            Some(chat) => {
                let room_id = chat.room_id.clone();
                w::container(lazy_view(chat.clone(), move |msg| HomeMessage::Chat {
                    room_id: room_id.clone(),
                    message: msg,
                }))
            }
            None => w::container(lazy_view(self.empty_chat.clone(), HomeMessage::EmptyChat)),
        }
        .width(Fill)
        .height(Fill);

        let main_content = w::container(w::row![sidebar, chat].height(Fill).spacing(structure.gap))
            .padding(structure.gap)
            .width(Fill)
            .height(Fill);

        let mut stack = stack![main_content];

        if self.overlay.is_open() {
            stack = stack.push(lazy_view(self.overlay.clone(), HomeMessage::Overlay));
        }

        help_root(
            &self.help,
            stack,
            HomeMessage::HelpHover,
            HomeMessage::HelpExit,
        )
        .boxed()
    }
}
