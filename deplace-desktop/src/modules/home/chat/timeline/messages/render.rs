use std::time::SystemTime;

use chrono_tz::Tz;
use deplace_core::{
    formatting::{format_bytes, format_message_long_date, format_message_short_date},
    rich_text::FormattedBody,
    settings::HourFormat,
};
use iced::{
    Alignment, Background,
    Length::{self, Shrink},
    border::Radius,
    gradient::Linear,
    never,
    widget::{
        span,
        text::{LineHeight, Rich},
        text_editor,
    },
};
use matrix_sdk::ruma::{
    events::{
        room::{guest_access::GuestAccess, history_visibility::HistoryVisibility},
        rtc::notification::CallIntent,
    },
    room::JoinRule,
};
use matrix_sdk_ui::timeline::{MembershipChange, TimelineDetails, TimelineEventItemId};
use phosphor_svgs::icon as icons;

use crate::{
    EMOJI_FONT, MONO_FONT,
    common::*,
    components::{
        PushElement, animated_number,
        bounds_button::bounds_button,
        collapsible,
        help_mode::MessageHelpKey,
        link::link,
        profile::{render_row_of_icons, render_row_of_icons_with_ids},
        render_media::render_thumbnail,
        render_media_label,
        video_controls::video_controls,
    },
    modules::home::overlay::OverlayMediaType,
};

use super::{
    ImageMessage, MessageContent, MessageEvent, ReplyContent, RtcNotification, SystemEvent,
    SystemMessage, TimelineItemMessage, VideoMessage, formatted_body::FormattedBodyView,
};

#[allow(clippy::too_many_arguments)]
pub fn render_event(
    content: impl DePlaceWidget<TimelineItemMessage> + 'static,
    structure: Structure,
    theme: Theme,
    is_hovered: bool,
    is_focused: bool,
    previous_is_event: bool,
    connect_previous: bool,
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
    .padding(padding::top(if previous_is_event && !connect_previous {
        gap
    } else {
        0.0
    }))
    .boxed()
}

impl MessageEvent {
    #[allow(clippy::too_many_arguments)]
    pub fn view(
        &self,
        room_id: OwnedRoomId,
        theme: Theme,
        structure: Structure,
        as_dummy: bool,
        help_state: HelpState<HelpKey>,
        index: usize,
        is_hovered: bool,
    ) -> iced::Element<'static, TimelineItemMessage> {
        let pre_col_width = structure.small_gap * 1.5;
        let text_size = structure.chat.text_size;

        // Stable per-member id so a read receipt's avatar slides to this
        // message from wherever it was last drawn instead of popping in,
        // when it advances here from an older message.
        let read_by_ids: Vec<String> = self
            .read_by
            .iter()
            .map(|member| format!("read-by:{room_id}:{}", member.user_id()))
            .collect();

        let show_header = as_dummy || !self.connects_previous;

        let (text_content, other_content) = self.content.view(
            theme,
            structure,
            self.is_local_echo(),
            self.contains_only_emojis,
            &self.profile_store,
            &self.sender,
            &room_id,
            &self.event_id,
            self.identifier.clone(),
            self.timestamp,
            self.is_edited,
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

        let highlight_color = if self.is_replying_to || self.is_editing && !as_dummy {
            Some(theme.text.normal)
        } else if self.is_highlighted {
            Some(theme.accent)
        } else if self.is_pinned {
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

        let timezone = *self.timezone.borrow();
        let hour_format = *self.hour_format.borrow();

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
                                self.sender.render_icon(size),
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
                                self.sender.render_name_with_overlay(text_size)
                            ),
                            help_view.call(
                                HelpKey::Message {
                                    key: MessageHelpKey::Date,
                                    index,
                                },
                                "The date and time this message was sent",
                                w::text(format_message_long_date(
                                    self.timestamp,
                                    timezone,
                                    hour_format,
                                    *self.date_format.borrow(),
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

        let replies = w::Column::with_children(self.in_reply_to.iter().rev().enumerate().map(
            |(reply_index, repl)| {
                let (icon, name, color, content) = match &repl.event {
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
                        let icon = p.sender.render_icon(small_icon_size);
                        let name = p.sender.render_name(small_text_size);
                        let color = p.sender.name_color();

                        let content = p.content.view(theme, small_text_size);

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
                    .on_press(TimelineItemMessage::MessageReplyPressed(
                        repl.event_id.clone(),
                    ))
                    .style(
                        ButtonStyle::default().normal_border_on_hover(
                            border::rounded(structure.semi_large_border_radius())
                                .width(structure.border_thickness),
                            |border| border.color(color),
                        ),
                    )
                    .padding(structure.small_gap / 2.0),
                )
            },
        ))
        .padding(padding::top(pill_width));

        let reactions = self.reactions.as_ref().map(|reactions| {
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
                                    w::text(reaction.clone()).font(EMOJI_FONT).size(text_size),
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
                            .on_press(
                                self.event_id
                                    .as_ref()
                                    .map(|id| TimelineItemMessage::ToggleReaction {
                                        reaction: reaction.clone(),
                                        event_id: id.clone(),
                                    })
                                    .unwrap_or(TimelineItemMessage::None),
                            ),
                            w::row![
                                w::text(reaction.clone())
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

        let content = w::container(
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
                    .padding(padding::bottom(
                        if !self.in_reply_to.is_empty() {
                            structure.small_gap
                        } else {
                            0.0
                        }
                    )),
                    w::row![
                        w::column![
                            Space::new().height(structure.divider_width),
                            icon.or_else(|| is_hovered.then(|| w::text(
                                format_message_short_date(self.timestamp, timezone, hour_format)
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
                        &self.read_by,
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
                self.is_pinned.then(|| pill(theme.colors.pins.into())),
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
}

impl MessageContent {
    #[allow(clippy::too_many_arguments)]
    fn view(
        &self,
        theme: Theme,
        structure: Structure,
        is_local_echo: bool,
        contains_only_emojis: bool,
        profile_store: &ProfileStore,
        sender: &Member,
        room_id: &OwnedRoomId,
        event_id: &Option<OwnedEventId>,
        identifier: TimelineEventItemId,
        timestamp: SystemTime,
        is_edited: bool,
    ) -> (
        Option<Element<'static, TimelineItemMessage>>,
        Option<Element<'static, TimelineItemMessage>>,
    ) {
        let mut text_size = structure.chat.text_size;

        if contains_only_emojis {
            text_size *= 1.5;
        }

        let render_text_color =
            |text: String, color: Color| w::text(text).size(text_size).color(color);
        let render_warning_text = |text: &'static str| {
            (
                Some(render_text_color(text.to_string(), theme.colors.warning.into()).boxed()),
                None,
            )
        };
        let itallic_text = |text: String, color: Color| {
            (
                Some(
                    w::rich_text![
                        w::span(text)
                            .font(Font {
                                style: iced::font::Style::Italic,
                                ..UI_FONT
                            })
                            .color(color)
                    ]
                    .on_link_click(never)
                    .boxed(),
                ),
                None,
            )
        };

        let render_body = |formatted_body: &Option<FormattedBody>| {
            formatted_body.as_ref().map(|f| {
                f.view(
                    theme,
                    structure,
                    text_size,
                    is_local_echo,
                    profile_store,
                    is_edited,
                    room_id,
                )
            })
        };

        match &self {
            MessageContent::Audio => render_warning_text("Audio messages are not yet implemented"),
            MessageContent::Emote { formatted_body, .. } => (render_body(formatted_body), None),
            MessageContent::Empty => itallic_text("Empty".to_string(), theme.text.dim.into()),
            MessageContent::File {
                formatted_caption,
                info,
                filename,
                source,
                data_size_unit,
                ..
            } => {
                let source = source.clone();
                let filename = filename.clone();
                (
                    render_body(formatted_caption),
                    Some(
                        w::container(
                            w::row![
                                phosphor_icon(phosphor_svgs::icon::file::FILL)
                                    .size(structure.chat.icon_size),
                                w::column![
                                    link(
                                        w::text(filename.clone()).color(theme.accent),
                                        theme.accent.into()
                                    )
                                    .on_press(move |_| {
                                        TimelineItemMessage::DownloadFile {
                                            source: source.clone(),
                                            file_name: filename.clone(),
                                        }
                                    }),
                                    info.as_ref().and_then(|i| i.size).map(|s| {
                                        w::text(format_bytes(s.into(), *data_size_unit.borrow()))
                                            .size(structure.chat.small_text_size)
                                            .color(theme.text.dim)
                                    })
                                ]
                                .spacing(structure.small_gap / 4.0),
                            ]
                            .spacing(structure.small_gap / 2.0),
                        )
                        .padding(structure.small_gap)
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
                        .boxed(),
                    ),
                )
            }
            MessageContent::Image {
                message,
                is_hovered,
            } => {
                let stack = w::stack![
                    w::lazy(message.clone(), move |image| {
                        image.image_view(theme, structure)
                    }),
                    w::container(
                        collapsible(
                            w::container(render_media_label(
                                message.image.filename().to_string(),
                                message.image.size(),
                                *message.data_size_unit.borrow(),
                                text_size,
                            ))
                            .style(move |_| ContainerStyle {
                                background: Some(theme.solid_bg.into()),
                                border: Border {
                                    color: theme.border.into(),
                                    width: structure.border_thickness,
                                    radius: ((structure.smaller_border_radius
                                        + structure.inner_border_radius)
                                        / 2.0)
                                        .into(),
                                },
                                ..Default::default()
                            })
                            .padding(
                                padding::vertical(structure.small_gap / 2.0)
                                    .horizontal(structure.small_gap),
                            ),
                            *is_hovered
                        )
                        .axis(collapsible::Axis::Horizontal)
                    )
                    .height(message.image.dimensions().1)
                    .padding(structure.small_gap / 2.0)
                    .align_y(Alignment::End)
                ];

                let open_media = TimelineItemMessage::OpenMediaOverlay(OverlayMediaType::image(
                    Arc::new(message.clone()),
                    sender.clone(),
                    timestamp,
                    identifier.clone(),
                ));

                (
                    render_body(&message.formatted_caption),
                    Some(
                        w::mouse_area(stack)
                            .on_enter(TimelineItemMessage::MediaMouseEnter)
                            .on_exit(TimelineItemMessage::MediaMouseLeave)
                            .interaction(Interaction::Pointer)
                            .on_press(open_media)
                            .boxed(),
                    ),
                )
            }
            MessageContent::LiveLocation => {
                render_warning_text("Live location messages are not yet implemented")
            }
            MessageContent::Location => {
                render_warning_text("Location messages are not yet implemented")
            }
            MessageContent::Notice { .. } => {
                render_warning_text("Notice messages are not yet implemented")
            }
            MessageContent::Other { event_type } => itallic_text(
                format!("Message of type: {}", event_type),
                theme.text.dim.into(),
            ),
            MessageContent::ServerNotice { .. } => {
                render_warning_text("Server notice messages are not yet implemented")
            }
            MessageContent::Poll => render_warning_text("Poll messages are not yet implemented"),
            MessageContent::Redacted => (
                Some(
                    w::rich_text![
                        w::span("Redacted")
                            .font(Font {
                                style: iced::font::Style::Italic,
                                ..UI_FONT
                            })
                            .color(theme.text.dim)
                            .size(text_size)
                    ]
                    .on_link_click(never)
                    .boxed(),
                ),
                None,
            ),
            MessageContent::Sticker => {
                render_warning_text("Sticker messages are not yet implemented")
            }
            MessageContent::Text { formatted_body, .. } => {
                let is_editing = event_id
                    .as_ref()
                    .is_some_and(|id| editing_event_id(room_id).as_ref() == Some(id));

                if is_editing {
                    match render_edit_box(structure, theme, room_id) {
                        Some(edit_box) => (Some(edit_box), None),
                        None => (render_body(formatted_body), None),
                    }
                } else {
                    (render_body(formatted_body), None)
                }
            }
            MessageContent::UnableToDecrypt => itallic_text(
                "Unable to decrypt message".to_string(),
                theme.colors.warning.into(),
            ),
            MessageContent::VerificationRequest { formatted_body, .. } => {
                (render_body(formatted_body), None)
            }
            MessageContent::Video {
                message,
                is_hovered,
            } => {
                let stack = w::stack![
                    w::lazy(message.clone(), move |video| {
                        video.video_view(
                            theme,
                            structure,
                            TimelineItemMessage::OpenMediaOverlay(OverlayMediaType::video(
                                Arc::new(video.clone()),
                            )),
                        )
                    }),
                    w::container(
                        collapsible(
                            w::container(render_media_label(
                                message.video.filename().to_string(),
                                message.video.size(),
                                *message.data_size_unit.borrow(),
                                structure.font_size,
                            ))
                            .style(move |_| ContainerStyle {
                                background: Some(theme.solid_bg.into()),
                                border: Border {
                                    color: theme.border.into(),
                                    width: structure.border_thickness,
                                    radius: ((structure.smaller_border_radius
                                        + structure.inner_border_radius)
                                        / 2.0)
                                        .into(),
                                },
                                ..Default::default()
                            })
                            .padding(
                                padding::vertical(structure.small_gap / 2.0)
                                    .horizontal(structure.small_gap),
                            ),
                            *is_hovered
                        )
                        .axis(collapsible::Axis::Horizontal)
                    )
                    .height(message.video.dimensions().1)
                    .padding(structure.small_gap / 2.0)
                    .align_y(Alignment::Start)
                ];

                (
                    render_body(&message.formatted_caption),
                    Some(
                        w::mouse_area(stack)
                            .on_enter(TimelineItemMessage::MediaMouseEnter)
                            .on_exit(TimelineItemMessage::MediaMouseLeave)
                            .boxed(),
                    ),
                )
            }
        }
    }
}

fn render_edit_box(
    structure: Structure,
    theme: Theme,
    room_id: &OwnedRoomId,
) -> Option<Element<'static, TimelineItemMessage>> {
    // Safe the same way `ChatInput`'s own content pointer is: the only other place this
    // gets dereferenced mutably is `TimelineItem::update`, which never runs concurrently
    // with this view construction.
    let content: &'static text_editor::Content = unsafe { &*editing_content_ptr(room_id)? };

    Some(
        w::text_editor(content)
            .id(EDIT_INPUT_ID)
            .on_action(TimelineItemMessage::EditAction)
            .key_binding(|key| {
                if !key.is_focused {
                    return None;
                }

                if !key.modifiers.shift()
                    && matches!(
                        key.key,
                        iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter)
                    )
                {
                    return Some(text_editor::Binding::Custom(
                        TimelineItemMessage::SubmitEdit,
                    ));
                }

                if matches!(
                    key.key,
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
                ) {
                    return Some(text_editor::Binding::Custom(
                        TimelineItemMessage::SetIsEditing(false),
                    ));
                }

                text_editor::Binding::from_key_press(key)
            })
            .size(structure.chat.text_size)
            .padding(structure.small_gap)
            .wrapping(text::Wrapping::WordOrGlyph)
            .style(move |_, status| text_editor::Style {
                background: theme.solid_bg.into(),
                border: Border {
                    color: if status.active() {
                        theme.accent.into()
                    } else {
                        theme.border.into()
                    },
                    width: 1.0,
                    radius: structure.inner_border_radius.into(),
                },
                placeholder: theme.text.muted.into(),
                selection: theme.accent.into(),
                value: theme.text.normal.into(),
            })
            .boxed(),
    )
}

impl ImageMessage {
    fn image_view(
        &self,
        theme: Theme,
        structure: Structure,
    ) -> Element<'static, TimelineItemMessage> {
        let (width, height) = self.image.dimensions();

        w::container(
            render_thumbnail(self.thumbnail.clone(), true)
                .width(width)
                .height(height)
                .radius(structure.inner_border_radius)
                .fallback(blur_fallback(self.blur_preview.clone(), theme)),
        )
        .width(width)
        .height(height)
        .padding(structure.border_thickness)
        .style(move |_| ContainerStyle {
            border: Border {
                color: theme.border.into(),
                width: structure.border_thickness,
                radius: structure.inner_border_radius.into(),
            },
            ..Default::default()
        })
        .boxed()
    }
}

fn blur_fallback<'a, T: 'a>(
    blur_preview: Option<ImageHandle>,
    theme: Theme,
) -> Box<dyn Fn(Radius, f32) -> Element<'a, T>> {
    if let Some(handle) = blur_preview {
        Box::new(move |radius, opacity| {
            w::image(handle.clone())
                .width(Fill)
                .height(Fill)
                .border_radius(radius)
                .opacity(opacity)
                .content_fit(iced::ContentFit::Fill)
                .boxed()
        })
    } else {
        Box::new(move |radius, opacity| {
            w::container(EMPTY_WIDGET)
                .width(Fill)
                .height(Fill)
                .colored_rounded(theme.colors.offline.scale_alpha(opacity), radius)
                .boxed()
        })
    }
}

impl VideoMessage {
    pub fn fallback<'a, T: 'a>(&self, theme: Theme) -> Box<dyn Fn(Radius, f32) -> Element<'a, T>> {
        let thumbnail = self.thumbnail.clone();
        let blur_preview = self.blur_preview.clone();

        let (width, height) = self.video.dimensions();

        Box::new(move |radius, opacity| {
            thumbnail
                .clone()
                .map(|thumbnail| {
                    render_thumbnail(thumbnail.clone(), false)
                        .width(width)
                        .height(height)
                        .radius(radius)
                        .opacity(opacity)
                        .fallback(blur_fallback(blur_preview.clone(), theme))
                        .boxed()
                })
                .unwrap_or_else(|| blur_fallback(blur_preview.clone(), theme)(radius, opacity))
        })
    }

    fn video_view(
        &self,
        theme: Theme,
        structure: Structure,
        on_fullscreen_toggle: TimelineItemMessage,
    ) -> Element<'static, TimelineItemMessage> {
        let (width, height) = self.video.dimensions();

        w::container(
            video_controls(self.video.clone(), self.fallback(theme))
                .encrypted(self.is_encrypted)
                .cached(self.cached)
                .radius(structure.inner_border_radius)
                .on_fullscreen_toggle(on_fullscreen_toggle)
                .boxed(),
        )
        .width(width)
        .height(height)
        .padding(structure.border_thickness)
        .style(move |_| ContainerStyle {
            border: Border {
                color: theme.border.into(),
                width: structure.border_thickness,
                radius: structure.inner_border_radius.into(),
            },
            ..Default::default()
        })
        .boxed()
    }
}

impl SystemEvent {
    pub fn view(
        &self,
        theme: Theme,
        structure: Structure,
        is_hovered: bool,
    ) -> Element<'static, TimelineItemMessage> {
        let timezone = *self.timezone.borrow();
        let hour_format = *self.hour_format.borrow();

        if let Some(content) = self.content.render_special_content(
            self.timestamp,
            timezone,
            hour_format,
            theme,
            structure,
        ) {
            return content;
        }

        let (icon, icon_color) = self.content.icon(theme);

        let col_width = structure.chat_col_width();
        let text_size = structure.chat.text_size;

        let sender_name = move || self.sender.render_name_with_overlay(text_size);

        let content = self.content.render_content(theme, structure, sender_name);
        let content = if is_hovered {
            w::row![
                content,
                w::text(format_message_long_date(
                    self.timestamp,
                    timezone,
                    hour_format,
                    *self.date_format.borrow(),
                ))
                .size(structure.chat.text_size)
                .color(theme.text.dim),
            ]
            .align_y(Alignment::Center)
            .spacing(structure.small_gap)
            .boxed()
        } else {
            content
        };

        w::row![
            w::container(phosphor_icon(icon).size(structure.chat.text_size))
                .style(move |_| ContainerStyle::default().color(icon_color))
                .width(col_width)
                .center_x(col_width),
            content,
        ]
        .padding(padding::vertical(structure.small_gap / 2.0))
        .align_y(Alignment::Center)
        .boxed()
    }
}

impl SystemMessage {
    fn icon(&self, theme: Theme) -> (&'static str, DePlaceColor) {
        match self {
            SystemMessage::CallInvite => (icons::phone_call::FILL, theme.text.dim),
            SystemMessage::CallMember => (icons::phone_call::FILL, theme.text.dim),
            SystemMessage::RtcNotification(RtcNotification { call_intent, .. }) => (
                match call_intent {
                    Some(CallIntent::Video) => icons::video_camera::FILL,
                    _ => icons::phone_call::FILL,
                },
                theme.text.dim,
            ),
            // TODO: Add specific join/leave icons
            SystemMessage::MembershipChange(..) => (icons::users::FILL, theme.text.dim),
            SystemMessage::ProfileChange(_) => (icons::user_circle::FILL, theme.text.dim),
            SystemMessage::Custom { .. } => (icons::code::FILL, theme.colors.warning),
            SystemMessage::PolicyRuleRoom => (icons::scales::FILL, theme.text.dim),
            SystemMessage::PolicyRuleServer => (icons::database::FILL, theme.text.dim),
            SystemMessage::PolicyRuleUser => (icons::shield_check::FILL, theme.text.dim),
            SystemMessage::RoomAvatar(_) => (icons::image::FILL, theme.text.dim),
            SystemMessage::RoomCanonicalAlias(_) => (icons::at::FILL, theme.text.dim),
            SystemMessage::RoomCreate => (icons::plus_circle::FILL, theme.text.dim),
            SystemMessage::RoomEncryption => (icons::lock_key::FILL, theme.text.dim),
            SystemMessage::RoomGuestAccess(change) => (
                match change.current() {
                    Some(GuestAccess::CanJoin) => icons::door_open::FILL,
                    _ => icons::door::FILL,
                },
                theme.text.dim,
            ),
            SystemMessage::RoomHistoryVisibility(change) => (
                match change.current() {
                    Some(HistoryVisibility::Invited) => icons::eye::FILL,
                    Some(HistoryVisibility::Shared) => icons::eye_slash::FILL,
                    _ => icons::eye_closed::FILL,
                },
                theme.text.dim,
            ),
            SystemMessage::RoomJoinRules(change) => (
                match change.current() {
                    Some(JoinRule::Public) => icons::shield::FILL,
                    Some(JoinRule::Private) => icons::shield_slash::FILL,
                    Some(JoinRule::Knock) => icons::shield_checkered::FILL,
                    Some(JoinRule::Restricted(_)) | Some(JoinRule::KnockRestricted(_)) => {
                        icons::shield_warning::FILL
                    }
                    _ => icons::shield_slash::FILL,
                },
                theme.text.dim,
            ),
            SystemMessage::RoomName(_) => (icons::tag::FILL, theme.text.dim),
            SystemMessage::RoomPinnedEvents => (icons::push_pin::FILL, theme.text.dim),
            SystemMessage::RoomPowerLevels => (icons::lightning::FILL, theme.text.dim),
            SystemMessage::RoomServerAcl => (icons::prohibit::FILL, theme.text.dim),
            SystemMessage::RoomThirdPartyInvite => (icons::ticket::FILL, theme.text.dim),
            SystemMessage::RoomTombstone => (icons::skull::FILL, theme.text.dim),
            SystemMessage::RoomTopic(_) => (icons::chats::FILL, theme.text.dim),
            SystemMessage::SpaceChild => (icons::git_commit::FILL, theme.text.dim),
            SystemMessage::SpaceParent => (icons::tree_structure::FILL, theme.text.dim),
        }
    }

    fn render_content(
        &self,
        theme: Theme,
        structure: Structure,
        sender_name: impl Fn() -> Element<'static, TimelineItemMessage>,
    ) -> Element<'static, TimelineItemMessage> {
        let text_size = structure.chat.text_size;

        if let SystemMessage::MembershipChange(change, subject) = self
            && matches!(change.change(), Some(MembershipChange::Invited))
        {
            return w::row![
                sender_name(),
                w::text(" ").size(text_size),
                w::text("invited").size(text_size).color(theme.text.dim),
                w::text(" ").size(text_size),
                subject.render_name_with_overlay(text_size),
            ]
            .align_y(Alignment::Center)
            .wrap()
            .boxed();
        }

        let basic_text = move |text: String| {
            let mut children: Vec<Element<'static, TimelineItemMessage>> =
                vec![sender_name().boxed()];

            for word in text.split(' ') {
                children.push(w::text(" ").size(text_size).boxed());
                children.push(
                    w::text(word.to_string())
                        .size(text_size)
                        .color(theme.text.dim)
                        .boxed(),
                );
            }

            w::row(children).align_y(Alignment::Center).wrap().boxed()
        };

        match self {
            SystemMessage::CallInvite => basic_text("invited to a call".to_string()),
            SystemMessage::CallMember => basic_text("did a call thing".to_string()),
            SystemMessage::Custom { event_type } => {
                basic_text(format!("sent an event of type {}", event_type))
            }
            SystemMessage::MembershipChange(change, _) => basic_text(
                match change.change() {
                    Some(MembershipChange::None) => "had no membership change",
                    Some(MembershipChange::Banned) => "was banned",
                    Some(MembershipChange::Joined) => "joined the room",
                    Some(MembershipChange::Invited) => "was invited",
                    Some(MembershipChange::Left) => "left the room",
                    Some(MembershipChange::Kicked) => "was kicked",
                    Some(MembershipChange::Error) => "had a membership change",
                    Some(MembershipChange::InvitationAccepted) => "accepted the invitation",
                    Some(MembershipChange::InvitationRejected) => "rejected the invitation",
                    Some(MembershipChange::InvitationRevoked) => "had their invitation revoked",
                    Some(MembershipChange::KickedAndBanned) => "was kicked and banned",
                    Some(MembershipChange::KnockAccepted) => "accepted the knock",
                    Some(MembershipChange::KnockDenied) => "denied the knock",
                    Some(MembershipChange::KnockRetracted) => "retracted the knock",
                    Some(MembershipChange::Knocked) => "knocked on the door",
                    Some(MembershipChange::NotImplemented) => "had a membership change",
                    Some(MembershipChange::Unbanned) => "was unbanned",
                    None => "changed membership",
                }
                .to_string(),
            ),
            SystemMessage::ProfileChange(change) => basic_text(change.display_string()),
            SystemMessage::PolicyRuleRoom => basic_text("changed the room's policy".to_string()),
            SystemMessage::PolicyRuleServer => {
                basic_text("changed the server's policy".to_string())
            }
            SystemMessage::PolicyRuleUser => basic_text("changed their policy".to_string()),
            SystemMessage::RoomAvatar(change) => {
                basic_text(change.display_string("the room's avatar"))
            }
            SystemMessage::RoomCanonicalAlias(change) => {
                basic_text(change.display_string("the room's canonical alias"))
            }
            SystemMessage::RoomCreate => basic_text("created the room".to_string()),
            SystemMessage::RoomEncryption => basic_text("enabled room encryption".to_string()),
            SystemMessage::RoomGuestAccess(change) => {
                basic_text(change.display_string("the room's guest access"))
            }
            SystemMessage::RoomHistoryVisibility(change) => {
                basic_text(change.display_string("the room's history visibility"))
            }
            SystemMessage::RoomJoinRules(change) => {
                basic_text(change.display_string_with_render_fn(
                    |c| c.as_str().to_string(),
                    "the room's join rules",
                ))
            }
            SystemMessage::RoomName(change) => basic_text(change.display_string("the room's name")),
            SystemMessage::RoomPinnedEvents => {
                basic_text("changed the room's pinned events".to_string())
            }
            SystemMessage::RoomPowerLevels => {
                basic_text("changed the room's power levels".to_string())
            }
            SystemMessage::RoomServerAcl => basic_text("changed the room's server ACL".to_string()),
            SystemMessage::RoomThirdPartyInvite => {
                basic_text("changed the room's third party invite".to_string())
            }
            SystemMessage::RoomTombstone => basic_text("changed the room's tombstone".to_string()),
            SystemMessage::RoomTopic(change) => {
                basic_text(change.display_string("the room's topic"))
            }
            SystemMessage::SpaceChild => basic_text("changed the space's child".to_string()),
            SystemMessage::SpaceParent => basic_text("changed the space's parent".to_string()),
            SystemMessage::RtcNotification(RtcNotification { call_intent, .. }) => basic_text(
                match call_intent {
                    Some(CallIntent::Video) => "started a video call",
                    _ => "started an audio call",
                }
                .to_string(),
            ),
        }
    }

    fn render_special_content(
        &self,
        timestamp: SystemTime,
        timezone: Tz,
        hour_format: HourFormat,
        theme: Theme,
        structure: Structure,
    ) -> Option<Element<'static, TimelineItemMessage>> {
        let SystemMessage::RtcNotification(RtcNotification {
            call_intent,
            call_started,
            active_members: current_members,
            declined_by_user,
            user_is_in_call: user_joined,
        }) = self
        else {
            return None;
        };

        let call_is_ongoing = current_members.is_some();

        let text = match (call_intent, declined_by_user) {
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

        let icon_color = if call_is_ongoing && *user_joined {
            theme.colors.success
        } else {
            theme.text.dim
        };

        let icon_size = structure.chat.small_icon_size;
        let icon = if *declined_by_user && !user_joined {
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

        if let Some(call_started) = call_started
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

        if let Some(members) = current_members {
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

        if call_is_ongoing && !user_joined && !declined_by_user {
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
            w::text(format_message_short_date(timestamp, timezone, hour_format))
                .size(structure.chat.text_size)
                .color(theme.text.dim),
        );

        Some(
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
            .boxed(),
        )
    }
}

impl ReplyContent {
    pub fn view(&self, theme: Theme, text_size: f32) -> Element<'static, TimelineItemMessage> {
        let color = self.color(theme);
        let text = self.text();
        let style = self.style();

        let text_view: Rich<'static, (), TimelineItemMessage> =
            w::rich_text![span(text).font(Font { style, ..UI_FONT })]
                .color(color)
                .size(text_size);

        if let Some(icon) = self.icon() {
            w::row![
                phosphor_icon(icon).size(text_size).color(color),
                w::text(" ").size(text_size),
                text_view
            ]
            .align_y(Alignment::Center)
            .boxed()
        } else {
            text_view.boxed()
        }
    }

    pub fn color(&self, theme: Theme) -> DePlaceColor {
        match self {
            ReplyContent::Audio => theme.text.normal,
            ReplyContent::CallInvite => theme.text.normal,
            ReplyContent::Emote(_) => theme.text.normal,
            ReplyContent::Error(_) => theme.colors.error,
            ReplyContent::Location => theme.text.dim,
            ReplyContent::Media => theme.text.dim,
            ReplyContent::Poll => theme.text.dim,
            ReplyContent::Redacted => theme.text.dim,
            ReplyContent::RtcNotification(_) => theme.text.dim,
            ReplyContent::System(_) => theme.text.dim,
            ReplyContent::Text(_) => theme.text.normal,
        }
    }

    pub fn icon(&self) -> Option<&'static str> {
        match self {
            ReplyContent::Audio => Some(icons::music_note::BOLD),
            ReplyContent::CallInvite => Some(icons::phone::BOLD),
            ReplyContent::Emote(_) => None,
            ReplyContent::Error(_) => Some(icons::warning::BOLD),
            ReplyContent::Location => Some(icons::map_pin_line::BOLD),
            ReplyContent::Media => Some(icons::image::BOLD),
            ReplyContent::Poll => Some(icons::clipboard_text::BOLD),
            ReplyContent::Redacted => None,
            ReplyContent::RtcNotification(_) => Some(icons::phone_call::BOLD),
            ReplyContent::System(_) => None,
            ReplyContent::Text(_) => None,
        }
    }

    pub fn text(&self) -> String {
        match self {
            ReplyContent::Audio => "Click to see audio".into(),
            ReplyContent::CallInvite => "Call invite".into(),
            ReplyContent::Emote(e) => e.into(),
            ReplyContent::Error(e) => e.into(),
            ReplyContent::Location => "Click to see location".into(),
            ReplyContent::Media => "Click to see media".into(),
            ReplyContent::Poll => "Click to see poll".into(),
            ReplyContent::Redacted => "Redacted".into(),
            ReplyContent::RtcNotification(text) => text.into(),
            ReplyContent::System(text) => text.into(),
            ReplyContent::Text(text) => text.into(),
        }
    }

    pub fn style(&self) -> iced::font::Style {
        match self {
            ReplyContent::Audio => iced::font::Style::Normal,
            ReplyContent::CallInvite => iced::font::Style::Italic,
            ReplyContent::Emote(_) => iced::font::Style::Normal,
            ReplyContent::Error(_) => iced::font::Style::Normal,
            ReplyContent::Location => iced::font::Style::Normal,
            ReplyContent::Media => iced::font::Style::Normal,
            ReplyContent::Poll => iced::font::Style::Normal,
            ReplyContent::Redacted => iced::font::Style::Italic,
            ReplyContent::RtcNotification(_) => iced::font::Style::Normal,
            ReplyContent::System(_) => iced::font::Style::Italic,
            ReplyContent::Text(_) => iced::font::Style::Normal,
        }
    }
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
