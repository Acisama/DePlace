//! Renders a [`FormattedBody`] (the parsed `formatted_body` HTML of a message, see
//! `deplace_core::rich_text`) as a column of blocks, following the layout conventions suggested
//! by the Matrix specification.

use deplace_core::rich_text::{Block, FormattedBody, Inline, Mention};
use iced::{
    Length,
    widget::{
        scrollable::{self, Direction},
        text::{LineHeight, Span},
    },
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{EMOJI_FONT, MONO_FONT, common::*};

use super::TimelineItemMessage;

/// Splits `text` into consecutive segments of (text, is_emoji), merging
/// adjacent graphemes of the same kind so plain runs stay a single span.
fn split_emoji_runs(text: &str) -> Vec<(String, bool)> {
    let mut segments: Vec<(String, bool)> = Vec::new();

    for grapheme in text.graphemes(true) {
        let is_emoji = emojis::get(grapheme).is_some();

        match segments.last_mut() {
            Some((segment, last_is_emoji)) if *last_is_emoji == is_emoji => {
                segment.push_str(grapheme);
            }
            _ => segments.push((grapheme.to_string(), is_emoji)),
        }
    }

    segments
}

pub trait FormattedBodyView {
    #[allow(clippy::too_many_arguments)]
    fn view(
        &self,
        theme: Theme,
        structure: Structure,
        text_size: f32,
        is_local_echo: bool,
        profile_store: &ProfileStore,
        is_edited: bool,
        room_id: &RoomId,
    ) -> Element<'static, TimelineItemMessage>;
}

impl FormattedBodyView for FormattedBody {
    fn view(
        &self,
        theme: Theme,
        structure: Structure,
        text_size: f32,
        is_local_echo: bool,
        profile_store: &ProfileStore,
        is_edited: bool,
        room_id: &RoomId,
    ) -> Element<'static, TimelineItemMessage> {
        render_blocks(
            &self.blocks,
            theme,
            structure,
            text_size,
            is_local_echo,
            true,
            profile_store,
            is_edited,
            room_id,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_blocks(
    blocks: &[Block],
    theme: Theme,
    structure: Structure,
    text_size: f32,
    is_local_echo: bool,
    is_first: bool,
    profile_store: &ProfileStore,
    is_edited: bool,
    room_id: &RoomId,
) -> Element<'static, TimelineItemMessage> {
    let last_index = blocks.len().checked_sub(1);
    let ends_in_paragraph = matches!(blocks.last(), Some(Block::Paragraph(_)));

    let content = blocks
        .iter()
        .enumerate()
        .map(|(i, block)| {
            render_block(
                block,
                theme,
                structure,
                text_size,
                is_local_echo,
                i == 0 && is_first,
                profile_store,
                is_edited && Some(i) == last_index,
                room_id,
            )
        })
        .chain((is_edited && !ends_in_paragraph).then(|| {
            w::text("(edited)")
                .color(theme.text.dim)
                .size(structure.chat.small_text_size)
                .boxed()
        }));

    w::Column::with_children(content)
        .spacing(structure.small_gap / 2.0)
        .width(Fill)
        .boxed()
}

#[allow(clippy::too_many_arguments)]
fn render_block(
    block: &Block,
    theme: Theme,
    structure: Structure,
    text_size: f32,
    is_local_echo: bool,
    is_first: bool,
    profile_store: &ProfileStore,
    is_edited: bool,
    room_id: &RoomId,
) -> Element<'static, TimelineItemMessage> {
    match block {
        Block::Paragraph(content) => render_inline(
            content,
            text_size,
            false,
            theme,
            structure,
            is_local_echo,
            profile_store,
            is_edited,
            room_id,
        ),
        Block::Heading { level, content } => {
            let factor = heading_scale(*level);

            let mut padding = padding::bottom(structure.small_gap * factor);
            if !is_first {
                padding = padding.top(structure.small_gap * factor);
            }

            w::container(render_inline(
                content,
                text_size * factor,
                true,
                theme,
                structure,
                is_local_echo,
                profile_store,
                false,
                room_id,
            ))
            .padding(padding)
            .boxed()
        }
        Block::BlockQuote(blocks) => w::container(render_blocks(
            blocks,
            theme,
            structure,
            text_size,
            is_local_echo,
            false,
            profile_store,
            false,
            room_id,
        ))
        .padding(structure.small_gap)
        .style(move |_| ContainerStyle {
            background: Some(theme.solid_bg.into()),
            border: Border {
                color: theme.border.into(),
                width: structure.border_thickness,
                radius: structure.smaller_border_radius.into(),
            },
            ..Default::default()
        })
        .width(Fill)
        .boxed(),
        Block::List {
            ordered,
            start,
            items,
        } => render_list(
            *ordered,
            *start,
            items,
            theme,
            structure,
            text_size,
            is_local_echo,
            profile_store,
            room_id,
        ),
        Block::CodeBlock { code, .. } => w::container(
            themed_scrollable(
                w::text(code.clone())
                    .font(MONO_FONT)
                    .size(text_size * 0.9)
                    .color(theme.text.normal)
                    .wrapping(text::Wrapping::None),
                theme,
                structure,
            )
            .direction(Direction::Both {
                vertical: scrollable::Scrollbar::default(),
                horizontal: scrollable::Scrollbar::default(),
            })
            .height(Length::Shrink.max(structure.chat.max_media_height)),
        )
        .padding(structure.small_gap)
        .width(Fill)
        .style(move |_| ContainerStyle {
            background: Some(theme.backdrop.into()),
            border: border::rounded(structure.smaller_border_radius),
            ..Default::default()
        })
        .boxed(),
        Block::ThematicBreak => w::rule::horizontal(structure.border_thickness).boxed(),
    }
}

fn heading_scale(level: u8) -> f32 {
    match level {
        1 => 1.5,
        2 => 1.25,
        3 => 1.125,
        _ => 1.0,
    }
}

#[allow(clippy::too_many_arguments)]
fn render_list(
    ordered: bool,
    start: Option<i64>,
    items: &[Vec<Block>],
    theme: Theme,
    structure: Structure,
    text_size: f32,
    is_local_echo: bool,
    profile_store: &ProfileStore,
    room_id: &RoomId,
) -> Element<'static, TimelineItemMessage> {
    let start = start.unwrap_or(1);

    w::Column::with_children(items.iter().enumerate().map(|(i, item_blocks)| {
        let marker: Element<'static, TimelineItemMessage> = if ordered {
            w::text(format!("{}.", start + i as i64))
                .size(text_size)
                .color(theme.text.normal)
                .boxed()
        } else {
            w::text("•")
                .size(text_size)
                .color(theme.text.normal)
                .boxed()
        };

        w::row![
            marker,
            render_blocks(
                item_blocks,
                theme,
                structure,
                text_size,
                is_local_echo,
                false,
                profile_store,
                false,
                room_id,
            )
        ]
        .spacing(structure.small_gap / 2.0)
    }))
    .spacing(structure.small_gap / 2.0)
    .padding(padding::left(structure.small_gap))
    .width(Fill)
    .boxed()
}

#[allow(clippy::too_many_arguments)]
fn render_inline(
    content: &[Inline],
    text_size: f32,
    bold: bool,
    theme: Theme,
    structure: Structure,
    is_local_echo: bool,
    profile_store: &ProfileStore,
    is_edited: bool,
    room_id: &RoomId,
) -> Element<'static, TimelineItemMessage> {
    let default_color = if is_local_echo {
        theme.text.dim
    } else {
        theme.text.normal
    };

    let mut spans: Vec<Span<'static, TimelineItemMessage>> = content
        .iter()
        .flat_map(|inline| {
            render_inline_spans(
                inline,
                bold,
                default_color,
                theme,
                structure,
                profile_store,
                room_id,
            )
        })
        .collect();

    if is_edited {
        spans.push(w::span(' ').size(text_size));
        spans.push(
            w::span("(edited)".to_string())
                .color(theme.text.dim)
                .size(structure.chat.small_text_size)
                .line_height(LineHeight::Relative(1.0)),
        );
    }

    w::rich_text(spans)
        .size(text_size)
        .width(Fill)
        .on_link_click(|v| v)
        .boxed()
}

fn render_inline_spans(
    inline: &Inline,
    force_bold: bool,
    default_color: DePlaceColor,
    theme: Theme,
    structure: Structure,
    profile_store: &ProfileStore,
    room_id: &RoomId,
) -> Vec<Span<'static, TimelineItemMessage>> {
    let run = match inline {
        Inline::LineBreak => return vec![w::span("\n".to_string())],
        Inline::Text(run) => run,
        Inline::Mention(mention) => {
            return vec![render_mention(
                theme,
                structure,
                mention,
                profile_store,
                room_id,
            )];
        }
    };

    let mut color = run.color.unwrap_or(default_color);
    let mut background = run.background;

    if run.link.is_some() && run.color.is_none() {
        color = theme.accent;
    }

    if run.spoiler.is_some() {
        // No reveal-on-click yet: just mask the text so it reads like a spoiler bar.
        color = theme.text.dim;
        background = Some(theme.text.dim);
    }

    let bold = run.bold || force_bold;
    let text_font = Font {
        weight: if bold { Weight::Bold } else { Weight::Normal },
        style: if run.italic {
            iced::font::Style::Italic
        } else {
            iced::font::Style::Normal
        },
        ..if run.code { MONO_FONT } else { UI_FONT }
    };

    split_emoji_runs(&run.text)
        .into_iter()
        .map(|(segment, is_emoji)| {
            w::span(segment)
                .font(if is_emoji { EMOJI_FONT } else { text_font })
                .color(color.to_iced())
                .background_maybe(background.map(|c| c.to_iced()))
                .underline(run.underline)
                .strikethrough(run.strikethrough)
                .link_maybe(
                    run.link
                        .as_ref()
                        .map(|link| TimelineItemMessage::LinkClick(link.clone())),
                )
        })
        .collect()
}

fn render_mention(
    theme: Theme,
    structure: Structure,
    mention: &Mention,
    profile_store: &ProfileStore,
    room_id: &RoomId,
) -> Span<'static, TimelineItemMessage> {
    let (text, color) = match mention {
        Mention::Event {
            room_or_alias_id,
            event_id,
        } => (
            format!("#{room_or_alias_id}/{event_id}"),
            theme.colors.yellow,
        ),
        Mention::Room(room_id) => (format!("#{room_id}"), room_id.as_str().into()),
        Mention::RoomAlias(alias) => (alias.to_string(), theme.colors.yellow),
        Mention::User {
            user_id,
            display_name,
        } => {
            let member = profile_store.get_member(room_id, user_id);

            let name = display_name.clone().unwrap_or_else(|| member.displayname());
            let color = member.name_color();

            (format!("@{name}"), color)
        }
    };

    w::span(text)
        .color(color)
        .padding(padding::horizontal(structure.divider_width))
        .border(border::rounded(structure.semi_large_border_radius()))
        .background(color.set_alpha(0.15))
}
