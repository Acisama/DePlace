use deplace_core::{
    room::call::CallMember,
    timeline::{
        Timeline,
        event::{TimelineEventId, message::Message},
    },
};
use macros::iced_cache;
use message::{MessageContextMenu, MessageMessage};
use participant::{ParticipantContextMenu, ParticipantMessage, percent_to_amplitude};

use crate::common::*;

use super::Modifymessage;

mod message;
mod participant;

#[derive(Clone, Debug)]
pub enum ContextMenuMessage {
    Message(MessageMessage),
    Participant(ParticipantMessage),
}

pub enum ContextMenuAction {
    SetReplyingTo {
        item_id: TimelineEventId,
        room_id: Arc<OwnedRoomId>,
    },
    OpenModifyItem(Modifymessage),
    Run(Task<()>),
    SetIsEditing {
        item_id: TimelineEventId,
        room_id: Arc<OwnedRoomId>,
    },
}

#[iced_cache(Clone, Debug)]
pub struct ContextMenu {
    pub position: Point,
    #[hash]
    pub kind: ContextMenuKind,
}

impl ExtraHash for ContextMenu {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.position.x.to_bits().hash(state);
        self.position.y.to_bits().hash(state);
    }
}

#[derive(Clone, Debug, Hash)]
pub enum ContextMenuKind {
    Message(MessageContextMenu),
    /// One call participant: their playback volume and mute state.
    Participant(Box<ParticipantContextMenu>),
}

impl ContextMenuKind {
    pub fn call_participant(room: DePlaceRoom, member: CallMember, own_device: bool) -> Self {
        Self::Participant(Box::new(ParticipantContextMenu::new(
            room, member, own_device,
        )))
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
                        iced::clipboard::write((*text).clone()).map(|_| ()),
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
        const SIZE: f32 = 200.0;

        let theme = theme();
        let structure = structure();

        let position = self.position;
        let kind = self.kind.clone();

        w::responsive(move |size| {
            let content = match &kind {
                ContextMenuKind::Message(menu) => menu
                    .view(theme, structure)
                    .map_el(ContextMenuMessage::Message),
                ContextMenuKind::Participant(menu) => menu
                    .view(theme, structure)
                    .map_el(ContextMenuMessage::Participant),
            };

            let left = position.x.min(size.width - SIZE).max(0.0);
            let top = position.y.min(size.height - SIZE).max(0.0);

            w::container(w::container(content).style(move |_| ContainerStyle {
                background: Some(theme.solid_bg.into()),
                border: Border {
                    color: theme.border.into(),
                    width: structure.border_thickness,
                    radius: structure.inner_border_radius.into(),
                },
                ..Default::default()
            }))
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
