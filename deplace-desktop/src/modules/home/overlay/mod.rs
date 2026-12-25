use crate::{
    components::backdrop::{backdrop, popup_backdrop},
    helpers::iced_clipboard_write,
};
use context_menu::{ContextMenuAction, ContextMenuMessage};
use deplace_core::{settings::SettingsSection, state::AppState, timeline::event::TimelineEventId};
use iced::{
    Length::Fill,
    Task,
    advanced::widget::{operate, operation::scrollable::snap_to},
    keyboard::key::Named,
    widget::{container, operation::focus, scrollable::RelativeOffset},
};
use macros::iced_cache;
use media::{MediaOverlay, MediaOverlayAction, MediaOverlayMessage};
use modify_item::{ModifyItemAction, ModifyItemMessage};
use profile::{OverlayProfile, ProfileAction, ProfileMessage};
use quick_select::{
    QUICK_SELECT_INPUT_ID, QUICK_SELECT_LIST_ID, QuickSelect, QuickSelectAction, QuickSelectMessage,
};
use room_search::{RoomSearch, RoomSearchAction, RoomSearchMessage};
use settings::{SETTINGS_INPUT_ID, SettingsAction, SettingsMessage, SettingsView};

use crate::common::*;

mod context_menu;
mod media;
mod modify_item;
mod profile;
mod quick_select;
mod room_search;
mod settings;

pub use context_menu::{ContextMenu, ContextMenuKind};
pub use media::OverlayMediaType;
pub use modify_item::Modifymessage;
pub use room_search::RoomSearchParams;

use super::HomeMessage;

#[iced_cache(Clone)]
pub struct Overlay {
    state: AppState,

    #[hash]
    overlay_state: Option<OverlayState>,

    quickselect: QuickSelect,
    room_search: RoomSearch,
    settings: SettingsView,
    profile: Option<OverlayProfile>,
}

impl ExtraHash for Overlay {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self.overlay_state {
            Some(OverlayState::QuickSelect) => self.quickselect.hash(state),
            Some(OverlayState::SearchRooms) => self.room_search.hash(state),
            Some(OverlayState::Settings) => self.settings.hash(state),
            Some(OverlayState::Profile) => self.profile.hash(state),
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
pub enum OverlayMessage {
    Close,
    Noop,
    Profile(ProfileMessage),
    QuickSelect(QuickSelectMessage),
    SearchRooms(RoomSearchMessage),
    Settings(SettingsMessage),
    KeyboardEvent(iced::keyboard::Event),
    ContextMenu(ContextMenuMessage),
    ModifyItem(ModifyItemMessage),
    Media(MediaOverlayMessage),
}

#[derive(Clone)]
enum OverlayState {
    SearchRooms,
    QuickSelect,
    Settings,
    Profile,
    ContextMenu(ContextMenu),
    ModifyItem(Modifymessage),
    Media(MediaOverlay),
}

impl Hash for OverlayState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            OverlayState::QuickSelect => state.write_u8(0),
            OverlayState::Settings => state.write_u8(1),
            OverlayState::Profile => state.write_u8(2),
            OverlayState::ContextMenu(menu) => {
                state.write_u8(3);
                menu.hash(state);
            }
            OverlayState::ModifyItem(modify) => {
                state.write_u8(4);
                modify.hash(state);
            }
            OverlayState::Media(media) => {
                state.write_u8(5);
                media.hash(state);
            }
            OverlayState::SearchRooms => state.write_u8(6),
        }
    }
}

impl PartialEq for OverlayState {
    fn eq(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (OverlayState::QuickSelect, OverlayState::QuickSelect)
                | (OverlayState::Settings, OverlayState::Settings)
                | (OverlayState::Profile, OverlayState::Profile)
                | (OverlayState::ContextMenu(_), OverlayState::ContextMenu(_))
                | (OverlayState::ModifyItem(_), OverlayState::ModifyItem(_))
                | (OverlayState::Media(_), OverlayState::Media(_))
        )
    }
}

impl Overlay {
    pub fn new(state: &AppState) -> Self {
        let quickselect = QuickSelect::new(state);
        let room_search = RoomSearch::new(state);
        let settings = SettingsView::new(state);

        Self {
            state: state.clone(),

            overlay_state: None,

            quickselect,
            room_search,
            settings,
            profile: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.overlay_state.is_some()
    }

    pub fn close(&mut self) -> Option<OverlayAction> {
        let was_fullscreen = matches!(&self.overlay_state, Some(OverlayState::Media(media)) if media.wants_fullscreen());
        self.overlay_state = None;
        self.settings.stop_audio_test();
        was_fullscreen.then_some(OverlayAction::ExitFullscreen)
    }

    pub fn toggle_quick_select(&mut self) -> Option<Task<()>> {
        tracing::trace!("Toggling quick select");
        if self.overlay_state == Some(OverlayState::QuickSelect) {
            self.overlay_state = None;
            None
        } else {
            self.overlay_state = Some(OverlayState::QuickSelect);
            // The list keeps its scroll position between openings, so start it
            // at the top again together with the reset selection.
            self.quickselect.reset();

            Some(Task::batch([
                focus(QUICK_SELECT_INPUT_ID),
                operate(snap_to(
                    QUICK_SELECT_LIST_ID,
                    RelativeOffset::START.into(),
                    w::operation::Animation::Instant,
                )),
            ]))
        }
    }

    /// Opens the settings on the given section, or closes them when that
    /// section is already the one on screen.
    pub fn toggle_settings(&mut self, section: SettingsSection) -> Option<Task<()>> {
        tracing::trace!("Toggling settings");
        if self.overlay_state == Some(OverlayState::Settings) {
            if self.settings.shows(section) {
                self.overlay_state = None;
                return None;
            }
            self.settings.set_section(section);
            return Some(focus(SETTINGS_INPUT_ID));
        }

        self.settings.set_section(section);
        self.overlay_state = Some(OverlayState::Settings);
        Some(focus(SETTINGS_INPUT_ID))
    }

    pub fn open_profile(&mut self, member: Member, bounds: Rectangle) {
        tracing::trace!("Opening profile for {:?}", member.user_id());
        self.overlay_state = Some(OverlayState::Profile);
        self.profile = Some(OverlayProfile::new(self.state.clone(), member, bounds));
    }

    pub fn open_context_menu(&mut self, menu: ContextMenu) {
        tracing::trace!("Opening context menu at {:?}", menu.position);
        self.overlay_state = Some(OverlayState::ContextMenu(menu));
    }

    pub fn open_modify_item(&mut self, modify: Modifymessage) {
        self.overlay_state = Some(OverlayState::ModifyItem(modify));
    }

    pub fn open_media_overlay(&mut self, media: OverlayMediaType) {
        self.overlay_state = Some(OverlayState::Media(MediaOverlay::new(&self.state, media)));
    }

    pub fn open_room_search(&mut self, params: Option<RoomSearchParams>) {
        if let Some(params) = params {
            self.room_search.set_params(params);
        }
        self.overlay_state = Some(OverlayState::SearchRooms);
    }
}

#[derive(Debug)]
pub enum OverlayAction {
    Run(Task<()>),
    Perform(Task<OverlayMessage>),
    ChangeRoom(Option<DePlaceRoom>),
    SetIsReplyingTo {
        item_id: TimelineEventId,
        room_id: Arc<OwnedRoomId>,
    },
    SetIsEditing {
        item_id: TimelineEventId,
        room_id: Arc<OwnedRoomId>,
    },
    HelpHover(Option<HelpKey>),
    /// A video media overlay just closed, so the window should drop out of
    /// fullscreen again.
    ExitFullscreen,
    OpenMediaOverlay(OverlayMediaType),
    HomeMessage(Box<HomeMessage>),
}

impl IcedWidget<OverlayMessage, OverlayAction> for Overlay {
    fn update(&mut self, message: OverlayMessage) -> Option<OverlayAction> {
        match message {
            OverlayMessage::ModifyItem(message) => {
                if let Some(OverlayState::ModifyItem(item)) = &mut self.overlay_state {
                    match item.update(message)? {
                        ModifyItemAction::Run(task) => {
                            self.close();
                            Some(OverlayAction::Run(task))
                        }
                        ModifyItemAction::Perform(task) => {
                            Some(OverlayAction::Perform(task.map(OverlayMessage::ModifyItem)))
                        }
                        ModifyItemAction::Close => self.close(),
                    }
                } else {
                    None
                }
            }
            OverlayMessage::Close => self.close(),
            OverlayMessage::Noop => None,
            OverlayMessage::QuickSelect(msg) => {
                if !matches!(self.overlay_state, Some(OverlayState::QuickSelect)) {
                    return None;
                }
                match self.quickselect.update(msg)? {
                    QuickSelectAction::Run(task) => Some(OverlayAction::Run(task)),
                    QuickSelectAction::ChangeRoom(room) => {
                        self.close();
                        Some(OverlayAction::ChangeRoom(room))
                    }
                    QuickSelectAction::Close => self.close(),
                    QuickSelectAction::OpenMediaOverlay(media) => {
                        Some(OverlayAction::OpenMediaOverlay(media))
                    }
                }
            }
            OverlayMessage::SearchRooms(msg) => {
                if !matches!(self.overlay_state, Some(OverlayState::SearchRooms)) {
                    return None;
                }
                match self.room_search.update(msg)? {
                    RoomSearchAction::Run(task) => Some(OverlayAction::Run(task)),
                    RoomSearchAction::ChangeRoom(room) => {
                        self.close();
                        Some(OverlayAction::ChangeRoom(room))
                    }
                    RoomSearchAction::Close => self.close(),
                    RoomSearchAction::OpenMediaOverlay(media) => {
                        Some(OverlayAction::OpenMediaOverlay(media))
                    }
                }
            }
            OverlayMessage::Settings(msg) => {
                if !matches!(self.overlay_state, Some(OverlayState::Settings)) {
                    return None;
                }
                match self.settings.update(msg)? {
                    SettingsAction::Run(task) => Some(OverlayAction::Run(task)),
                    SettingsAction::OpenMediaOverlay(media) => {
                        Some(OverlayAction::OpenMediaOverlay(media))
                    }
                    SettingsAction::Perform(task) => {
                        Some(OverlayAction::Perform(task.map(OverlayMessage::Settings)))
                    }
                }
            }
            OverlayMessage::KeyboardEvent(event) => match self.overlay_state.as_mut()? {
                OverlayState::QuickSelect => {
                    match self
                        .quickselect
                        .update(QuickSelectMessage::KeyboardEvent(event))?
                    {
                        QuickSelectAction::Run(task) => Some(OverlayAction::Run(task)),
                        QuickSelectAction::ChangeRoom(room) => {
                            self.overlay_state = None;
                            Some(OverlayAction::ChangeRoom(room))
                        }
                        QuickSelectAction::Close => {
                            self.overlay_state = None;
                            None
                        }
                        QuickSelectAction::OpenMediaOverlay(media) => {
                            Some(OverlayAction::OpenMediaOverlay(media))
                        }
                    }
                }
                OverlayState::SearchRooms => {
                    match self
                        .room_search
                        .update(RoomSearchMessage::KeyboardEvent(event))?
                    {
                        RoomSearchAction::Run(task) => Some(OverlayAction::Run(task)),
                        RoomSearchAction::ChangeRoom(room) => {
                            self.overlay_state = None;
                            Some(OverlayAction::ChangeRoom(room))
                        }
                        RoomSearchAction::Close => {
                            self.overlay_state = None;
                            None
                        }
                        RoomSearchAction::OpenMediaOverlay(media) => {
                            Some(OverlayAction::OpenMediaOverlay(media))
                        }
                    }
                }
                OverlayState::ModifyItem(overlay) => {
                    match overlay.update(ModifyItemMessage::KeyboardEvent(event))? {
                        ModifyItemAction::Run(task) => {
                            self.close();
                            Some(OverlayAction::Run(task))
                        }
                        ModifyItemAction::Perform(task) => {
                            Some(OverlayAction::Perform(task.map(OverlayMessage::ModifyItem)))
                        }
                        ModifyItemAction::Close => self.close(),
                    }
                }
                OverlayState::Settings => {
                    if let iced::keyboard::Event::KeyPressed { key, .. } = event
                        && iced::keyboard::Key::Named(Named::Escape) == key
                    {
                        self.close();
                    }
                    tracing::info!("No keyboard event handler for settings implemented");
                    None
                }
                OverlayState::Profile => {
                    if let iced::keyboard::Event::KeyPressed { key, .. } = event
                        && iced::keyboard::Key::Named(Named::Escape) == key
                    {
                        self.close();
                    }
                    tracing::info!("No keyboard event handler for profile implemented");
                    None
                }
                OverlayState::ContextMenu(_) => {
                    if let iced::keyboard::Event::KeyPressed { key, .. } = event
                        && iced::keyboard::Key::Named(Named::Escape) == key
                    {
                        self.close();
                    }
                    tracing::info!("No keyboard event handler for context menu implemented");
                    None
                }
                OverlayState::Media(_) => {
                    if let iced::keyboard::Event::KeyPressed { key, .. } = event
                        && iced::keyboard::Key::Named(Named::Escape) == key
                    {
                        self.close();
                    }
                    tracing::info!("No keyboard event handler for media implemented");
                    None
                }
            },
            OverlayMessage::Profile(message) => {
                if let Some(profile) = &mut self.profile {
                    match profile.update(message)? {
                        ProfileAction::CopyUserId(user_id) => {
                            Some(OverlayAction::Run(iced_clipboard_write(user_id)))
                        }
                        ProfileAction::Close => {
                            self.close();
                            None
                        }
                        ProfileAction::OpenMediaOverlay(media) => {
                            Some(OverlayAction::OpenMediaOverlay(media))
                        }
                    }
                } else {
                    None
                }
            }
            OverlayMessage::Media(message) => {
                if let Some(OverlayState::Media(media)) = &mut self.overlay_state {
                    match media.update(message)? {
                        MediaOverlayAction::Close => self.close(),
                        MediaOverlayAction::HelpHover(help_key) => {
                            Some(OverlayAction::HelpHover(help_key))
                        }
                        MediaOverlayAction::LeaveFullscreen => self.close(),
                        MediaOverlayAction::OpenMediaOverlay(media) => {
                            Some(OverlayAction::OpenMediaOverlay(media))
                        }
                    }
                } else {
                    None
                }
            }
            OverlayMessage::ContextMenu(message) => {
                if let Some(OverlayState::ContextMenu(menu)) = &mut self.overlay_state {
                    match menu.update(message)? {
                        ContextMenuAction::SetReplyingTo { item_id, room_id } => {
                            self.overlay_state = None;
                            Some(OverlayAction::SetIsReplyingTo { item_id, room_id })
                        }
                        ContextMenuAction::OpenModifyItem(modify) => {
                            self.overlay_state = Some(OverlayState::ModifyItem(modify));
                            None
                        }
                        ContextMenuAction::Run(task) => {
                            self.overlay_state = None;
                            Some(OverlayAction::Run(task))
                        }
                        ContextMenuAction::SetIsEditing { item_id, room_id } => {
                            self.overlay_state = None;
                            Some(OverlayAction::SetIsEditing { item_id, room_id })
                        }
                        ContextMenuAction::HomeMessage(message) => {
                            self.overlay_state = None;
                            Some(OverlayAction::HomeMessage(message))
                        }
                    }
                } else {
                    None
                }
            }
        }
    }

    fn view(&self) -> iced::Element<'static, OverlayMessage> {
        let Some(state) = &self.overlay_state else {
            return Space::new().boxed();
        };

        let theme = theme();
        let structure = structure();

        let content: Element<'static, OverlayMessage> = match state {
            OverlayState::Profile => {
                let Some(profile) = &self.profile else {
                    return Space::new().boxed();
                };
                profile.view().map_el(OverlayMessage::Profile)
            }
            OverlayState::ContextMenu(menu) => menu.view().map_el(OverlayMessage::ContextMenu),
            OverlayState::QuickSelect => render_with_backdrop(
                theme,
                structure,
                self.quickselect.view().map_el(OverlayMessage::QuickSelect),
            ),
            OverlayState::SearchRooms => render_with_backdrop(
                theme,
                structure,
                self.room_search.view().map_el(OverlayMessage::SearchRooms),
            ),
            OverlayState::Settings => render_with_backdrop(
                theme,
                structure,
                self.settings.view().map_el(OverlayMessage::Settings),
            ),
            OverlayState::Media(media) => {
                let content = media.view().map_el(OverlayMessage::Media);

                // Fullscreen media plays edge to edge, so it must not sit in a
                // padded dialog.
                match media.wants_fullscreen() {
                    true => content,
                    false => render_with_backdrop(theme, structure, content),
                }
            }
            OverlayState::ModifyItem(modify) => render_with_backdrop(
                theme,
                structure,
                modify.view().map_el(OverlayMessage::ModifyItem),
            ),
        };

        // A menu behaves like a popup, everything else like a modal.
        match state {
            OverlayState::ContextMenu(_) => popup_backdrop(content, OverlayMessage::Close).boxed(),
            _ => backdrop(content, OverlayMessage::Close).boxed(),
        }
    }
}

fn render_with_backdrop(
    theme: Theme,
    structure: Structure,
    content: Element<'static, OverlayMessage>,
) -> Element<'static, OverlayMessage> {
    let dialog = container(content).padding(structure.gap);

    container(dialog)
        .width(Fill)
        .height(Fill)
        .center(Fill)
        .style(move |_| container::Style {
            background: Some(theme.backdrop.into()),
            ..Default::default()
        })
        .boxed()
}
