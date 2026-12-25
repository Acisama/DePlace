use std::collections::BTreeSet;

use deplace_core::{
    call::{CallJoinStep, CallStreamState, VolumeCell},
    room::call::CallMember,
    search::RoomSearchParams,
    settings::NameDecoration,
    state::ActiveServer,
};
use iced::{Alignment, border::Radius};
use macros::iced_cache;

use crate::{
    MONO_FONT,
    common::*,
    components::{
        PushElement,
        help_mode::SidebarHelpKey,
        link::link,
        profile::{
            OpenMediaOverlayExt, OpenProfileOverlayExt, RoomRenderExt,
            render_icon_with_has_speaking_circle, render_row_of_icons,
        },
        right_click::right_click,
        typing_indicator::typing_indicator,
        volume_bar::{self, volume_bar},
    },
    modules::home::{
        INVITE_ICON, MUTE_ICON, SPEAKER_ICON,
        overlay::{ContextMenu, ContextMenuKind, OverlayMediaType},
    },
};

use super::render_mention_badge;

#[derive(Debug, Clone, Default)]
pub enum ChannelsMessage {
    #[default]
    None,
    SetActiveRoom(DePlaceRoom),
    SetActiveRoomAndServer(DePlaceRoom),
    ToggleCategory(Arc<OwnedRoomId>),
    RoomHovered(Arc<OwnedRoomId>),
    RoomUnhovered(Arc<OwnedRoomId>),
    HelpHover(Option<HelpKey>),
    ShowProfile {
        member: Member,
        bounds: Rectangle,
    },
    CallParticipantHovered {
        room_id: Arc<OwnedRoomId>,
        participant: CallMember,
    },
    CallParticipantUnhovered {
        room_id: Arc<OwnedRoomId>,
        participant: CallMember,
    },
    /// Open the right-click menu of a call participant.
    ParticipantMenu(ContextMenu),
    JoinCall(DePlaceRoom),
    OpenMediaOverlay(OverlayMediaType),
    OpenUserSearch,
}

impl OpenProfileOverlayExt for ChannelsMessage {
    fn open_profile(member: Member, bounds: Rectangle) -> Self {
        Self::ShowProfile { member, bounds }
    }
}

impl HelpOverMessage for ChannelsMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        ChannelsMessage::HelpHover(help)
    }
}

impl OpenMediaOverlayExt for ChannelsMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        Self::OpenMediaOverlay(media)
    }
}

pub enum ChannelsAction {
    SetActiveRoom(DePlaceRoom),
    SetActiveRoomAndServer(DePlaceRoom),
    HelpHover(Option<HelpKey>),
    ShowProfile { member: Member, bounds: Rectangle },
    ParticipantMenu(ContextMenu),
    JoinCall(DePlaceRoom),
    OpenMediaOverlay(OverlayMediaType),
    OpenRoomSearch(RoomSearchParams),
}

#[iced_cache(Clone)]
pub struct ServerChannels {
    room_store: Arc<RoomStore>,

    #[hash]
    collapsed_categories: BTreeSet<Arc<OwnedRoomId>>,

    #[hash]
    hovered_room_id: Option<Arc<OwnedRoomId>>,

    #[hash]
    hovered_call_participant: Option<(Arc<OwnedRoomId>, CallMember)>,

    name_decoration: Receiver<NameDecoration>,
    show_typing_indicators: Receiver<bool>,

    active_room: Receiver<Option<DePlaceRoom>>,
    active_server: Receiver<ActiveServer>,
}

impl ExtraHash for ServerChannels {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name_decoration.borrow().hash(state);
        self.show_typing_indicators.borrow().hash(state);

        for room in self.room_store.home_rooms().iter() {
            room.hash_all(state);
        }

        let rooms = if let Some(server) = self.active_server.borrow().as_server() {
            &self.room_store.get_all_children(server.room_id_ref())
        } else {
            &self.room_store.home_rooms()
        };
        for room in rooms {
            room.hash_selective(state, true, true, false, true);
        }
    }
}

impl ServerChannels {
    pub fn new(state: &AppState) -> Self {
        Self {
            room_store: state.room_store(),

            collapsed_categories: BTreeSet::new(),

            hovered_room_id: None,
            hovered_call_participant: None,

            name_decoration: state.settings().name_decoration.watch(),
            show_typing_indicators: state.settings().show_typing_indicators.watch(),

            active_room: state.active_room(),
            active_server: state.active_server(),
        }
    }
}

impl IcedWidget<ChannelsMessage, ChannelsAction> for ServerChannels {
    fn update(&mut self, msg: ChannelsMessage) -> Option<ChannelsAction> {
        match msg {
            ChannelsMessage::OpenMediaOverlay(media) => {
                Some(ChannelsAction::OpenMediaOverlay(media))
            }
            ChannelsMessage::SetActiveRoomAndServer(room_id) => {
                Some(ChannelsAction::SetActiveRoomAndServer(room_id))
            }
            ChannelsMessage::JoinCall(room) => {
                // Only call rooms join on double click, and only when we
                // are not in the call already
                if room.room_type().is_call() && !room.call().own_user_device_is_in_call() {
                    Some(ChannelsAction::JoinCall(room))
                } else {
                    None
                }
            }
            ChannelsMessage::OpenUserSearch => {
                Some(ChannelsAction::OpenRoomSearch(RoomSearchParams::Users))
            }
            ChannelsMessage::ParticipantMenu(menu) => Some(ChannelsAction::ParticipantMenu(menu)),
            ChannelsMessage::HelpHover(key) => Some(ChannelsAction::HelpHover(key)),
            ChannelsMessage::RoomHovered(id) => {
                self.hovered_room_id = Some(id);
                None
            }
            ChannelsMessage::RoomUnhovered(id) => {
                if self.hovered_room_id.as_ref() == Some(&id) {
                    self.hovered_room_id = None;
                }
                None
            }
            ChannelsMessage::None => None,
            ChannelsMessage::SetActiveRoom(room) => Some(ChannelsAction::SetActiveRoom(room)),
            ChannelsMessage::ToggleCategory(id) => {
                if self.collapsed_categories.contains(&id) {
                    self.collapsed_categories.remove(&id);
                } else {
                    self.collapsed_categories.insert(id);
                }
                None
            }
            ChannelsMessage::ShowProfile { member, bounds } => {
                Some(ChannelsAction::ShowProfile { member, bounds })
            }
            ChannelsMessage::CallParticipantHovered {
                room_id,
                participant,
            } => {
                self.hovered_call_participant = Some((room_id, participant));
                None
            }
            ChannelsMessage::CallParticipantUnhovered {
                room_id,
                participant,
            } => {
                if self.hovered_call_participant == Some((room_id, participant)) {
                    self.hovered_call_participant = None;
                }
                None
            }
        }
    }

    fn view(&self) -> Element<'static, ChannelsMessage> {
        let theme = theme();
        let structure = structure();

        let active_server = self.active_server.borrow().clone();
        let active_room_id = self.active_room.borrow().as_ref().map(|r| r.room_id());

        let hovered_room_id = self.hovered_room_id.clone();
        let hovered_call_participant = self.hovered_call_participant.clone();

        let channels: Arc<Vec<_>> = match &active_server {
            ActiveServer::Home => self.room_store.home_rooms(),
            ActiveServer::Server(server) => Arc::new(
                self.room_store
                    .get_children(server.room_id_ref())
                    .unwrap_or_default(),
            ),
        };

        let room_store = &self.room_store;
        let name_decoration = *self.name_decoration.borrow();
        let help_view = HelpView::new(theme);

        let (whole_key, name_key) = if active_server.is_home() {
            (
                "A view of your direct message conversations and rooms not in a server",
                "You are in direct messages",
            )
        } else {
            (
                "An view of channels in the active server",
                "The name of the active server",
            )
        };

        let in_server = !active_server.is_home();
        let show_typing_indicators = *self.show_typing_indicators.borrow();

        let room_list = themed_scrollable(
            w::Column::with_children(channels.iter().enumerate().map(|(i, r)| {
                render_channel(
                    theme,
                    structure,
                    &active_room_id,
                    &hovered_room_id,
                    &hovered_call_participant,
                    r,
                    room_store,
                    &self.collapsed_categories,
                    name_decoration,
                    show_typing_indicators,
                    if r.is_dm() || !in_server {
                        structure.sidebar.dm_icon_height
                    } else {
                        structure.sidebar.channel_icon_height
                    },
                    &help_view,
                    i,
                    in_server,
                )
            }))
            .spacing(structure.divider_width)
            .height(Fill)
            .padding(structure.small_gap),
            theme,
            structure,
        );

        let active_server_name = active_server.displayname();

        let padding = (structure.header.height - structure.large_font_size) / 2.0;

        let name = pan(weighted_text(active_server_name, Weight::Bold)
            .size(structure.large_font_size)
            .color(theme.text.normal)
            .wrapping(text::Wrapping::None)
            .center()
            .align_x(w::text::Alignment::Left)
            .height(Fill))
        .width(Fill);

        let header = w::row![
            name,
            if let Some(server) = active_server.as_server().cloned() {
                w::container(
                    help_view.call(
                        SidebarHelpKey::ServerHomeButton,
                        "Opens the server home view",
                        themed_tooltip_text(
                            animated_button(phosphor_icon(phosphor_svgs::icon::house_simple::BOLD))
                                .center(structure.large_font_size)
                                .style(ButtonStyle::default().standard_text_color(theme))
                                .on_press(ChannelsMessage::SetActiveRoomAndServer(server)),
                            "Server home view",
                            structure,
                            theme,
                        ),
                    ),
                )
                .padding(padding::right(padding).left(structure.small_gap))
                .boxed()
            } else {
                w::container(
                    help_view
                        .call(
                            SidebarHelpKey::AddUserButton,
                            "Start a chat with a user",
                            themed_tooltip_text(
                                animated_button(phosphor_icon(
                                    phosphor_svgs::icon::user_plus::REGULAR,
                                ))
                                .style(
                                    ButtonStyle::default()
                                        .text_colors(theme.colors.success, theme.solid_bg)
                                        .backgrounds(
                                            Some(theme.colors.success.scale_alpha(0.3)),
                                            Some(theme.colors.success),
                                        )
                                        .normal_border_on_hover(
                                            border::rounded(structure.large_font_size * 1.3 * 0.5),
                                            |border| {
                                                border
                                                    .rounded(structure.large_font_size * 1.3 * 0.25)
                                            },
                                        ),
                                )
                                .padding(structure.small_gap / 2.0)
                                .center(structure.large_font_size * 1.3)
                                .on_press(ChannelsMessage::OpenUserSearch),
                                "Start a new chat",
                                structure,
                                theme,
                            ),
                        )
                        .boxed(),
                )
                .padding(padding::right(padding).left(structure.small_gap))
                .boxed()
            }
        ]
        .align_y(Alignment::Center)
        .height(structure.header.height)
        .padding(padding::left(padding))
        .boxed();

        let content = floating_tile(
            theme,
            structure,
            w::column![
                help_view
                    .call(
                        HelpKey::Sidebar(SidebarHelpKey::ServerName),
                        name_key,
                        header,
                    )
                    .radius(Radius {
                        top_left: structure.outer_border_radius,
                        top_right: structure.outer_border_radius,
                        bottom_left: 0.0,
                        bottom_right: 0.0,
                    }),
                w::container(Space::new())
                    .width(Fill)
                    .height(structure.border_thickness)
                    .style(move |_| ContainerStyle::default().background(theme.border)),
                room_list
            ],
        )
        .width(structure.sidebar.width)
        .height(Fill);

        help_view
            .call(
                HelpKey::Sidebar(SidebarHelpKey::Channels),
                whole_key,
                content,
            )
            .radius(structure.outer_border_radius)
            .boxed()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_channel(
    theme: Theme,
    structure: Structure,
    active_room_id: &Option<Arc<OwnedRoomId>>,
    hovered_room_id: &Option<Arc<OwnedRoomId>>,
    hovered_call_participant: &Option<(Arc<OwnedRoomId>, CallMember)>,
    room: &DePlaceRoom,
    room_store: &RoomStore,
    collapsed_categories: &BTreeSet<Arc<OwnedRoomId>>,
    name_decoration: NameDecoration,
    show_typing_indicators: bool,
    icon_size: f32,
    help_view: &HelpView<ChannelsMessage>,
    index: usize,
    in_server: bool,
) -> Element<'static, ChannelsMessage> {
    let room_id_ref = room.room_id_ref();
    let room_id = room.room_id();

    let is_active = active_room_id.as_ref().is_some_and(|id| *id == room_id);

    let is_hovered = hovered_room_id.as_ref().is_some_and(|id| *id == room_id);

    let live = room.live();

    let notifications = live.notification_counts();
    let has_notifications = notifications.has_notifications();
    let user_in_call = room.call().own_user_device_is_in_call();

    let text_color = if is_hovered || is_active || has_notifications || user_in_call {
        theme.text.normal
    } else {
        theme.text.dim
    };

    let bg = if is_active {
        theme.solid_hover_bg.into()
    } else {
        theme.solid_bg.into()
    };

    let is_space = room.room_type().is_space();

    let expanded = !collapsed_categories.contains(&room_id);
    let is_active = active_room_id.as_ref().is_some_and(|id| *id == room_id);
    let is_invite = room.is_invite();

    let room_color = room.name_color();
    let mentions = if room.is_dm() {
        let total = notifications.total();
        if total > 0 { Some(total) } else { None }
    } else {
        notifications.highlights()
    };

    let has_call = room.has_call();
    let typing = live.typing_users();

    let name_row = w::row![
        if is_space {
            phosphor_icon(if expanded {
                phosphor_svgs::icon::caret_down::BOLD
            } else {
                phosphor_svgs::icon::caret_right::BOLD
            })
            .size(icon_size)
            .into()
        } else if in_server {
            room.render_simple_icon(icon_size, theme, structure, bg)
        } else {
            room.render_icon_maybe_with_presence(icon_size, theme, structure, bg)
        },
        w::row![
            room.render_name_decorated(structure.font_size, name_decoration, text_color),
            (room.is_dm() && has_call).then(|| {
                phosphor_icon(SPEAKER_ICON)
                    .size(structure.sidebar.channel_icon_height)
                    .color(theme.colors.success)
            }),
        ]
        .spacing(structure.small_gap)
        .width(Fill),
        (show_typing_indicators && !has_call && !typing.is_empty()).then(|| {
            w::row![
                render_row_of_icons(&typing, bg, icon_size * 0.7, structure),
                typing_indicator(
                    theme.text.dim,
                    theme.text.normal,
                    1.15,
                    structure.font_size * 0.5
                )
            ]
            .align_y(Alignment::Center)
        }),
        room.call_started_at().map(|start_time| {
            elapsed_time(start_time)
                .color(theme.colors.success)
                .size(structure.semi_small_font_size())
                .mode(elapsed_time::Mode::Hms)
                .font(MONO_FONT)
        }),
        room.call_connection().map(|con| {
            themed_tooltip_text(
                phosphor_icon(con.icon())
                    .size(structure.font_size)
                    .color(con.color(theme)),
                con.tooltip(),
                structure,
                theme,
            )
        }),
        is_invite.then(|| themed_tooltip_text(
            phosphor_icon(INVITE_ICON)
                .size(structure.font_size * 1.3)
                .color(room_color),
            "This is an invite",
            structure,
            theme,
        )),
        mentions.map(|mentions| render_mention_badge(mentions, theme, structure)),
    ]
    .spacing(structure.gap)
    .width(Fill)
    .align_y(Alignment::Center)
    .padding(padding::vertical(structure.small_gap * 0.75).horizontal(structure.small_gap));

    let area = w::mouse_area(
        animated_button(
            help_view
                .call(
                    HelpKey::Sidebar(SidebarHelpKey::Channel(index)),
                    "Channel",
                    name_row,
                )
                .radius(structure.inner_border_radius),
        )
        // A single click opens the room (clicking the already open room
        // does nothing); joining the call is a double click on a call
        // room, so opening a call room never joins it by accident
        .on_press_maybe(if !is_active || is_space {
            if is_space {
                Some(ChannelsMessage::ToggleCategory(room_id.clone()))
            } else {
                Some(ChannelsMessage::SetActiveRoom(room.clone()))
            }
        } else {
            None
        })
        .style(
            ButtonStyle::default()
                .both_backgrounds(is_active.then_some(theme.solid_hover_bg))
                .normal_border_on_hover(
                    border::width(structure.border_thickness)
                        .rounded(structure.inner_border_radius)
                        .color(if is_invite {
                            room_color.into()
                        } else if is_active {
                            theme.border.into()
                        } else {
                            Color::TRANSPARENT
                        }),
                    |border| border.color(if is_invite { room_color } else { theme.border }),
                )
                .both_text_colors(text_color),
        ),
    )
    .on_enter(ChannelsMessage::RoomHovered(room_id.clone()))
    .on_exit(ChannelsMessage::RoomUnhovered(room_id.clone()))
    .on_double_click(ChannelsMessage::JoinCall(room.clone()));

    let mut items = vec![
        help_view
            .call(
                HelpKey::Sidebar(SidebarHelpKey::Channel(index)),
                if room.is_dm() { "A dm" } else { "A channel" },
                area,
            )
            .radius(structure.inner_border_radius)
            .boxed(),
    ];

    if has_notifications && !room.is_dm() {
        items.push(
            w::container(
                w::container("")
                    .height(structure.small_gap)
                    .width(structure.small_gap / 2.0)
                    .style(move |_| ContainerStyle {
                        background: Some(theme.text.normal.into()),
                        border: border::rounded(structure.small_gap / 2.0),
                        ..Default::default()
                    }),
            )
            .width(structure.small_gap)
            .height(Fill)
            .center_y(Fill)
            .boxed(),
        );
    }

    let mut column = w::column![w::Stack::with_children(items)].spacing(structure.divider_width);

    if is_space && let Some(children) = room_store.get_children(room_id_ref) {
        let item_height = icon_size + 1.5 * structure.small_gap;
        if expanded {
            let length = children.len();

            let line_height = item_height * length as f32
                + structure.divider_width * length.saturating_sub(1) as f32;

            column = column.push_element(
                w::container(w::stack([
                    w::Column::with_children(children.iter().map(|room| {
                        w::row![
                            w::space().width(icon_size),
                            render_channel(
                                theme,
                                structure,
                                active_room_id,
                                hovered_room_id,
                                hovered_call_participant,
                                room,
                                room_store,
                                collapsed_categories,
                                name_decoration,
                                show_typing_indicators,
                                icon_size,
                                help_view,
                                usize::MAX,
                                in_server,
                            )
                        ]
                    }))
                    .spacing(structure.divider_width)
                    .boxed(),
                    w::container(
                        w::container("")
                            .width(structure.divider_width)
                            .height(line_height)
                            .style(move |_| ContainerStyle {
                                background: Some(theme.border.into()),
                                border: border::rounded(structure.divider_width / 2.0),
                                ..Default::default()
                            }),
                    )
                    .width(icon_size)
                    .center_x(icon_size)
                    .boxed(),
                ]))
                .padding(padding::left(structure.small_gap)),
            );
        } else if let Some(active_id) = active_room_id.as_ref()
            && let Some(active) = children
                .iter()
                .find(|room| room.room_id_ref() == active_id.as_ref())
        {
            column = column.push_element(
                w::container(w::stack![
                    w::row![
                        w::space().width(icon_size),
                        render_channel(
                            theme,
                            structure,
                            active_room_id,
                            hovered_room_id,
                            hovered_call_participant,
                            active,
                            room_store,
                            collapsed_categories,
                            name_decoration,
                            show_typing_indicators,
                            icon_size,
                            help_view,
                            usize::MAX,
                            in_server,
                        )
                    ],
                    w::container(
                        w::container("")
                            .width(structure.divider_width)
                            .height(icon_size)
                            .style(move |_| ContainerStyle {
                                background: Some(theme.border.into()),
                                border: border::rounded(structure.divider_width / 2.0),
                                ..Default::default()
                            }),
                    )
                    .width(icon_size)
                    .center_x(icon_size)
                ])
                .padding(padding::left(structure.small_gap)),
            );
        }

        column.boxed()
    } else {
        let own_join_step = room.call().join_progress();

        if !room.is_dm() && (room.has_call() || own_join_step.is_some()) {
            let speaking_ring_padding = 1.5 * structure.icon_gap_ratio * icon_size;
            let item_height = icon_size + speaking_ring_padding + structure.small_gap;

            let participants = room.call().call_participants();
            let own_listed = participants.iter().any(|p| p.is_own);

            let mut rows: Vec<Element<'static, ChannelsMessage>> =
                Vec::with_capacity(participants.len() + 1);

            let call_participants_icon_size = structure.sidebar.channel_icon_height;

            for p in participants {
                let is_hovered = hovered_call_participant
                    .as_ref()
                    .is_some_and(|(r, u)| r.as_ref() == room_id_ref && u == &p);

                if p.is_own
                    && let Some(step) = own_join_step
                {
                    rows.push(render_join_progress(
                        p,
                        step,
                        theme,
                        structure,
                        call_participants_icon_size,
                    ));
                } else {
                    rows.push(render_call_participant(
                        room.clone(),
                        p,
                        is_hovered,
                        theme,
                        structure,
                        call_participants_icon_size,
                        user_in_call,
                    ));
                }
            }

            if !own_listed
                && let Some(step) = own_join_step
                && let Some(member) = room.members_ref().get(room.own_user_id())
            {
                rows.push(render_join_progress(
                    room.call().own_pending_member(member),
                    step,
                    theme,
                    structure,
                    call_participants_icon_size,
                ));
            }

            let rows_count = rows.len();
            let line_height = item_height * rows_count as f32
                + structure.divider_width * rows_count.saturating_sub(1) as f32;

            column
                .push(
                    w::container(w::stack![
                        w::Column::with_children(rows)
                            .spacing(structure.divider_width)
                            .padding(padding::left(icon_size)),
                        w::container(
                            w::container("")
                                .width(structure.divider_width)
                                .height(line_height)
                                .style(move |_| ContainerStyle {
                                    background: Some(if user_in_call {
                                        theme.text.normal.into()
                                    } else {
                                        theme.border.into()
                                    }),
                                    border: border::rounded(structure.divider_width / 2.0),
                                    ..Default::default()
                                }),
                        )
                        .width(icon_size)
                        .center_x(icon_size)
                        .boxed(),
                    ])
                    .padding(padding::left(structure.small_gap))
                    .boxed(),
                )
                .boxed()
        } else {
            column.boxed()
        }
    }
}

/// Our own call entry while the join is not through yet showing where the
///  join currently is
///  Once the join went through and
/// the progress is None again, the regular rendering takes over.
fn render_join_progress(
    member: CallMember,
    step: CallJoinStep,
    theme: Theme,
    structure: Structure,
    icon_size: f32,
) -> Element<'static, ChannelsMessage> {
    w::container(
        w::row![
            // The same icon wrapper as the regular rows, so the avatar
            // lines up with everyone else's once the join went through
            render_icon_with_has_speaking_circle(&member, theme, structure, icon_size),
            // No volume yet, but its space is kept so the text does not
            // jump when the regular row with the indicator takes over
            Space::new().width(icon_size / 4.0),
            weighted_text(step.label(), Weight::Semibold)
                .size(structure.font_size)
                .color(iced::Color::from(theme.text.dim)),
        ]
        .spacing(structure.small_gap)
        .align_y(Alignment::Center)
        .width(Fill),
    )
    .padding(padding::vertical(structure.small_gap / 2.0).horizontal(structure.small_gap))
    .boxed()
}

#[allow(clippy::too_many_arguments)]
fn render_call_participant(
    room: DePlaceRoom,
    member: CallMember,
    is_hovered: bool,
    theme: Theme,
    structure: Structure,
    icon_size: f32,
    user_in_call: bool,
) -> Element<'static, ChannelsMessage> {
    let room_id = room.room_id().to_owned();
    let hover_room_id = room_id.clone();

    let mut view_row = vec![render_icon_with_has_speaking_circle(
        &member, theme, structure, icon_size,
    )];

    if user_in_call {
        view_row.push(
            themed_tooltip_text(
                volume_bar(
                    if member.is_muted() {
                        Arc::new(VolumeCell::default())
                    } else {
                        member.volume()
                    },
                    icon_size / 4.0,
                    icon_size,
                    volume_bar::Direction::Top,
                    // Color::from_rgb8(255, 0, 0),
                    // Color::from_rgb8(0, 255, 0),
                    member.name_color(),
                    member.name_color(),
                    if member.is_muted() {
                        theme.colors.error
                    } else {
                        theme.solid_bg
                    },
                    structure.smaller_border_radius,
                    theme.border,
                    structure.border_thickness,
                ),
                "The volume of the user",
                structure,
                theme,
            )
            .boxed(),
        );
    }

    view_row.push(member.render_name(structure.font_size).boxed());

    if user_in_call && member.is_muted() {
        view_row.push(
            themed_tooltip_text(
                phosphor_icon(MUTE_ICON)
                    .size(icon_size * 0.9)
                    .color(theme.colors.error)
                    .boxed(),
                "This member is muted",
                structure,
                theme,
            )
            .boxed(),
        );
    }

    // A broken microphone is not a mute, so the same icon gets its own
    // explanation.
    if user_in_call && member.microphone() == CallStreamState::Failed && !member.is_muted() {
        view_row.push(
            themed_tooltip_text(
                phosphor_icon(MUTE_ICON)
                    .size(icon_size * 0.9)
                    .color(theme.colors.error)
                    .boxed(),
                "This member's microphone is not connected",
                structure,
                theme,
            )
            .boxed(),
        );
    }

    if user_in_call && member.is_screensharing() {
        view_row.push(
            themed_tooltip_text(
                w::container(
                    weighted_text("LIVE", Weight::Semibold)
                        .color(theme.solid_bg)
                        .size(structure.font_size),
                )
                .padding(padding::horizontal(structure.small_gap / 2.0))
                .colored_rounded(theme.colors.error, structure.semi_small_border_radius())
                .boxed(),
                "This member is live",
                structure,
                theme,
            )
            .boxed(),
        );
    }

    // The menu adjusts their playback volume, so it opens on the same
    // member handle the sidebar renders
    let menu_member = member.clone();
    let is_own = menu_member.is_own;

    w::row![
        link(
            right_click(
                w::mouse_area(
                    w::container(
                        w::Row::with_children(view_row)
                            .spacing(structure.small_gap)
                            .align_y(Alignment::Center)
                            .width(Fill),
                    )
                    .padding(
                        padding::vertical(structure.small_gap / 2.0)
                            .horizontal(structure.small_gap),
                    )
                    .style(move |_| ContainerStyle {
                        background: is_hovered.then_some(theme.solid_hover_bg.into()),
                        border: Border {
                            color: if is_hovered {
                                theme.border.into()
                            } else {
                                Color::TRANSPARENT
                            },
                            width: structure.border_thickness,
                            radius: structure.inner_border_radius.into(),
                        },
                        ..Default::default()
                    }),
                )
                .on_enter(ChannelsMessage::CallParticipantHovered {
                    room_id: hover_room_id.clone(),
                    participant: member.clone(),
                })
                .on_exit(ChannelsMessage::CallParticipantUnhovered {
                    room_id: hover_room_id,
                    participant: member.clone(),
                }),
                move |position| {
                    ChannelsMessage::ParticipantMenu(ContextMenu {
                        position,
                        direction: iced::overlay::Position::default(),
                        kind: ContextMenuKind::call_participant(
                            room.clone(),
                            menu_member.clone(),
                            is_own,
                        ),
                    })
                },
            ),
            Color::TRANSPARENT,
        )
        .on_press(move |bounds| ChannelsMessage::open_profile(member.member.clone(), bounds))
    ]
    .boxed()
}
