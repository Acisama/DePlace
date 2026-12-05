use deplace_core::member::room::RoomMembers;
use iced::{Alignment, Length, widget::svg};
use macros::iced_cache;

use crate::{
    common::*,
    components::{
        PushElement,
        bounds_button::bounds_button,
        help_mode::ChatSidebarHelpKey,
        profile::{MemberRenderExt, OpenMediaOverlayExt},
    },
    modules::home::{MIC_ICON, overlay::OverlayMediaType},
};

#[derive(Debug, Clone)]
pub enum MemberListMessage {
    None,
    MemberPressed { member: Member, bounds: Rectangle },
    MemberHovered(OwnedUserId),
    MemberUnhovered(OwnedUserId),
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
}

impl HelpOverMessage for MemberListMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        MemberListMessage::HelpHover(help)
    }
}

impl OpenMediaOverlayExt for MemberListMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        MemberListMessage::OpenMediaOverlay(media)
    }
}

pub enum MemberListAction {
    ShowProfile { member: Member, bounds: Rectangle },
    HelpHover(Option<HelpKey>),
    OpenMediaOverlay(OverlayMediaType),
}

#[iced_cache(Debug, Clone)]
pub struct MemberList {
    room: DePlaceRoom,

    #[hash]
    members: Arc<RoomMembers>,

    #[hash]
    hovered_member: Option<OwnedUserId>,

    #[hash]
    room_id: OwnedRoomId,
}

impl ExtraHash for MemberList {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.room.hash_selective(state, false, false, false, true);
    }
}

impl MemberList {
    pub fn new(room: &DePlaceRoom) -> Self {
        Self {
            room: room.clone(),

            members: room.members(),
            hovered_member: None,

            room_id: room.room_id().to_owned(),
        }
    }
}

impl IcedWidget<MemberListMessage, MemberListAction> for MemberList {
    fn update(&mut self, message: MemberListMessage) -> Option<MemberListAction> {
        match message {
            MemberListMessage::OpenMediaOverlay(media) => {
                Some(MemberListAction::OpenMediaOverlay(media))
            }
            MemberListMessage::HelpHover(help_key) => Some(MemberListAction::HelpHover(help_key)),
            MemberListMessage::None => None,
            MemberListMessage::MemberPressed { member, bounds } => {
                tracing::trace!(
                    "Member {:?} pressed at bounds {:?}",
                    member.user_id(),
                    bounds
                );
                Some(MemberListAction::ShowProfile { member, bounds })
            }
            MemberListMessage::MemberHovered(user_id) => {
                self.hovered_member = Some(user_id);
                None
            }
            MemberListMessage::MemberUnhovered(user_id) => {
                if self.hovered_member == Some(user_id) {
                    self.hovered_member = None;
                }
                None
            }
        }
    }

    fn view(&self) -> iced::Element<'static, MemberListMessage> {
        let theme = theme();
        let structure = structure();

        let online_members = self.members.online();
        let offline_members = self.members.offline();

        let mut column_children: Vec<Element<'static, MemberListMessage>> = Vec::new();
        let help_view = HelpView::new(theme);

        let icon_size = structure.sidebar.dm_icon_height;

        let expand_column =
            |text,
             members: Arc<Vec<Member>>,
             key,
             help,
             column: &mut Vec<Element<'static, MemberListMessage>>| {
                column.push(
                    help_view
                        .call(
                            key,
                            help,
                            w::column![
                                w::text(text).color(theme.text.dim),
                                Space::new().height(structure.small_gap / 4.0)
                            ]
                            .extend(members.iter().map(|member| {
                                let id = member.user_id().to_owned();
                                let is_hovered = self.hovered_member.as_ref() == Some(&id);

                                let bg_color = if is_hovered {
                                    theme.solid_hover_bg
                                } else {
                                    theme.solid_bg
                                };

                                let press_member = member.clone();

                                let enter_id = id.clone();
                                let leave_id = id.clone();

                                bounds_button(
                                    w::container(
                                        w::row![
                                            member.render_icon_with_presence(
                                                icon_size, theme, structure, bg_color,
                                            ),
                                            member.render_name(structure.font_size)
                                        ]
                                        .padding(
                                            padding::vertical(structure.small_gap * 0.75)
                                                .horizontal(structure.small_gap),
                                        )
                                        .width(Fill)
                                        .spacing(structure.gap)
                                        .align_y(Alignment::Center),
                                    )
                                    .style(move |_| {
                                        ContainerStyle {
                                            background: is_hovered
                                                .then_some(theme.solid_hover_bg.into()),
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
                                        }
                                    }),
                                )
                                .on_enter(move |_| {
                                    MemberListMessage::MemberHovered(enter_id.clone())
                                })
                                .on_exit(move |_| {
                                    MemberListMessage::MemberUnhovered(leave_id.clone())
                                })
                                .on_press(move |bounds| MemberListMessage::MemberPressed {
                                    member: press_member.clone(),
                                    bounds,
                                })
                                .boxed()
                            }))
                            .padding(structure.divider_width),
                        )
                        .radius(structure.inner_border_radius)
                        .boxed(),
                );
            };

        let mut row = render_member_numbers(
            online_members.len(),
            offline_members.len(),
            theme,
            structure,
            &help_view,
            true,
        );

        if self.room.has_call() {
            let length = self.room.call().users_in_call();

            row = row.push_element(themed_tooltip_text(
                help_view
                    .call(
                        ChatSidebarHelpKey::ActiveCallMemberCount,
                        "How many members are in an active call in this room",
                        w::row![
                            phosphor_icon(MIC_ICON)
                                .size(structure.semi_large_font_size() * 0.9)
                                .color(theme.colors.offline),
                            w::text(length)
                                .size(structure.semi_large_font_size())
                                .color(theme.colors.offline)
                        ]
                        .spacing(structure.small_gap)
                        .padding(padding::horizontal(structure.gap / 2.0))
                        .align_y(Alignment::Center),
                    )
                    .radius(structure.inner_border_radius),
                format!("{} active call members", length),
                structure,
                theme,
            ));
        }

        let header = w::container(row).width(Fill).center_x(Length::Fill);

        if !online_members.is_empty() {
            let length = online_members.len().to_string();

            expand_column(
                format!("Online — {}", length),
                online_members,
                ChatSidebarHelpKey::OnlineMembers,
                "List of online members in the current room",
                &mut column_children,
            );
        }

        let length = offline_members.len().to_string();

        if !offline_members.is_empty() {
            expand_column(
                format!("Offline — {}", length),
                offline_members,
                ChatSidebarHelpKey::OfflineMembers,
                "List of offline members in the current room",
                &mut column_children,
            );
        }

        w::column![header]
            .extend(column_children)
            .spacing(structure.gap)
            .width(Fill)
            .height(Fill)
            .padding(structure.gap)
            .boxed()
    }
}

pub fn render_member_numbers<T: Clone + HelpOverMessage + 'static>(
    online_members: usize,
    offline_members: usize,
    theme: Theme,
    structure: Structure,
    help_view: &HelpView<T>,
    big: bool,
) -> w::Row<Element<'static, T>> {
    let mut heading_children = Vec::new();

    let icon = move |text,
                     icon,
                     color,
                     key,
                     help,
                     description: String,
                     heading: &mut Vec<Element<'static, T>>| {
        heading.push(
            themed_tooltip_text(
                help_view
                    .call(
                        key,
                        help,
                        w::row![
                            svg(iced::advanced::svg::Handle::from_memory(icon))
                                .width(structure.semi_large_font_size() * 0.6)
                                .height(structure.semi_large_font_size() * 0.6)
                                .style(move |_, _| w::svg::Style { color: Some(color) }),
                            w::text(text)
                                .size(if big {
                                    structure.semi_large_font_size()
                                } else {
                                    structure.font_size
                                })
                                .color(color)
                        ]
                        .spacing(structure.small_gap)
                        .padding(padding::horizontal(structure.gap / 2.0))
                        .align_y(Alignment::Center),
                    )
                    .radius(structure.inner_border_radius),
                description.clone(),
                structure,
                theme,
            )
            .boxed(),
        );
    };

    if online_members > 0 {
        icon(
            online_members.to_string(),
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../assets/indicators/online.svg"
            ))
            .to_vec(),
            theme.colors.online.into(),
            HelpKey::ChatSidebar(ChatSidebarHelpKey::OnlineMemberCount),
            "How many online members are in the current room",
            format!("{} online in this room", online_members),
            &mut heading_children,
        );
    }

    icon(
        (offline_members + online_members).to_string(),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../assets/indicators/offline.svg"
        ))
        .to_vec(),
        theme.colors.offline.into(),
        HelpKey::ChatSidebar(ChatSidebarHelpKey::OfflineMemberCount),
        "How many offline members are in the current room",
        format!("{} total room members", offline_members),
        &mut heading_children,
    );

    w::Row::with_children(heading_children).align_y(Alignment::Center)
}
