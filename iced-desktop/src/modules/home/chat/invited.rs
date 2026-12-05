use iced::Alignment;

use crate::{common::*, components::copy_button};

use super::ChatMessage;

pub fn render_room_chat_invited(
    room: DePlaceRoom,
    invited_by: Option<Member>,
    theme: Theme,
    structure: Structure,
) -> Element<'static, ChatMessage> {
    let is_dm = room.is_dm();
    let text = format!(
        "Do you want to {} {}?",
        if is_dm { "start a chat with" } else { "join" },
        room.get_input_placeholder()
    );

    let id = room.room_id().to_string();

    w::container(
        w::column![
            w::text(text)
                .size(structure.large_font_size)
                .color(theme.text.normal),
            w::container(
                w::row![
                    room.render_icon(structure.chat.icon_size * 1.5),
                    w::column![
                        w::container(room.render_name(structure.large_font_size))
                            .height(Fill)
                            .align_left(Shrink)
                            .align_y(Alignment::Center),
                        w::container(copy_button(
                            id.clone(),
                            id,
                            theme.text.dim,
                            theme.text.normal,
                            structure.large_font_size
                        ))
                        .height(Fill)
                        .align_left(Shrink)
                        .align_y(Alignment::Center)
                    ]
                ]
                .spacing(structure.small_gap)
                .padding(structure.small_gap)
                .height(Shrink)
            )
            .colored_rounded_with_border(
                theme.solid_bg,
                structure.inner_border_radius,
                structure.border_thickness,
                theme.border,
            ),
            invited_by.map(|invitor| {
                let text = if is_dm {
                    w::rich_text![invitor.name_span(), w::span(" wants to chat"),]
                } else {
                    w::rich_text![w::span("Invited by "), invitor.name_span()]
                };

                let id = invitor.user_id().to_string();

                w::column![
                    text.size(structure.large_font_size)
                        .color(theme.text.normal),
                    copy_button(
                        id.clone(),
                        id,
                        theme.text.dim,
                        theme.text.normal,
                        structure.large_font_size
                    )
                ]
                .spacing(structure.small_gap / 2.0)
                .align_x(Alignment::Center)
            }),
            Space::new().height(structure.chat.icon_size * 2.0),
            w::row![
                animated_button(
                    w::text("Accept")
                        .width(Fill)
                        .size(structure.large_font_size)
                        .center()
                )
                .style(move |hovered| ButtonStyle {
                    background: if hovered {
                        Some(theme.colors.success.into())
                    } else {
                        Some(theme.success_blended().into())
                    },
                    text_color: if hovered {
                        theme.solid_bg.into()
                    } else {
                        theme.colors.success.into()
                    },
                    border: Border {
                        color: theme.colors.success.into(),
                        width: structure.border_thickness,
                        radius: structure.inner_border_radius.into()
                    },
                    ..Default::default()
                })
                .width(Fill)
                .padding(one_and_half_padding(structure.small_gap))
                .on_press(ChatMessage::AcceptInvite),
                animated_button(
                    w::text("Decline")
                        .width(Fill)
                        .size(structure.large_font_size)
                        .center()
                )
                .style(move |hovered| ButtonStyle {
                    background: if hovered {
                        Some(theme.colors.error.into())
                    } else {
                        Some(theme.error_blended().into())
                    },
                    text_color: if hovered {
                        theme.solid_bg.into()
                    } else {
                        theme.colors.error.into()
                    },
                    border: Border {
                        color: theme.colors.error.into(),
                        width: structure.border_thickness,
                        radius: structure.inner_border_radius.into()
                    },
                    ..Default::default()
                })
                .width(Fill)
                .padding(one_and_half_padding(structure.small_gap))
                .on_press(ChatMessage::DeclineInvite)
            ]
            .spacing(structure.gap)
            .width(structure.chat.max_media_width)
        ]
        .spacing(structure.gap)
        .align_x(Alignment::Center),
    )
    .width(Fill)
    .height(Fill)
    .center(Fill)
    .boxed()
}
