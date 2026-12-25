use std::sync::{Arc, Mutex};

use crate::{
    common::*,
    components::profile::OpenMediaOverlayExt,
    modules::home::{DEFAULT_ROOM_ICON, SPACE_ICON},
};

use deplace_core::{
    search::{RoomSearch, RoomSearchParams, SearchUpdate},
    settings::NameDecoration,
    state::AppState,
};
use iced::{
    Alignment, Element, Length, Rectangle, Task,
    advanced::widget::{operate, operation::scrollable::scroll_to_reveal},
    border::Radius,
    keyboard::{Event, Key, key::Named},
    widget::{Id, column, opaque, row, space},
};
use macros::iced_cache;
use sweeten::widget::list::{Content, Diff};
use tokio::task::JoinHandle;

use crate::common::{IcedWidget, themed_scrollable};
use crate::components::track_bounds::track_bounds;

use super::OverlayMediaType;

pub const ROOM_SEARCH_INPUT_ID: &str = "room_search_input";
pub const ROOM_SEARCH_LIST_ID: Id = Id::new("room_search_list");

fn render_params(
    params: RoomSearchParams,
    theme: Theme,
    structure: Structure,
) -> Element<'static, RoomSearchMessage> {
    let radius = structure.inner_border_radius;

    let is_users = params.is_users();
    let is_rooms = params.is_rooms();
    let is_spaces = params.is_spaces();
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

#[iced_cache(Clone)]
pub struct RoomSearchView {
    state: AppState,

    name_decoration: Receiver<NameDecoration>,

    #[hash]
    params: RoomSearchParams,
    search: Arc<RoomSearch>,

    #[hash]
    input: String,

    #[hash]
    selected_index: usize,
    #[hash]
    hovered_index: Option<usize>,

    content: Content<Arc<String>, AnyProfile>,

    /// Top-left of the list content for relative coords
    /// for scroll_to_reveal
    list_origin: Arc<Mutex<Option<Point>>>,
    /// Set by the arrow keys, so only a focus move scrolls the list.
    reveal_pending: bool,

    /// The in-flight search task, aborted when a new one is spawned so
    /// stale results can't land after a newer search's results.
    current_search: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl ExtraHash for RoomSearchView {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name_decoration.borrow().hash(state);
        self.params.hash(state);

        for (key, value) in self.content.index_map().as_ref() {
            key.hash(state);
            value.hash(state);
        }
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
    Update(SearchUpdate),
}

impl OpenMediaOverlayExt for RoomSearchMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        Self::OpenMediaOverlay(media)
    }
}

#[derive(Debug)]
pub enum RoomSearchAction {
    Run(Task<()>),
    Close,
    OpenMediaOverlay(OverlayMediaType),
}

impl RoomSearchView {
    pub fn new(state: &AppState) -> (Self, Task<RoomSearchMessage>) {
        let (search, stream) = RoomSearch::new(state);
        let view = Self {
            name_decoration: state.settings().name_decoration.watch(),

            state: state.clone(),
            input: String::new(),
            params: RoomSearchParams::default(),

            content: Content::new(),
            search: Arc::new(search),

            list_origin: Arc::new(Mutex::new(None)),
            reveal_pending: false,
            current_search: Arc::new(Mutex::new(None)),

            selected_index: 0,
            hovered_index: None,
        };

        (view, Task::stream(stream).map(RoomSearchMessage::Update))
    }

    pub fn focus(&mut self) -> Task<()> {
        let handle =
            Arc::make_mut(&mut self.search).spawn_search(self.params, self.input.clone(), 20, None);
        if let Some(previous) = self
            .current_search
            .lock()
            .unwrap_or_else(|poision| poision.into_inner())
            .replace(handle)
        {
            previous.abort();
        }
        w::operation::focus(ROOM_SEARCH_INPUT_ID)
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

impl IcedWidget<RoomSearchMessage, RoomSearchAction> for RoomSearchView {
    fn update(&mut self, message: RoomSearchMessage) -> Option<RoomSearchAction> {
        match message {
            RoomSearchMessage::Update(update) => {
                let diff = match update {
                    SearchUpdate::Clear => Diff::Clear,
                    SearchUpdate::Append(items) => Diff::Append(items),
                    SearchUpdate::Reset(items) => Diff::Reset(items),
                };
                self.content.apply_diffs(vec![diff]);
                None
            }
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
                let handle = Arc::make_mut(&mut self.search).spawn_search(
                    self.params,
                    self.input.clone(),
                    20,
                    None,
                );
                if let Some(previous) = self
                    .current_search
                    .lock()
                    .unwrap_or_else(|poision| poision.into_inner())
                    .replace(handle)
                {
                    previous.abort();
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
                    ROOM_SEARCH_LIST_ID,
                    target,
                    w::operation::Animation::Smooth,
                ))))
            }
            RoomSearchMessage::SelectItem(index) => {
                let item = self.content.get_index(index)?;

                match item {
                    AnyProfile::UserPreview(preview) => self
                        .state
                        .change_or_create_dm(Arc::new(preview.user_id.clone())),
                    AnyProfile::RoomPreview(room) => self
                        .state
                        .spawn_join_room_and_change_active(room.room_id.clone()),
                    _ => {}
                }

                Some(RoomSearchAction::Close)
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
        .id(ROOM_SEARCH_INPUT_ID)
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
        .id(ROOM_SEARCH_LIST_ID)
        .width(Length::Fill)
        .height(Length::Fill);

        let inner_content = opaque(
            floating_tile(
                theme,
                structure,
                column![
                    row![input_field, render_params(self.params, theme, structure)]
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
