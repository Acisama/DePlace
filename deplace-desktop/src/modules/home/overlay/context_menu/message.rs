use std::{hash::Hash, sync::Arc};

use deplace_core::timeline::Timeline;
use deplace_core::timeline::event::TimelineEventId;
use deplace_core::timeline::event::message::Message;
use deplace_core::{structure::Structure, theme::Theme};
use iced::{Alignment, Element};
use matrix_sdk::ruma::{OwnedEventId, OwnedRoomId};

use crate::common::*;

use crate::components::animated_button::AnimatedButton;
use crate::components::equal_width::equal_width;
use crate::modules::home::EDIT_ICON;
use crate::modules::home::{COPY_ICON, PIN_ICON, REDACT_ICON, REPLY_ICON, SOURCE_ICON, UNPIN_ICON};

#[derive(Clone, Debug)]
pub enum MessageMessage {
    SetReplyingTo,
    Delete(Arc<Message>),
    Pin {
        event_id: Arc<OwnedEventId>,
        message: Arc<Message>,
        is_pinned: bool,
    },
    Edit,
    CopyText(Arc<String>),
}

#[derive(Clone, Debug)]
pub struct MessageContextMenu {
    pub timeline: Timeline,
    pub message: Option<Arc<Message>>,
    pub item_id: TimelineEventId,
    pub room_id: Arc<OwnedRoomId>,

    pub source: Option<Arc<String>>,
    pub copyable_text: Option<Arc<String>>,

    pub is_pinned: bool,

    pub can_edit: bool,
    pub can_reply: bool,
    pub can_pin: Option<Arc<OwnedEventId>>,
    pub can_redact: bool,
}

impl PartialEq for MessageContextMenu {
    fn eq(&self, other: &Self) -> bool {
        self.item_id == other.item_id
    }
}

impl Hash for MessageContextMenu {
    fn hash<H: std::hash::Hasher>(&self, _state: &mut H) {}
}

impl MessageContextMenu {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        timeline: Timeline,
        message: Option<Arc<Message>>,
        source: Option<Arc<String>>,
        copyable_text: Option<Arc<String>>,
        item_id: TimelineEventId,
        room_id: Arc<OwnedRoomId>,
        is_pinned: bool,
        can_edit: bool,
        can_reply: bool,
        can_pin: Option<Arc<OwnedEventId>>,
        can_redact: bool,
    ) -> Self {
        Self {
            timeline,
            message,
            source,
            copyable_text,
            item_id,
            room_id,
            is_pinned,
            can_edit,
            can_reply,
            can_pin,
            can_redact,
        }
    }

    /// How many of the action buttons [`Self::view`] will render, so the
    /// menu's popup placement can size itself to match instead of guessing.
    pub fn button_count(&self) -> usize {
        self.can_edit as usize
            + self.can_reply as usize
            + self.copyable_text.is_some() as usize
            + self.source.is_some() as usize
            + (self.message.is_some() && self.can_pin.is_some()) as usize
            + (self.can_redact && self.message.is_some()) as usize
    }

    pub fn view(&self, theme: Theme, structure: Structure) -> Element<'static, MessageMessage> {
        let mut buttons = Vec::new();

        if self.can_edit {
            buttons.push(render_context_menu_button(
                structure,
                theme.text.normal,
                theme.text.normal,
                theme.solid_hover_bg,
                EDIT_ICON,
                "Edit this message",
                MessageMessage::Edit,
            ));
        }

        if self.can_reply {
            buttons.push(render_context_menu_button(
                structure,
                theme.text.normal,
                theme.text.normal,
                theme.solid_hover_bg,
                REPLY_ICON,
                "Reply to this message",
                MessageMessage::SetReplyingTo,
            ));
        }

        if let Some(text) = self.copyable_text.clone() {
            buttons.push(render_context_menu_button(
                structure,
                theme.text.normal,
                theme.text.normal,
                theme.solid_hover_bg,
                COPY_ICON,
                "Copy text",
                MessageMessage::CopyText(text.clone()),
            ));
        }

        if let Some(source) = self.source.clone() {
            buttons.push(render_context_menu_button(
                structure,
                theme.text.normal,
                theme.text.normal,
                theme.solid_hover_bg,
                SOURCE_ICON,
                "Copy source",
                MessageMessage::CopyText(source.clone()),
            ));
        }

        if let Some(message) = self.message.clone()
            && let Some(event_id) = &self.can_pin
        {
            buttons.push(render_context_menu_button(
                structure,
                theme.colors.pins,
                theme.solid_bg,
                theme.colors.pins,
                if self.is_pinned { UNPIN_ICON } else { PIN_ICON },
                if self.is_pinned {
                    "Unpin this message"
                } else {
                    "Pin this message"
                },
                MessageMessage::Pin {
                    event_id: event_id.clone(),
                    message,
                    is_pinned: self.is_pinned,
                },
            ));
        }

        if self.can_redact
            && let Some(message) = self.message.clone()
        {
            buttons.push(render_context_menu_button(
                structure,
                theme.colors.red,
                theme.solid_bg,
                theme.colors.red,
                REDACT_ICON,
                "Redact this message",
                MessageMessage::Delete(message),
            ));
        }

        if buttons.is_empty() {
            Space::new().boxed()
        } else {
            w::container(equal_width(buttons))
                .padding(structure.small_gap)
                .boxed()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_context_menu_button(
    structure: Structure,
    text_color: DePlaceColor,
    hover_text_color: DePlaceColor,
    hover_bg_color: DePlaceColor,
    icon: &'static str,
    label: &'static str,
    message: MessageMessage,
) -> AnimatedButton<MessageMessage, Row<Element<'static, MessageMessage>>> {
    animated_button(
        w::row![
            phosphor_icon(icon).size(structure.font_size),
            w::text(label).size(structure.font_size)
        ]
        .spacing(structure.small_gap)
        .align_y(Alignment::Center),
    )
    .padding(structure.small_gap)
    .style(
        ButtonStyle::default()
            .with_hovered_background(hover_bg_color)
            .text_colors(text_color, hover_text_color)
            .both_borders(border::rounded(structure.semi_large_border_radius())),
    )
    .on_press(message)
}
