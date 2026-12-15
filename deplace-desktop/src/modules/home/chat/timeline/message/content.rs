use crate::{
    common::*,
    components::{
        collapsible,
        link::link,
        render_media::{blur_fallback, render_thumbnail},
        render_media_label,
        video_controls::{video_controls, video_fallback},
    },
    modules::home::{chat::timeline::formatted_body::FormattedBodyView, overlay::OverlayMediaType},
};
use deplace_core::{
    formatting::format_bytes,
    rich_text::FormattedBody,
    settings::DataSizeUnit,
    timeline::event::{
        TimeStamp,
        message::{
            content::{ImageMessage, MessageContent, VideoMessage},
            reply::ReplyContent,
        },
    },
};
use iced::{
    Alignment, never,
    widget::{span, text::Rich},
};
use matrix_sdk_ui::timeline::TimelineEventItemId;
use sweeten::text_editor;

use super::TimelineItemMessage;

#[allow(clippy::too_many_arguments)]
pub fn render_message_content(
    content: &MessageContent,
    theme: Theme,
    structure: Structure,
    is_local_echo: bool,
    contains_only_emojis: bool,
    sender: &Member,
    identifier: Arc<TimelineEventItemId>,
    timestamp: TimeStamp,
    is_edited: bool,
    media_is_hovered: bool,
    data_size_unit: DataSizeUnit,
    editing_content: Option<&'static text_editor::Content>,
) -> (
    Option<Element<'static, TimelineItemMessage>>,
    Option<Element<'static, TimelineItemMessage>>,
) {
    let mut text_size = structure.chat.text_size;

    if contains_only_emojis {
        text_size *= 1.5;
    }

    let render_text_color = |text: String, color: Color| w::text(text).size(text_size).color(color);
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
        formatted_body
            .as_ref()
            .map(|f| f.view(theme, structure, text_size, is_local_echo, is_edited))
    };

    match content {
        MessageContent::Audio => render_warning_text("Audio messages are not yet implemented"),
        MessageContent::Emote { formatted_body, .. } => (render_body(formatted_body), None),
        MessageContent::Empty => itallic_text("Empty".to_string(), theme.text.dim.into()),
        MessageContent::File {
            formatted_caption,
            info,
            filename,
            source,
            ..
        } => {
            let source = source.clone();
            let filename = filename.clone();
            let message_filename = filename.clone();
            (
                render_body(formatted_caption),
                Some(
                    w::container(
                        w::row![
                            phosphor_icon(phosphor_svgs::icon::file::FILL)
                                .size(structure.chat.icon_size),
                            w::column![
                                link(
                                    w::text(filename.to_string()).color(theme.accent),
                                    theme.accent.into()
                                )
                                .on_press(move |_| {
                                    TimelineItemMessage::DownloadFile {
                                        source: source.clone(),
                                        file_name: message_filename.clone(),
                                    }
                                }),
                                info.as_ref().and_then(|i| i.size).map(|s| {
                                    w::text(format_bytes(s.into(), data_size_unit))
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
        MessageContent::Image(message) => {
            let stack = w::stack![
                w::lazy(message.clone(), move |image| {
                    render_image_message(image, theme, structure)
                }),
                w::container(
                    collapsible(
                        w::container(render_media_label(
                            message.image().filename().to_string(),
                            message.image().size(),
                            DataSizeUnit::Bytes,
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
                        media_is_hovered
                    )
                    .axis(collapsible::Axis::Horizontal)
                )
                .height(message.image().dimensions().1)
                .padding(structure.small_gap / 2.0)
                .align_y(Alignment::End)
            ];

            let open_media = TimelineItemMessage::OpenMediaOverlay(OverlayMediaType::image(
                message.clone(),
                sender.clone(),
                timestamp,
                identifier.clone(),
            ));

            (
                render_body(message.formatted_caption()),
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
        MessageContent::Sticker => render_warning_text("Sticker messages are not yet implemented"),
        MessageContent::Text { formatted_body, .. } => {
            if let Some(editing_content) = editing_content {
                (
                    Some(render_edit_box(structure, theme, editing_content)),
                    None,
                )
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
        MessageContent::Video(message) => {
            let stack = w::stack![
                w::lazy(message.clone(), move |video| {
                    render_video_message(
                        video,
                        theme,
                        structure,
                        TimelineItemMessage::OpenMediaOverlay(OverlayMediaType::video(
                            video.clone(),
                        )),
                    )
                }),
                w::container(
                    collapsible(
                        w::container(render_media_label(
                            message.video().filename().to_string(),
                            message.video().size(),
                            DataSizeUnit::Bytes,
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
                        media_is_hovered
                    )
                    .axis(collapsible::Axis::Horizontal)
                )
                .height(message.video().dimensions().1)
                .padding(structure.small_gap / 2.0)
                .align_y(Alignment::Start)
            ];

            (
                render_body(message.formatted_caption()),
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

fn render_edit_box(
    structure: Structure,
    theme: Theme,
    content: &'static text_editor::Content,
) -> Element<'static, TimelineItemMessage> {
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
                    TimelineItemMessage::CancelEdit,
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
        .boxed()
}

fn render_image_message(
    message: &ImageMessage,
    theme: Theme,
    structure: Structure,
) -> Element<'static, TimelineItemMessage> {
    let (width, height) = message.image().dimensions();

    w::container(
        render_thumbnail(message.thumbnail().clone(), true)
            .width(width)
            .height(height)
            .radius(structure.inner_border_radius)
            .fallback(blur_fallback(message.blur_preview().clone(), theme)),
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

fn render_video_message(
    message: &VideoMessage,
    theme: Theme,
    structure: Structure,
    on_fullscreen_toggle: TimelineItemMessage,
) -> Element<'static, TimelineItemMessage> {
    let (width, height) = message.video().dimensions();

    w::container(
        video_controls(message.video().clone(), video_fallback(message, theme))
            .encrypted(message.is_encrypted())
            .cached(message.cached())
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

pub fn render_reply_content(
    content: &ReplyContent,
    theme: Theme,
    structure: Structure,
    text_size: f32,
) -> Element<'static, TimelineItemMessage> {
    let color = content.color(theme);
    let text = content.text();
    let style = content.style();

    let text_view: Rich<'static, (), TimelineItemMessage> =
        w::rich_text![span((*text).clone()).font(Font { style, ..UI_FONT })]
            .color(color)
            .size(text_size);

    if let Some(icon) = content.icon() {
        themed_scrollable(
            w::row![
                phosphor_icon(icon).size(text_size).color(color),
                w::text(" ").size(text_size),
                text_view
            ]
            .align_y(Alignment::Center)
            .wrap(),
            theme,
            structure,
        )
        .height(Shrink.max(structure.chat.max_media_height))
        .boxed()
    } else {
        themed_scrollable(text_view, theme, structure)
            .height(Shrink.max(structure.chat.max_media_height / 3.0))
            .boxed()
    }
}
