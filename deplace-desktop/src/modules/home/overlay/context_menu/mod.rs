use deplace_core::{
    room::call::CallMember,
    timeline::{
        Timeline,
        event::{TimelineEventId, message::Message},
    },
};
use emoji_picker::{EmojiPicker, EmojiPickerAction, EmojiPickerMessage};
use macros::iced_cache;
use message::{MessageContextMenu, MessageMessage};
use participant::{ParticipantContextMenu, ParticipantMessage, percent_to_amplitude};

use crate::{common::*, helpers::iced_clipboard_write, modules::home::HomeMessage};

use super::Modifymessage;

mod emoji_picker;
mod message;
mod participant;

#[derive(Clone, Debug)]
pub enum ContextMenuMessage {
    Message(MessageMessage),
    Participant(ParticipantMessage),
    EmojiPicker(EmojiPickerMessage),
}

pub enum ContextMenuAction {
    SetReplyingTo {
        item_id: TimelineEventId,
        room_id: Arc<OwnedRoomId>,
    },
    OpenModifyItem(Modifymessage),
    Run(Task<()>),
    HomeMessage(Box<HomeMessage>),
    SetIsEditing {
        item_id: TimelineEventId,
        room_id: Arc<OwnedRoomId>,
    },
}

#[iced_cache(Clone, Debug)]
pub struct ContextMenu {
    pub position: Point,
    /// Which side of the menu is anchored to `position`, using `iced`'s own
    /// popover placement math (`Position::resolve`) - e.g. `Position::Top`
    /// puts the menu's bottom edge, horizontally centered, on `position`;
    /// `Position::default()` (`Auto`) picks whichever side has room.
    pub direction: iced::overlay::Position,
    #[hash]
    pub kind: ContextMenuKind,
}

impl ExtraHash for ContextMenu {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.position.x.to_bits().hash(state);
        self.position.y.to_bits().hash(state);

        match self.direction {
            iced::overlay::Position::Auto { preference } => {
                state.write_u8(0);
                state.write_u8(preference as u8);
            }
            iced::overlay::Position::Top => state.write_u8(1),
            iced::overlay::Position::Bottom => state.write_u8(2),
            iced::overlay::Position::Left => state.write_u8(3),
            iced::overlay::Position::Right => state.write_u8(4),
            iced::overlay::Position::FollowCursor => state.write_u8(5),
            iced::overlay::Position::TopLeft => state.write_u8(6),
            iced::overlay::Position::TopRight => state.write_u8(7),
            iced::overlay::Position::BottomLeft => state.write_u8(8),
            iced::overlay::Position::BottomRight => state.write_u8(9),
        }
    }
}

#[derive(Clone, Debug, Hash)]
pub enum ContextMenuKind {
    Message(MessageContextMenu),
    /// One call participant: their playback volume and mute state.
    Participant(Box<ParticipantContextMenu>),
    EmojiPicker(EmojiPicker),
}

impl ContextMenuKind {
    /// Estimated rendered size, used to keep the menu's popup placement
    /// within the viewport. For `Message`, this is derived from the same
    /// button count its `view` renders (rather than a flat guess), since a
    /// fully-featured message (edit/reply/copy/source/pin/redact) renders
    /// taller than a bare one and a fixed guess would under-clamp it,
    /// letting it spill past the bottom of the window.
    fn size(&self, structure: Structure) -> iced::Size {
        match self {
            Self::Message(menu) => {
                let button_height = structure.font_size * 1.375 + structure.small_gap * 2.0;
                let height = structure.small_gap * 2.0 + menu.button_count() as f32 * button_height;
                iced::Size::new(200.0, height)
            }
            Self::Participant(_) => iced::Size::new(200.0, 200.0),
            Self::EmojiPicker(_) => iced::Size::new(400.0, 350.0),
        }
    }

    fn fixed_size(&self, structure: Structure) -> Option<iced::Size> {
        match self {
            Self::Message(_) | Self::Participant(_) => None,
            Self::EmojiPicker(_) => Some(self.size(structure)),
        }
    }

    pub fn call_participant(room: DePlaceRoom, member: CallMember, own_device: bool) -> Self {
        Self::Participant(Box::new(ParticipantContextMenu::new(
            room, member, own_device,
        )))
    }

    pub fn emoji_picker(
        on_select: impl Fn(Arc<String>) -> HomeMessage + Send + Sync + 'static,
    ) -> Self {
        Self::EmojiPicker(EmojiPicker::new(on_select))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn message(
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
        Self::Message(MessageContextMenu::new(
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
        ))
    }
}

impl IcedWidget<ContextMenuMessage, ContextMenuAction> for ContextMenu {
    fn update(&mut self, message: ContextMenuMessage) -> Option<ContextMenuAction> {
        match message {
            ContextMenuMessage::EmojiPicker(message) => {
                let ContextMenuKind::EmojiPicker(emoji_picker) = &mut self.kind else {
                    return None;
                };
                match emoji_picker.update(message)? {
                    EmojiPickerAction::OnSelect(message) => {
                        Some(ContextMenuAction::HomeMessage(message))
                    }
                }
            }
            ContextMenuMessage::Message(message) => {
                let ContextMenuKind::Message(MessageContextMenu {
                    timeline,
                    room_id,
                    item_id,
                    ..
                }) = &mut self.kind
                else {
                    return None;
                };
                match message {
                    MessageMessage::SetReplyingTo => Some(ContextMenuAction::SetReplyingTo {
                        item_id: *item_id,
                        room_id: room_id.clone(),
                    }),
                    MessageMessage::Delete(event) => Some(ContextMenuAction::OpenModifyItem(
                        Modifymessage::delete(timeline.clone(), event),
                    )),
                    MessageMessage::Pin {
                        event_id,
                        message: event,
                        is_pinned,
                    } => Some(ContextMenuAction::OpenModifyItem(Modifymessage::pin(
                        timeline.clone(),
                        event_id,
                        event,
                        is_pinned,
                    ))),
                    MessageMessage::Edit => Some(ContextMenuAction::SetIsEditing {
                        item_id: *item_id,
                        room_id: room_id.clone(),
                    }),
                    MessageMessage::CopyText(text) => Some(ContextMenuAction::Run(
                        iced_clipboard_write((*text).clone()),
                    )),
                }
            }
            ContextMenuMessage::Participant(message) => {
                let ContextMenuKind::Participant(menu) = &mut self.kind else {
                    return None;
                };

                match message {
                    // How loud they play for us, straight into the
                    // handle: the audio pump picks it up on the next
                    // frame, no message loop wake needed. Sliding to
                    // 0% mutes them, sliding anywhere above unmutes
                    // them again.
                    ParticipantMessage::Volume(percent) => {
                        let handle = menu.member.handle();
                        handle.set_playback_volume(percent_to_amplitude(percent));
                        handle.set_playback_muted(percent <= 0.0);
                    }
                    // The playback volume stays where it is: unmuting
                    // returns to whatever they played at before muting
                    ParticipantMessage::Muted(muted) => {
                        if menu.own_device {
                            menu.room.call().set_own_mic_muted(muted);
                        } else {
                            menu.member.handle().set_playback_muted(muted);
                        }
                    }
                    ParticipantMessage::MutedHovered(hovered) => {
                        menu.muted_hovered = hovered;
                    }
                    ParticipantMessage::VolumeHovered(hovered) => {
                        menu.volume_hovered = hovered;
                    }
                }
                None
            }
        }
    }

    fn view(&self) -> iced::Element<'static, ContextMenuMessage> {
        let theme = theme();
        let structure = structure();

        let element_size = self.kind.size(structure);

        let position = self.position;
        let direction = self.direction;
        let kind = self.kind.clone();
        let fixed_size = self.kind.fixed_size(structure);

        w::responsive(move |size| {
            let content = match &kind {
                ContextMenuKind::Message(menu) => menu
                    .view(theme, structure)
                    .map_el(ContextMenuMessage::Message),
                ContextMenuKind::Participant(menu) => menu
                    .view(theme, structure)
                    .map_el(ContextMenuMessage::Participant),
                ContextMenuKind::EmojiPicker(menu) => menu
                    .view(theme, structure)
                    .map_el(ContextMenuMessage::EmojiPicker),
            };

            // `position` is treated as a zero-size anchor: `resolve()`
            // places whichever side of `element_size` `direction` asks for
            // against it (e.g. `Position::Top` puts the menu's bottom
            // edge, horizontally centered, on `position`), snapped back
            // into the viewport if it would otherwise overflow.
            let anchor = Rectangle::new(position, iced::Size::ZERO);
            let viewport = Rectangle::new(Point::ORIGIN, size);
            let resolved = direction.resolve(anchor, element_size, 0.0, position, viewport, true);
            let (left, top) = (resolved.x, resolved.y);

            w::container(
                w::container(content)
                    .width(fixed_size.map_or(Shrink, |s| s.width.into()))
                    .height(fixed_size.map_or(Shrink, |s| s.height.into()))
                    .style(move |_| ContainerStyle {
                        background: Some(theme.solid_bg.into()),
                        border: Border {
                            color: theme.border.into(),
                            width: structure.border_thickness,
                            radius: structure.inner_border_radius.into(),
                        },
                        ..Default::default()
                    }),
            )
            .width(Fill)
            .height(Fill)
            .padding(Padding {
                top,
                left,
                right: 0.0,
                bottom: 0.0,
            })
        })
        .boxed()
    }
}
