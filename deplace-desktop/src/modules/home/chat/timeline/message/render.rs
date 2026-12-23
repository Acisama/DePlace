use chrono_tz::Tz;
use deplace_core::{
    Member,
    formatting::{format_message_long_date, format_message_short_date},
    settings::{DataSizeUnit, DateFormat, HourFormat},
    timeline::event::{
        message::{Message, reply::ReplyToDetails},
        rtc::RtcNotification,
    },
};
use iced::{
    Alignment, Background,
    Length::{self, Shrink},
    gradient::Linear,
    widget::{text::LineHeight, text_editor},
};
use matrix_sdk::ruma::events::rtc::notification::CallIntent;
use matrix_sdk_ui::timeline::TimelineDetails;
use phosphor_svgs::icon as icons;

use crate::{
    EMOJI_FONT, MONO_FONT,
    common::*,
    components::{
        PushElement, animated_number,
        bounds_button::bounds_button,
        help_mode::MessageHelpKey,
        profile::{render_row_of_icons, render_row_of_icons_with_ids},
    },
};

use super::{
    TimelineItemMessage,
    content::{render_message_content, render_reply_content},
};

#[allow(clippy::too_many_arguments)]
pub fn render_event_with_buttons(
    content: impl DePlaceWidget<TimelineItemMessage> + 'static,
    structure: Structure,
    theme: Theme,
    is_hovered: bool,
    is_focused: bool,
    connect_previous: bool,
    connect_next: bool,
    gap: f32,
) -> Element<'static, TimelineItemMessage> {
    let inner_container = w::container(content)
        .width(Fill)
        .style(move |_| ContainerStyle {
            border: border::rounded(structure.inner_border_radius)
                .width(structure.border_thickness)
                .color(if is_focused {
                    theme.colors.red
                } else if is_hovered {
                    theme.border
                } else {
                    DePlaceColor::TRANSPARENT
                }),
            background: is_hovered.then_some(theme.backdrop.scale_alpha(0.5).into()),
            ..Default::default()
        })
        .padding(structure.border_thickness)
        .boxed();

    w::container(
        bounds_button(inner_container)
            .on_enter(TimelineItemMessage::EventEnter)
            .on_exit(|_| TimelineItemMessage::EventExit),
    )
    .padding(
        padding::top(if !connect_previous { gap } else { 0.0 }).bottom(if !connect_next {
            gap
        } else {
            0.0
        }),
    )
    .boxed()
}

#[allow(clippy::too_many_arguments)]
pub fn render_message(
    message: &Message,
    extra_read_by: &[(Member, Arc<String>)],
    show_header: bool,
    replies_to: &Option<Arc<Vec<ReplyToDetails>>>,
    is_pinned: bool,
    is_marked: bool,
    timezone: Tz,
    hour_format: HourFormat,
    date_format: DateFormat,
    data_size_unit: DataSizeUnit,
    theme: Theme,
    structure: Structure,
    as_dummy: bool,
    help_state: HelpState<HelpKey>,
    index: usize,
    is_hovered: bool,
    media_is_hovered: bool,
    editing_content: Option<&'static text_editor::Content>,
) -> iced::Element<'static, TimelineItemMessage> {
    let pre_col_width = structure.small_gap * 1.5;
    let text_size = structure.chat.text_size;

    let timestamp = message.timestamp();

    let (text_content, other_content) = render_message_content(
        message.content(),
        theme,
        structure,
        message.is_local_echo(),
        message.contains_only_emojis(),
        message.sender(),
        message.identifier(),
        timestamp,
        message.is_edited(),
        media_is_hovered,
        data_size_unit,
        editing_content,
    );

    let mut column = w::Column::new();
    let help_view = HelpView::new_with_help_state(help_state, theme);

    if let Some(text_content) = text_content {
        column = column.push(help_view.call(
            HelpKey::Message {
                key: MessageHelpKey::TextContent,
                index,
            },
            "The text content of the message",
            w::container(text_content).width(Fill),
        ));
    }

    if let Some(other_content) = other_content {
        column = column.push(help_view.call(
            HelpKey::Message {
                key: MessageHelpKey::OtherContent,
                index,
            },
            "The other content of the message",
            w::container(other_content).width(Fill),
        ));
    }

    let highlight_color = if is_marked && !as_dummy {
        Some(theme.text.normal)
    } else if message.is_highlighted() {
        Some(theme.accent)
    } else if is_pinned {
        Some(theme.colors.pins)
    } else {
        None
    };

    let background = highlight_color.map(|c| {
        Background::Gradient(iced::Gradient::Linear(
            Linear::new(90.0)
                .add_stop(0.0, c.scale_alpha(0.2).into())
                .add_stop(1.0, DePlaceColor::TRANSPARENT.into()),
        ))
    });

    let (icon, name) = if show_header {
        {
            let size = structure.chat.icon_size;
            (
                Some(
                    help_view
                        .call(
                            HelpKey::Message {
                                key: MessageHelpKey::Icon,
                                index,
                            },
                            "The icon of the user who sent this message",
                            message.sender().render_icon(size),
                        )
                        .radius(size / 2.0)
                        .boxed(),
                ),
                Some(
                    w::row![
                        help_view.call(
                            HelpKey::Message {
                                key: MessageHelpKey::Name,
                                index,
                            },
                            "The name of the user who sent this message",
                            message.sender().render_name_with_overlay(text_size)
                        ),
                        help_view.call(
                            HelpKey::Message {
                                key: MessageHelpKey::Date,
                                index,
                            },
                            "The date and time this message was sent",
                            w::text(format_message_long_date(
                                timestamp,
                                timezone,
                                hour_format,
                                date_format,
                            ))
                            .line_height(LineHeight::Relative(1.0))
                            .size(structure.chat.small_text_size)
                            .color(theme.text.dim)
                            .align_y(Alignment::End)
                        )
                    ]
                    .spacing(structure.small_gap)
                    .padding(padding::bottom(structure.small_gap / 2.0))
                    .align_y(Alignment::End),
                ),
            )
        }
    } else {
        (None, None)
    };

    let small_icon_size = structure.chat.small_icon_size;
    let small_text_size = structure.chat.small_text_size;

    let pill_width = pre_col_width / 3.0;

    let replies = replies_to.as_ref().map(|replies| {
        w::Column::with_children(replies.iter().rev().enumerate().map(|(reply_index, repl)| {
            let (icon, name, color, content) = match repl.event() {
                TimelineDetails::Error(_) => (
                    unknown_icon(small_icon_size, small_icon_size / 2.0, theme),
                    render_unknown_name(small_text_size, theme),
                    theme.colors.error,
                    w::text("Failed to load reply")
                        .color(theme.colors.error)
                        .boxed(),
                ),
                TimelineDetails::Pending | TimelineDetails::Unavailable => (
                    loading_icon(small_icon_size, small_icon_size / 2.0, theme),
                    render_loading_name(small_text_size, theme),
                    theme.colors.offline,
                    w::text("Loading...").color(theme.colors.offline).boxed(),
                ),
                TimelineDetails::Ready(p) => {
                    let icon = p.sender().render_icon(small_icon_size);
                    let name = p.sender().render_name(small_text_size);
                    let color = p.sender().name_color();

                    let content =
                        render_reply_content(&p.content(), theme, structure, small_text_size);

                    (icon, name, color, content)
                }
            };

            help_view.call(
                HelpKey::Message {
                    key: MessageHelpKey::Reply(reply_index),
                    index,
                },
                "A message this message directly or indirectly replies to",
                animated_button(
                    w::row![
                        w::container(
                            w::container(Space::new())
                                .style(move |_| ContainerStyle {
                                    background: Some(color.into()),
                                    border: border::rounded(pill_width / 2.0),
                                    ..Default::default()
                                })
                                .width(pill_width)
                                .height(Fill)
                        )
                        .height(Fill)
                        .padding(padding::right(pill_width)),
                        w::column![
                            w::row![icon, w::text(" ").size(small_text_size), name]
                                .align_y(Alignment::Center),
                            content
                        ]
                    ]
                    .height(Shrink),
                )
                .on_press(TimelineItemMessage::MessageReplyPressed(repl.event_id()))
                .style(
                    ButtonStyle::default().normal_border_on_hover(
                        border::rounded(structure.semi_large_border_radius())
                            .width(structure.border_thickness),
                        |border| border.color(color),
                    ),
                )
                .padding(structure.small_gap / 2.0),
            )
        }))
        .padding(padding::top(pill_width))
    });

    let reactions = message.reactions().map(|reactions| {
        w::Row::with_children(reactions.iter().map(|(reaction, (has_own, reactors))| {
            let length = reactors.len();
            let (bg_color, border_color) = if *has_own {
                (theme.accent_blended().into(), theme.accent)
            } else {
                (theme.solid_bg.into(), theme.border)
            };

            let names: Vec<String> = reactors.iter().map(|m| m.displayname()).collect();

            let avatar_size = structure.chat.small_icon_size;

            let stack = render_row_of_icons(reactors, bg_color, avatar_size, structure);

            help_view
                .call(
                    HelpKey::Message {
                        key: MessageHelpKey::Reaction,
                        index,
                    },
                    "A reaction to the message",
                    themed_tooltip_content(
                        animated_button(
                            w::row![
                                w::text(reaction.to_string())
                                    .font(EMOJI_FONT)
                                    .size(text_size),
                                animated_number(length as i64).size(text_size).font(Font {
                                    weight: Weight::Bold,
                                    ..MONO_FONT
                                }),
                                stack
                            ]
                            .align_y(Alignment::Center)
                            .spacing(structure.small_gap / 2.0),
                        )
                        .style(
                            ButtonStyle::default()
                                .both_backgrounds(Some(bg_color))
                                .both_text_colors(theme.text.normal)
                                .both_borders(
                                    border::color(border_color)
                                        .width(structure.border_thickness)
                                        .rounded(structure.inner_border_radius),
                                ),
                        )
                        .padding(
                            padding::vertical(structure.small_gap / 2.0)
                                .left(structure.small_gap)
                                .right(structure.small_gap - structure.divider_width * 1.5),
                        )
                        .on_press(TimelineItemMessage::ToggleReaction {
                            reaction: reaction.clone(),
                            identifier: message.identifier(),
                        }),
                        w::row![
                            w::text(reaction.to_string())
                                .size(text_size * 3.0)
                                .font(EMOJI_FONT),
                            w::container("")
                                .width(structure.divider_width)
                                .height(Fill)
                                .style(move |_| ContainerStyle {
                                    background: Some(theme.border.into()),
                                    ..Default::default()
                                }),
                            w::text(format!("Reacted by {}", names.join(", ")))
                        ]
                        .padding(structure.small_gap)
                        .spacing(structure.small_gap)
                        .height(Shrink),
                        structure,
                        theme,
                        w::tooltip::Position::Bottom,
                        structure.small_gap,
                    ),
                )
                .radius(structure.inner_border_radius)
        }))
    });

    let pill = |color: Color| {
        w::container(
            w::container("")
                .width(pill_width)
                .height(Length::Fill)
                .style(move |_: &iced::Theme| ContainerStyle {
                    border: border::rounded(pill_width / 2.0),
                    background: Some(color.into()),
                    ..Default::default()
                }),
        )
        .width(pre_col_width)
        .height(Length::Fill)
        .padding(pill_width)
        .boxed()
    };

    let (read_by, read_by_ids): (Vec<_>, Vec<_>) = message
        .read_by()
        .iter()
        .chain(extra_read_by)
        .map(|(member, id)| (member.clone(), id.clone()))
        .unzip();

    let content =
        w::container(
            w::row![
                highlight_color
                    .map(|color| pill(color.into()))
                    .unwrap_or(Space::new().width(pre_col_width).boxed()),
                w::column![
                    w::row![
                        Space::new().width(
                            structure.chat_col_width() - pre_col_width - structure.small_gap / 2.0
                        ),
                        replies
                    ]
                    .padding(padding::bottom(if replies_to.is_some() {
                        structure.small_gap
                    } else {
                        0.0
                    })),
                    w::row![
                        w::column![
                            Space::new().height(structure.divider_width),
                            icon.or_else(|| is_hovered.then(|| w::text(
                                format_message_short_date(timestamp, timezone, hour_format)
                            )
                            .color(theme.text.dim)
                            .size(structure.chat.small_text_size)
                            .width(structure.chat.icon_size)
                            .center()
                            .boxed()))
                                .unwrap_or(Space::new().width(structure.chat.icon_size).boxed()),
                            Space::new().height(structure.divider_width),
                        ],
                        Space::new().width(pre_col_width),
                        w::column![name, column, reactions].padding(padding::bottom(if as_dummy {
                            structure.small_gap / 2.0
                        } else {
                            0.0
                        }))
                    ]
                ],
                w::container(
                    animated_button(render_row_of_icons_with_ids(
                        &read_by,
                        Color::TRANSPARENT,
                        structure.chat.small_icon_size,
                        structure,
                        Some(&read_by_ids),
                    ))
                    .style(
                        ButtonStyle::default()
                            .hovered_background(Some(theme.solid_hover_bg))
                            .both_borders(border::rounded(structure.inner_border_radius))
                    )
                    .always_hoverable(true)
                )
                .padding(padding::right(structure.small_gap)),
                is_pinned.then(|| pill(theme.colors.pins.into())),
            ]
            .height(Length::Shrink)
            .align_y(Alignment::End),
        )
        .style(move |_| ContainerStyle {
            background,
            border: border::rounded(if !as_dummy {
                structure.semi_large_border_radius() + structure.border_thickness
            } else {
                0.0
            }),
            ..Default::default()
        })
        .width(Fill);

    help_view
        .call(
            HelpKey::Message {
                key: MessageHelpKey::Message,
                index,
            },
            "A message sent in the current room",
            if as_dummy {
                w::container(themed_scrollable(content, theme, structure))
                    .height(Length::Shrink.max(structure.chat.max_media_height))
                    .boxed()
            } else {
                content.boxed()
            },
        )
        .radius(structure.inner_border_radius)
        .boxed()
}

pub fn render_rtc_notification(
    notification: &RtcNotification,
    theme: Theme,
    structure: Structure,
    timezone: Tz,
    hour_format: HourFormat,
) -> Element<'static, TimelineItemMessage> {
    let call_is_ongoing = notification.call_is_ongoing();

    let text = match (notification.call_intent(), notification.declined_by_user()) {
        (None, true) => "You declined a call",
        (None, false) => {
            if call_is_ongoing {
                "Call started"
            } else {
                "Call ended"
            }
        }
        (Some(CallIntent::Video), true) => "You declined a video call",
        (Some(CallIntent::Video), false) => {
            if call_is_ongoing {
                "Video call started"
            } else {
                "Video call ended"
            }
        }
        (Some(_), true) => "You declined an audio call",
        (Some(_), false) => {
            if call_is_ongoing {
                "Audio call started"
            } else {
                "Audio call ended"
            }
        }
    };

    let user_joined = notification.user_is_in_call();

    let icon_color = if call_is_ongoing && user_joined {
        theme.colors.success
    } else {
        theme.text.dim
    };

    let icon_size = structure.chat.small_icon_size;
    let icon = if notification.declined_by_user() && !user_joined {
        phosphor_icon(icons::phone_x::FILL)
            .size(icon_size)
            .color(icon_color)
    } else {
        phosphor_icon(icons::phone::FILL)
            .size(icon_size)
            .color(icon_color)
    };

    let mut row = w::row![icon, w::text(text)]
        .spacing(structure.small_gap)
        .align_y(Alignment::Center);

    if let Some(call_started) = notification.call_started()
        && call_is_ongoing
    {
        row = row.push_element(
            w::container(w::row![
                w::text("(").size(structure.chat.small_text_size),
                elapsed_time(*call_started)
                    .size(structure.chat.small_text_size)
                    .font(MONO_FONT),
                w::text(")").size(structure.chat.small_text_size)
            ])
            .style(move |_| ContainerStyle {
                background: Some(theme.text.dim.into()),
                text_color: Some(theme.solid_bg.into()),
                border: border::rounded(structure.semi_large_border_radius()),
                ..Default::default()
            })
            .padding(one_and_half_padding(structure.small_gap / 2.0)),
        );
    }

    if let Some(members) = notification.active_members() {
        row = row.push_element(
            w::row![
                w::text("Currently in call: ")
                    .size(structure.chat.small_text_size)
                    .color(theme.text.dim),
                render_row_of_icons(members, theme.solid_bg.into(), icon_size, structure,)
            ]
            .align_y(Alignment::Center),
        );
    }

    row = row.push_element(Space::new().width(Fill));

    if call_is_ongoing && !user_joined && !notification.declined_by_user() {
        row = row.push_element(
            animated_button("Join call")
                .padding(structure.small_gap)
                .style(ButtonStyle::from_color(
                    theme.colors.success,
                    structure.inner_border_radius,
                    theme,
                    structure,
                ))
                .on_press(TimelineItemMessage::JoinCall),
        );
    }

    row = row.push_element(
        w::text(format_message_short_date(
            notification.timestamp(),
            timezone,
            hour_format,
        ))
        .size(structure.chat.text_size)
        .color(theme.text.dim),
    );

    w::container(
        w::container(row)
            .style(move |_| ContainerStyle {
                background: Some(theme.solid_bg.into()),
                text_color: Some(theme.text.normal.into()),
                border: Border {
                    color: theme.border.into(),
                    width: structure.border_thickness,
                    radius: structure.inner_border_radius.into(),
                },
                ..Default::default()
            })
            .width(Fill)
            .padding(structure.small_gap),
    )
    .padding(padding::vertical(structure.small_gap / 2.0).horizontal(structure.gap * 6.0))
    .boxed()
}

pub fn render_timeline_start(
    theme: Theme,
    structure: Structure,
    room: &DePlaceRoom,
) -> iced::Element<'static, TimelineItemMessage> {
    let icon_size = structure.chat.icon_size * 2.0;
    let (icon, name, text) = if let Some(member) = room.other_dm_member() {
        let name = member.displayname();
        (
            member.render_icon(icon_size),
            name.clone(),
            format!("This is the start of your chat with {name}"),
        )
    } else {
        let name = room.displayname();
        (
            room.render_icon(icon_size),
            name.clone(),
            format!("This is the start of the #{name} room"),
        )
    };

    w::stack![
        w::container(EMPTY_WIDGET)
            .height(icon_size * 7.0)
            .width(Fill),
        w::column![
            Space::new().height(Fill),
            w::column![
                icon,
                weighted_text(name, Weight::ExtraBold)
                    .size(structure.chat.text_size * 2.0)
                    .color(theme.text.normal)
            ]
            .spacing(structure.small_gap),
            w::text(text)
                .size(structure.chat.text_size)
                .color(theme.text.normal)
        ]
        .spacing(structure.gap)
    ]
    .boxed()
}
