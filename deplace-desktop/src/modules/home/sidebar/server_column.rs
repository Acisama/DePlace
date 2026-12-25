use std::collections::HashSet;

use deplace_core::{
    matrix_api::account_data::DePlaceAccountData,
    room::notifications::NotificationCounts,
    state::{ActiveServer, ActiveServerId},
};
use iced::{Alignment, widget::svg};
use macros::iced_cache;
use sweeten::widget::drag::DragEvent;

use super::pill::PillCanvas;
use crate::{
    common::*,
    components::{
        PushElement, animated_rotate,
        help_mode::SidebarHelpKey,
        profile::{OpenMediaOverlayExt, render_row_of_icons},
    },
    modules::home::{
        INVITE_ICON, SPEAKER_ICON,
        chat::render_member_numbers,
        overlay::{OverlayMediaType, RoomSearchParams},
    },
};

#[derive(Clone, Debug)]
pub enum ServerColumnMessage {
    ChangeActiveServer(ActiveServer),
    ChangeToDm(DePlaceRoom),
    ServerHovered(ActiveServerId),
    ServerHoverEnded(ActiveServerId),
    ServerDragged(DragEvent),
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
    OpenQuickselect,
    OpenSpaceSearch,
}

impl HelpOverMessage for ServerColumnMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        ServerColumnMessage::HelpHover(help)
    }
}

impl OpenMediaOverlayExt for ServerColumnMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        Self::OpenMediaOverlay(media)
    }
}

pub enum ServerColumnAction {
    SetActiveServer(ActiveServer),
    SetActiveDm(DePlaceRoom),
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
    OpenQuickselect,
    OpenRoomSearch(RoomSearchParams),
}

#[iced_cache(Clone)]
pub struct ServerColumn {
    state: AppState,

    room_store: Arc<RoomStore>,

    #[hash]
    hovered_server: Option<ActiveServerId>,

    active_room: Receiver<Option<DePlaceRoom>>,
    active_server: Receiver<ActiveServer>,
}

impl ExtraHash for ServerColumn {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        for room in self.room_store.home_rooms().iter() {
            room.hash_selective(state, false, true, true, true);
        }

        for server_id in self.room_store.servers().iter() {
            if let Some(room) = self.room_store.get_room_by_id(server_id) {
                room.hash_all(state);
            }
            for child in self.room_store.get_all_children(server_id) {
                child.hash_selective(state, false, true, true, true);
            }
        }
    }
}

impl ServerColumn {
    pub fn new(state: &AppState) -> Self {
        Self {
            room_store: state.room_store(),

            hovered_server: None,
            active_server: state.active_server(),

            active_room: state.active_room(),
            state: state.clone(),
        }
    }
}

impl IcedWidget<ServerColumnMessage, ServerColumnAction> for ServerColumn {
    fn update(&mut self, message: ServerColumnMessage) -> Option<ServerColumnAction> {
        match message {
            ServerColumnMessage::OpenSpaceSearch => Some(ServerColumnAction::OpenRoomSearch(
                RoomSearchParams::spaces(),
            )),
            ServerColumnMessage::OpenQuickselect => Some(ServerColumnAction::OpenQuickselect),
            ServerColumnMessage::OpenMediaOverlay(media) => {
                Some(ServerColumnAction::OpenMediaOverlay(media))
            }
            ServerColumnMessage::HelpHover(key) => Some(ServerColumnAction::HelpHover(key)),
            ServerColumnMessage::ChangeToDm(room) => Some(ServerColumnAction::SetActiveDm(room)),
            ServerColumnMessage::ChangeActiveServer(server) => {
                Some(ServerColumnAction::SetActiveServer(server))
            }
            ServerColumnMessage::ServerHovered(server) => {
                self.hovered_server = Some(server);
                None
            }
            ServerColumnMessage::ServerHoverEnded(server) => {
                if self.hovered_server == Some(server) {
                    self.hovered_server = None;
                }
                None
            }
            ServerColumnMessage::ServerDragged(drag) => {
                if let DragEvent::Dropped {
                    index,
                    target_index,
                } = drag
                {
                    let new_order = self.room_store.reorder_servers(index, target_index);
                    let client = self.state.client();
                    self.state
                        .tokio_rt()
                        .spawn(async move { new_order.set(&client).await });
                    None
                } else {
                    None
                }
            }
        }
    }

    fn view(&self) -> Element<'static, ServerColumnMessage> {
        let theme = theme();
        let structure = structure();

        let hovered_server = self.hovered_server.clone();

        let active_server = self.active_server.borrow().clone();

        let icon_handle = iced::advanced::svg::Handle::from_memory(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../assets/deplace_icon.svg"
        )));
        let icon_size = structure.server_column.icon_size;

        let help_view = HelpView::new(theme);

        let home_icon = w::container(pill(
            theme,
            structure,
            active_server.is_home(),
            hovered_server
                .as_ref()
                .map(|id| id.is_dms())
                .unwrap_or(false),
            false,
            help_view
                .call(
                    SidebarHelpKey::HomeIcon,
                    "Go to your direct messages",
                    w::mouse_area(svg(icon_handle).width(icon_size).height(icon_size))
                        .interaction(Interaction::Pointer)
                        .on_press(ServerColumnMessage::ChangeActiveServer(ActiveServer::Home))
                        .on_enter(ServerColumnMessage::ServerHovered(ActiveServerId::Dms))
                        .on_exit(ServerColumnMessage::ServerHoverEnded(ActiveServerId::Dms)),
                )
                .radius(icon_size / 2.0)
                .boxed(),
        ))
        .padding(padding::top(structure.small_gap * 1.5).left(structure.small_gap / 2.0));

        let dm_notification_pills: Vec<Element<'static, ServerColumnMessage>> = self
            .room_store
            .home_rooms()
            .iter()
            .filter_map(|room| {
                let id = room.room_id().to_owned();

                let live = room.live();

                let notifications = live.notification_counts();

                let has_call = room.has_call();

                let is_invite = room.is_invite();

                let num =
                    if notifications.highlight_count > 0 || notifications.notification_count > 0 {
                        Some(
                            notifications
                                .highlight_count
                                .max(notifications.notification_count),
                        )
                    } else {
                        None
                    };

                if num.is_none() && !has_call && !is_invite {
                    return None;
                }

                let mut badge = corner_badge(
                    help_view.call(
                        HelpKey::Sidebar(SidebarHelpKey::DmsWithNotifications),
                        "Direct messages with unread notifications or ongoing calls",
                        w::mouse_area(
                            animated_button(room.render_icon(icon_size))
                                .on_press(ServerColumnMessage::ChangeToDm(room.clone())),
                        )
                        .on_enter(ServerColumnMessage::ServerHovered(ActiveServerId::Server(
                            id.clone(),
                        )))
                        .on_exit(ServerColumnMessage::ServerHoverEnded(
                            ActiveServerId::Server(id.clone()),
                        )),
                    ),
                    0.4,
                    structure.icon_gap_ratio,
                    theme.solid_bg,
                );

                let own_user_in_call = room.call().own_user_is_in_call();
                if has_call {
                    badge = badge.tr(CornerContent::Icon {
                        svg_content: SPEAKER_ICON,
                        color: if own_user_in_call {
                            theme.solid_bg.into()
                        } else {
                            theme.text.normal.into()
                        },
                        background: if own_user_in_call {
                            theme.colors.success.into()
                        } else {
                            theme.colors.offline.into()
                        },
                    })
                }

                if let Some(notif) = num {
                    badge = badge.br(CornerContent::text(
                        notif.to_string(),
                        theme.solid_bg,
                        theme.accent,
                    ))
                }

                if is_invite {
                    badge = badge.bl(CornerContent::icon(
                        INVITE_ICON,
                        theme.solid_bg,
                        theme.accent,
                    ))
                }

                let hovered = hovered_server
                    .as_ref()
                    .map(|server_id| server_id.is_server(&id))
                    .unwrap_or(false);

                Some(pill(
                    theme,
                    structure,
                    self.active_room.borrow().as_ref().map(|r| r.room_id()) == Some(room.room_id()),
                    hovered,
                    num.is_some(),
                    badge,
                ))
            })
            .collect();

        let mut column = w::column![home_icon];

        if !dm_notification_pills.is_empty() {
            column = column.push_element(
                w::column(dm_notification_pills)
                    .spacing(structure.gap)
                    .padding(padding::top(structure.gap).left(structure.small_gap / 2.0)),
            );
        }

        let mut server_targets: Vec<f32> = Vec::new();
        let server_items: Vec<Element<'static, ServerColumnMessage>> = self
            .room_store
            .servers()
            .iter()
            .filter_map(|id| self.room_store.get_room_by_id(id))
            .enumerate()
            .map(|(index, room)| {
                let (target, element) = render_server_icon(
                    &room,
                    index,
                    theme,
                    structure,
                    &self.room_store,
                    &active_server,
                    &self.hovered_server,
                    &help_view,
                );
                server_targets.push(target);
                element
            })
            .collect();

        let servers = sweeten::widget::column(server_items)
            .on_drag(ServerColumnMessage::ServerDragged)
            .style(move |_| sweeten::widget::column::Style {
                ghost_background: theme.solid_hover_bg.into(),
                ghost_border: Border {
                    color: theme.border.into(),
                    width: structure.border_thickness,
                    radius: (structure.server_column.icon_size * 0.25).into(),
                },
                moved_item_overlay: Color::TRANSPARENT,
                scale: 1.0,
            })
            .spacing(structure.gap);

        let server_pills = w::column(server_targets.into_iter().map(|target| {
            Canvas::new(PillCanvas {
                target,
                width: structure.small_gap / 2.0,
                color: theme.text.normal.into(),
                radius: structure.small_gap / 4.0,
                animation_scale: structure.animation_scale,
            })
            .width(structure.small_gap / 2.0)
            .height(icon_size)
        }))
        .spacing(structure.gap);

        let servers_with_pills = Stack::new()
            .push(w::row![Space::new().width(structure.small_gap), servers].boxed())
            .push_under(server_pills.boxed())
            .boxed();

        let column = column
            .push_element(
                w::container(
                    w::container(EMPTY_WIDGET)
                        .width(icon_size)
                        .height(structure.divider_width)
                        .style(move |_| w::container::Style {
                            background: Some(theme.border.into()),
                            border: Border {
                                radius: (structure.small_gap / 2.0).into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                )
                .width(Fill)
                .align_x(Alignment::Center)
                .padding(padding::vertical(structure.gap)),
            )
            .push_element(
                w::container(servers_with_pills).padding(padding::left(structure.small_gap / 2.0)),
            )
            .push_element(
                w::container(
                    themed_tooltip_text_gap(
                        animated_button(phosphor_icon(phosphor_svgs::icon::plus_circle::FILL))
                            .style(
                                ButtonStyle::default()
                                    .text_colors(theme.text.dim, theme.solid_hover_bg)
                                    .backgrounds(
                                        Some(theme.solid_hover_bg.scale_alpha(0.75)),
                                        Some(theme.accent),
                                    )
                                    .both_borders(border::rounded(icon_size * 0.25)),
                            )
                            .padding(structure.small_gap)
                            .on_press(ServerColumnMessage::OpenSpaceSearch)
                            .center(icon_size),
                        "Add a server",
                        structure,
                        theme,
                        structure.small_gap * 1.5 - structure.border_thickness,
                    )
                    .position(w::tooltip::Position::Right),
                )
                .padding(padding::top(structure.gap))
                .center_x(Fill),
            )
            .push_element(Space::new().height(Fill))
            .push_element(
                w::container(EMPTY_WIDGET)
                    .height(structure.border_thickness)
                    .width(Fill)
                    .colored_rounded(theme.border, 0.0),
            )
            .push_element(
                w::container(
                    help_view
                        .call(
                            HelpKey::Sidebar(SidebarHelpKey::QuickselectButton),
                            "Quickselect button, press to open quickselect",
                            themed_tooltip_text(
                                animated_button(animated_rotate(
                                    phosphor_icon(phosphor_svgs::icon::compass::FILL)
                                        .size(structure.header.height - structure.small_gap * 2.0),
                                ))
                                .style(
                                    ButtonStyle::default()
                                        .standard_text_color(theme)
                                        .both_borders(border::rounded(
                                            structure.inner_border_radius,
                                        )),
                                )
                                .on_press(ServerColumnMessage::OpenQuickselect),
                                "Open quick select",
                                structure,
                                theme,
                            ),
                        )
                        .radius(structure.inner_border_radius),
                )
                .center_y(structure.header.height)
                .center_x(Fill),
            );

        help_view
            .call(
                HelpKey::Sidebar(SidebarHelpKey::ServerColumn),
                "The server column, switch between servers and direct messages here",
                floating_tile(theme, structure, column)
                    .width(structure.server_column_width())
                    .height(Fill), // .padding(Padding {
                                   //     top: structure.small_gap * 1.5,
                                   //     bottom: structure.small_gap / 2.0,
                                   //     left: structure.small_gap / 2.0,
                                   //     right: structure.small_gap / 2.0,
                                   // }),
            )
            .radius(structure.outer_border_radius)
            .boxed()
    }
}

#[allow(clippy::too_many_arguments)]
fn render_server_icon(
    room: &DePlaceRoom,
    index: usize,
    theme: Theme,
    structure: Structure,
    room_store: &RoomStore,
    active_server: &ActiveServer,
    hovered_server: &Option<ActiveServerId>,
    help_view: &HelpView<ServerColumnMessage>,
) -> (f32, Element<'static, ServerColumnMessage>) {
    let id = room.room_id().to_owned();
    let all_children = room_store.get_all_children(&id);

    let mut call_members = Vec::new();

    let mut online_members = HashSet::new();
    let mut offline_members = HashSet::new();

    let mut has_call = false;
    let mut own_user_in_call = false;
    let mut has_invite = false;

    let mut counts = NotificationCounts::default();

    for child in &all_children {
        let live = child.live();
        counts += live.notification_counts();

        if child.has_call() {
            let call = child.call();

            has_call = true;
            own_user_in_call |= call.own_user_is_in_call();
            call_members.push(call.call_participants());
        }

        if child.is_invite() {
            has_invite = true;
        }

        let members = child.members_ref();
        online_members.extend(members.online().iter().map(|m| m.user_id().to_owned()));
        offline_members.extend(members.offline().iter().map(|m| m.user_id().to_owned()));
    }

    let icon_size = structure.server_column.icon_size;

    let mut tooltip_content = vec![
        weighted_text(room.displayname(), iced::font::Weight::Bold)
            .size(structure.font_size)
            .boxed(),
    ];

    for members in call_members {
        tooltip_content.push(
            w::row![
                phosphor_icon(SPEAKER_ICON)
                    .size(structure.large_font_size)
                    .color(theme.text.dim),
                render_row_of_icons(
                    members.into_iter().collect::<Vec<_>>().as_ref(),
                    theme.solid_bg.into(),
                    structure.large_font_size,
                    structure
                )
            ]
            .spacing(structure.small_gap / 2.0)
            .align_y(Alignment::Center)
            .boxed(),
        );
    }

    tooltip_content.push(
        render_member_numbers(
            online_members.len(),
            offline_members.len(),
            theme,
            structure,
            help_view,
            false,
        )
        .boxed(),
    );

    let content = w::mouse_area(themed_tooltip_content(
        room.render_icon(icon_size),
        w::Column::with_children(tooltip_content).spacing(structure.small_gap / 2.0),
        structure,
        theme,
        w::tooltip::Position::Right,
        structure.small_gap * 1.5 - structure.border_thickness,
    ))
    .interaction(Interaction::Pointer)
    .on_release(ServerColumnMessage::ChangeActiveServer(
        ActiveServer::Server(Box::new(room.clone())),
    ))
    .on_enter(ServerColumnMessage::ServerHovered(ActiveServerId::Server(
        id.clone(),
    )))
    .on_exit(ServerColumnMessage::ServerHoverEnded(
        ActiveServerId::Server(id.clone()),
    ));

    let mut badge = corner_badge(content, 0.4, 0.15, theme.solid_bg);

    if let Some(highlights) = counts.highlights() {
        badge = badge.br(CornerContent::text(
            highlights.to_string(),
            theme.solid_bg,
            theme.accent,
        ))
    }

    if has_call {
        badge = badge.tr(CornerContent::Icon {
            svg_content: SPEAKER_ICON,
            color: if own_user_in_call {
                theme.solid_bg.into()
            } else {
                theme.text.normal.into()
            },
            background: if own_user_in_call {
                theme.colors.success.into()
            } else {
                theme.colors.offline.into()
            },
        })
    }

    if has_invite {
        badge = badge.bl(CornerContent::Icon {
            svg_content: INVITE_ICON,
            color: theme.solid_bg.into(),
            background: theme.accent.into(),
        });
    }

    let target = pill_target(
        structure,
        active_server.is_server(&id),
        hovered_server
            .as_ref()
            .map(|sid| sid.is_server(&id))
            .unwrap_or(false),
        counts.has_notifications(),
    );

    let content = help_view
        .call(
            SidebarHelpKey::Server(index),
            "A server, click on it to view it",
            badge,
        )
        .radius(icon_size * room.icon_border_radius_ratio())
        .boxed();

    (target, content)
}

fn pill_target(structure: Structure, active: bool, hovered: bool, has_messages: bool) -> f32 {
    if active {
        structure.server_column.icon_size
    } else if hovered {
        structure.server_column.icon_size / 2.0
    } else if has_messages {
        structure.server_column.icon_size / 4.0
    } else {
        0.0
    }
}

fn pill<M: 'static>(
    theme: Theme,
    structure: Structure,
    active: bool,
    hovered: bool,
    has_messages: bool,
    content: impl DePlaceWidget<M> + 'static,
) -> Element<'static, M> {
    let target = pill_target(structure, active, hovered, has_messages);

    // `content` must stay the base layer (first `.push`) so it drives the
    // Stack's size -- pushing the canvas first shrinks the whole pill down
    // to the canvas's tiny fixed size instead. `push_under` puts the canvas
    // behind content for both drawing and `Stack::update`'s topmost-first,
    // stop-on-capture traversal, so an ancestor that captures pointer events
    // before forwarding (e.g. an active help-mode target) still reaches
    // content first, same as `floating_tile` does for its background layer.
    Stack::new()
        .push(w::row![Space::new().width(structure.small_gap), content].boxed())
        .push_under(
            w::column![
                Canvas::new(PillCanvas {
                    target,
                    width: structure.small_gap / 2.0,
                    color: theme.text.normal.into(),
                    radius: structure.small_gap / 4.0,
                    animation_scale: structure.animation_scale,
                })
                .width(structure.small_gap / 2.0)
                .height(structure.server_column.icon_size)
            ]
            .boxed(),
        )
        .boxed()
}
