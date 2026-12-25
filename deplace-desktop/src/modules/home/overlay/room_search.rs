use std::sync::{Arc, Mutex};

use crate::{
    common::*,
    components::profile::OpenMediaOverlayExt,
    modules::home::{DEFAULT_ROOM_ICON, SPACE_ICON},
};

use deplace_core::{settings::NameDecoration, state::AppState};
use iced::{
    Alignment, Element, Length, Rectangle, Task,
    advanced::widget::{operate, operation::scrollable::scroll_to_reveal},
    border::Radius,
    keyboard::{Event, Key, key::Named},
    widget::{Id, column, opaque, row, space},
};
use macros::iced_cache;
use sweeten::widget::list::Content;

use crate::common::{IcedWidget, themed_scrollable};
use crate::components::track_bounds::track_bounds;

use super::OverlayMediaType;

pub const QUICK_SELECT_INPUT_ID: &str = "quick_select_input";
pub const QUICK_SELECT_LIST_ID: Id = Id::new("quick_select_list");

#[derive(Clone, Debug, Copy, PartialEq, Eq, Hash, Default)]
pub enum RoomSearchParams {
    #[default]
    Users,
    RoomsAndSpaces {
        rooms: bool,
        spaces: bool,
    },
}

impl RoomSearchParams {
    pub fn users() -> Self {
        Self::Users
    }

    pub fn spaces() -> Self {
        Self::RoomsAndSpaces {
            rooms: false,
            spaces: true,
        }
    }

    pub fn rooms() -> Self {
        Self::RoomsAndSpaces {
            rooms: true,
            spaces: false,
        }
    }

    pub fn rooms_and_spaces(rooms: bool, spaces: bool) -> Self {
        if !rooms && !spaces {
            return Self::Users;
        }
        Self::RoomsAndSpaces { rooms, spaces }
    }

    fn toggle_rooms(&mut self) {
        *self = match self {
            Self::Users => Self::rooms(),
            Self::RoomsAndSpaces { rooms, spaces } => Self::rooms_and_spaces(!*rooms, *spaces),
        };
    }

    fn toggle_spaces(&mut self) {
        *self = match self {
            Self::Users => Self::spaces(),
            Self::RoomsAndSpaces { rooms, spaces } => Self::rooms_and_spaces(*rooms, !*spaces),
        };
    }

    fn toggle_users(&mut self) {
        *self = match self {
            Self::Users => Self::rooms_and_spaces(true, true),
            Self::RoomsAndSpaces { .. } => Self::Users,
        };
    }

    fn search_placeholder(&self) -> &'static str {
        match self {
            Self::Users => "Search users...",
            Self::RoomsAndSpaces {
                rooms: false,
                spaces: true,
            } => "Search spaces...",
            Self::RoomsAndSpaces { .. } => "Search rooms...",
        }
    }

    fn is_users(&self) -> bool {
        matches!(self, Self::Users)
    }

    fn is_rooms(&self) -> bool {
        matches!(self, Self::RoomsAndSpaces { rooms: true, .. })
    }

    fn is_spaces(&self) -> bool {
        matches!(self, Self::RoomsAndSpaces { spaces: true, .. })
    }

    fn render(&self, theme: Theme, structure: Structure) -> Element<'static, RoomSearchMessage> {
        let radius = structure.inner_border_radius;

        let is_users = self.is_users();
        let is_rooms = self.is_rooms();
        let is_spaces = self.is_spaces();
        let is_spaces_or_rooms = is_spaces || is_rooms;

        let icon_size = structure.font_size * 1.3;

        let button_style = move |active, section_active| {
            ButtonStyle::default()
                .text_colors(
                    if active {
                        theme.colors.success
                    } else {
                        theme.text.dim
                    },
                    if active {
                        theme.colors.success
                    } else {
                        theme.text.normal
                    },
                )
                .backgrounds(
                    None::<Color>,
                    Some(if active {
                        theme.colors.success.scale_alpha(0.3)
                    } else if section_active {
                        theme.solid_bg
                    } else {
                        theme.solid_hover_bg
                    }),
                )
                .both_borders(border::rounded(structure.semi_small_border_radius()))
        };

        let spaces_buttons = w::container(
            w::row![
                themed_tooltip_text(
                    animated_button(phosphor_icon(DEFAULT_ROOM_ICON).size(icon_size))
                        .on_press(RoomSearchMessage::ToggleRooms)
                        .style(button_style(is_rooms, is_spaces_or_rooms))
                        .padding(structure.small_gap / 2.0),
                    "Toggle non-space rooms",
                    structure,
                    theme
                ),
                themed_tooltip_text(
                    animated_button(phosphor_icon(SPACE_ICON).size(icon_size))
                        .on_press(RoomSearchMessage::ToggleSpaces)
                        .style(button_style(is_spaces, is_spaces_or_rooms))
                        .padding(structure.small_gap / 2.0),
                    "Toggle space rooms",
                    structure,
                    theme
                ),
            ]
            .spacing(structure.small_gap / 2.0),
        )
        .colored_rounded(
            if is_users {
                theme.solid_bg
            } else {
                theme.solid_hover_bg
            },
            Radius::new(radius).right(0.0),
        )
        .padding(structure.small_gap / 2.0);

        let users_button = w::container(themed_tooltip_text(
            animated_button(phosphor_icon(phosphor_svgs::icon::user::BOLD).size(icon_size))
                .on_press(RoomSearchMessage::ToggleUsers)
                .style(button_style(is_users, is_users))
                .padding(structure.small_gap / 2.0),
            "Toggle users",
            structure,
            theme,
        ))
        .colored_rounded(
            if is_users {
                theme.solid_hover_bg
            } else {
                theme.solid_bg
            },
            Radius::new(radius).left(0.0),
        )
        .padding(structure.small_gap / 2.0);

        w::container(
            w::row![
                spaces_buttons,
                w::container(EMPTY_WIDGET)
                    .width(structure.border_thickness)
                    .height(Fill)
                    .colored_rounded(theme.border, 0.0),
                users_button,
            ]
            .height(Shrink),
        )
        .colored_rounded_with_border(
            theme.solid_bg,
            radius,
            structure.border_thickness,
            theme.border,
        )
        .padding(structure.border_thickness)
        .boxed()
    }
}

#[iced_cache(Clone)]
pub struct RoomSearch {
    state: AppState,

    name_decoration: Receiver<NameDecoration>,

    #[hash]
    params: RoomSearchParams,

    #[hash]
    input: String,

    #[hash]
    selected_index: usize,
    #[hash]
    hovered_index: Option<usize>,

    content: Content<String, AnyProfile>,

    /// Top-left of the list content for relative coords
    /// for scroll_to_reveal
    list_origin: Arc<Mutex<Option<Point>>>,
    /// Set by the arrow keys, so only a focus move scrolls the list.
    reveal_pending: bool,
}

impl ExtraHash for RoomSearch {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name_decoration.borrow().hash(state);
    }
}

#[derive(Clone, Debug)]
pub enum RoomSearchMessage {
    Input(String),
    SelectItem(usize),
    KeyboardEvent(Event),
    RoomSwitchDone,
    HoverItem(usize),
    UnhoverItem(usize),
    SelectedItemBounds(Rectangle),
    ListContentBounds(Rectangle),
    OpenMediaOverlay(OverlayMediaType),
    ToggleSpaces,
    ToggleRooms,
    ToggleUsers,
}

impl OpenMediaOverlayExt for RoomSearchMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        Self::OpenMediaOverlay(media)
    }
}

#[derive(Debug)]
pub enum RoomSearchAction {
    Run(Task<()>),
    ChangeRoom(Option<DePlaceRoom>),
    Close,
    OpenMediaOverlay(OverlayMediaType),
}

impl RoomSearch {
    pub fn new(state: &AppState) -> Self {
        Self {
            name_decoration: state.settings().name_decoration.watch(),

            state: state.clone(),
            input: String::new(),

            params: RoomSearchParams::default(),
            content: Content::new(),

            list_origin: Arc::new(Mutex::new(None)),
            reveal_pending: false,

            selected_index: 0,
            hovered_index: None,
        }
    }

    pub fn set_params(&mut self, params: RoomSearchParams) {
        self.params = params;
    }

    fn clear(&mut self) {
        self.input = String::from("");
        self.selected_index = 0;
        self.content = Content::new();
    }
}

impl IcedWidget<RoomSearchMessage, RoomSearchAction> for RoomSearch {
    fn update(&mut self, message: RoomSearchMessage) -> Option<RoomSearchAction> {
        match message {
            RoomSearchMessage::OpenMediaOverlay(media) => {
                Some(RoomSearchAction::OpenMediaOverlay(media))
            }
            RoomSearchMessage::ToggleSpaces => {
                self.params.toggle_spaces();
                None
            }
            RoomSearchMessage::ToggleRooms => {
                self.params.toggle_rooms();
                None
            }
            RoomSearchMessage::ToggleUsers => {
                self.params.toggle_users();
                None
            }
            RoomSearchMessage::HoverItem(index) => {
                self.hovered_index = Some(index);
                None
            }
            RoomSearchMessage::UnhoverItem(index) => {
                if self.hovered_index == Some(index) {
                    self.hovered_index = None;
                }
                None
            }
            RoomSearchMessage::Input(input) => {
                if input != self.input {
                    self.input = input.clone();
                    self.selected_index = 0;
                }
                None
            }
            // QuickSelectMessage::SelectRoom(room_id) => Some(QuickSelectAction::Run(Some(room_id))),
            RoomSearchMessage::KeyboardEvent(event) => {
                if let Event::KeyPressed { key, .. } = event {
                    let displayed_rooms = self.content.index_map();
                    let count = displayed_rooms.len();

                    if count > 0 {
                        // Keep selected_index in bounds if items changed
                        if self.selected_index >= count {
                            self.selected_index = 0;
                        }

                        match key {
                            Key::Named(Named::ArrowDown) => {
                                self.selected_index = (self.selected_index + 1) % count;
                                self.reveal_pending = true;
                            }
                            Key::Named(Named::ArrowUp) => {
                                if self.selected_index == 0 {
                                    self.selected_index = count - 1;
                                } else {
                                    self.selected_index -= 1;
                                }
                                self.reveal_pending = true;
                            }
                            Key::Named(Named::Escape) => {
                                self.clear();
                                return Some(RoomSearchAction::Close);
                            }
                            // Key::Named(Named::Enter) => {
                            //     if let Some(room_id) = displayed_rooms.get(self.selected_index) {
                            //         let room = self.state.client().get_room(room_id);
                            //         let state = self.state.clone();
                            //         return Some(QuickSelectAction::Run(Task::future(
                            //             async move {
                            //                 state.set_active_room(room).await;
                            //             },
                            //         )));
                            //     }
                            // }
                            _ => {}
                        }
                    }
                }
                None
            }
            RoomSearchMessage::ListContentBounds(bounds) => {
                if let Ok(mut origin) = self.list_origin.lock() {
                    *origin = Some(bounds.position());
                }
                None
            }
            RoomSearchMessage::SelectedItemBounds(bounds) => {
                if !self.reveal_pending {
                    return None;
                }

                let origin = self.list_origin.lock().ok().and_then(|origin| *origin)?;
                self.reveal_pending = false;

                let target = Rectangle {
                    x: bounds.x - origin.x,
                    y: bounds.y - origin.y,
                    width: bounds.width,
                    height: bounds.height,
                };

                Some(RoomSearchAction::Run(operate(scroll_to_reveal::<()>(
                    QUICK_SELECT_LIST_ID,
                    target,
                    w::operation::Animation::Smooth,
                ))))
            }
            RoomSearchMessage::SelectItem(index) => {
                let room = self.content.get_index(index);
                self.clear();
                None
            }
            RoomSearchMessage::RoomSwitchDone => Some(RoomSearchAction::Close),
        }
    }

    fn view(&self) -> Element<'static, RoomSearchMessage> {
        let theme = theme();
        let structure = structure();

        let input_field = text_input(
            self.params.search_placeholder(),
            self.input.clone(),
            theme,
            structure,
        )
        .id(QUICK_SELECT_INPUT_ID)
        .on_input(RoomSearchMessage::Input)
        .on_submit_maybe(
            (!self.content.is_empty())
                .then_some(RoomSearchMessage::SelectItem(self.selected_index)),
        );

        let icon_size = structure.font_size * 1.3;
        let name_decoration = *self.name_decoration.borrow();
        let selected_index = self.selected_index;
        let hovered_index = self.hovered_index;

        let room_list = sweeten::list(self.content.clone(), move |index, _, item| {
            let is_selected = index == selected_index;
            let is_hovered = hovered_index == Some(index);

            let text_color = if is_hovered {
                theme.text.normal.into()
            } else {
                theme.text.dim.into()
            };

            let item_button = w::mouse_area(
                w::container(
                    w::row![
                        item.render_icon(icon_size),
                        if item.is_member() {
                            item.render_name(structure.font_size)
                        } else {
                            item.render_name_decorated(
                                structure.font_size,
                                name_decoration,
                                text_color,
                            )
                        }
                    ]
                    .width(Length::Fill)
                    .align_y(Alignment::Center)
                    .spacing(structure.small_gap),
                )
                .padding(structure.small_gap)
                .style(move |_| ContainerStyle {
                    background: is_selected.then_some(theme.solid_hover_bg.into()),
                    text_color: Some(text_color),
                    border: Border {
                        color: theme.border.into(),
                        width: if is_hovered || is_selected {
                            structure.border_thickness
                        } else {
                            0.0
                        },
                        radius: structure.inner_border_radius.into(),
                    },
                    ..Default::default()
                }),
            )
            .on_press(RoomSearchMessage::SelectItem(index));

            if is_selected {
                track_bounds(item_button, |bounds| {
                    RoomSearchMessage::SelectedItemBounds(bounds)
                })
                .boxed()
            } else {
                item_button.boxed()
            }
        })
        .spacing(structure.small_gap);

        let scrollable_list = themed_scrollable(
            track_bounds(room_list, |bounds| {
                RoomSearchMessage::ListContentBounds(bounds)
            }),
            theme,
            structure,
        )
        .id(QUICK_SELECT_LIST_ID)
        .width(Length::Fill)
        .height(Length::Fill);

        let inner_content = opaque(
            floating_tile(
                theme,
                structure,
                column![
                    row![input_field, self.params.render(theme, structure)]
                        .align_y(Alignment::Center)
                        .spacing(structure.gap),
                    scrollable_list
                ]
                .spacing(structure.gap)
                .width(Length::Fill)
                .height(Length::Fill),
            )
            .padding(structure.gap)
            .width(Length::FillPortion(1))
            .height(Length::FillPortion(1)),
        );

        column![
            space().height(Length::FillPortion(1)),
            row![
                space().width(Length::FillPortion(1)),
                inner_content,
                space().width(Length::FillPortion(1)),
            ]
            .width(Length::Fill)
            .height(Length::FillPortion(1)),
            space().height(Length::FillPortion(1)),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
    }
}
