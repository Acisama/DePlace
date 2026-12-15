use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

use matrix_sdk_ui::timeline::{
    EmbeddedEvent, InReplyToDetails, MsgLikeKind, TimelineDetails, TimelineItemContent,
};
use ruma::{OwnedEventId, RoomId, events::room::message::MessageType};

use crate::{Member, colors::DePlaceColor, member::ProfileStore, theme::Theme};

#[derive(Debug)]
pub struct ReplyToDetails {
    event_id: Arc<OwnedEventId>,
    event: TimelineDetails<ReplyEvent>,
}

impl ReplyToDetails {
    pub fn event_id(&self) -> Arc<OwnedEventId> {
        self.event_id.clone()
    }

    pub fn event(&self) -> &TimelineDetails<ReplyEvent> {
        &self.event
    }
}

// `TimelineDetails<T>` (matrix-sdk-ui) doesn't implement `Hash`, so this is
// hashed by hand instead of derived.
impl Hash for ReplyToDetails {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.event_id.hash(state);
        match &self.event {
            TimelineDetails::Unavailable => 0u8.hash(state),
            TimelineDetails::Pending => 1u8.hash(state),
            TimelineDetails::Ready(reply) => {
                2u8.hash(state);
                reply.sender.hash(state);
                reply.content.hash(state);
            }
            TimelineDetails::Error(_) => 3u8.hash(state),
        }
    }
}

#[derive(Debug)]
pub struct ReplyEvent {
    sender: Member,
    content: ReplyContent,
}

impl ReplyEvent {
    pub fn sender(&self) -> &Member {
        &self.sender
    }
    pub fn content(&self) -> ReplyContent {
        self.content.clone()
    }
}

#[derive(Debug, Clone, Hash)]
pub enum ReplyContent {
    Audio,
    Text(Arc<String>),
    System(Arc<String>),
    Error(Arc<String>),
    Emote(Arc<String>),
    Media,
    Location,
    Poll,
    Redacted,
    RtcNotification(Arc<String>),
    CallInvite,
}

impl ReplyContent {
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
            ReplyContent::Audio => Some(phosphor_svgs::icon::music_note::BOLD),
            ReplyContent::CallInvite => Some(phosphor_svgs::icon::phone::BOLD),
            ReplyContent::Emote(_) => None,
            ReplyContent::Error(_) => Some(phosphor_svgs::icon::warning::BOLD),
            ReplyContent::Location => Some(phosphor_svgs::icon::map_pin_line::BOLD),
            ReplyContent::Media => Some(phosphor_svgs::icon::image::BOLD),
            ReplyContent::Poll => Some(phosphor_svgs::icon::clipboard_text::BOLD),
            ReplyContent::Redacted => None,
            ReplyContent::RtcNotification(_) => Some(phosphor_svgs::icon::phone_call::BOLD),
            ReplyContent::System(_) => None,
            ReplyContent::Text(_) => None,
        }
    }

    pub fn text(&self) -> Arc<String> {
        match self {
            ReplyContent::Audio => Arc::new("Click to see audio".into()),
            ReplyContent::CallInvite => Arc::new("Call invite".into()),
            ReplyContent::Emote(e) => e.clone(),
            ReplyContent::Error(e) => e.clone(),
            ReplyContent::Location => Arc::new("Click to see location".into()),
            ReplyContent::Media => Arc::new("Click to see media".into()),
            ReplyContent::Poll => Arc::new("Click to see poll".into()),
            ReplyContent::Redacted => Arc::new("Redacted".into()),
            ReplyContent::RtcNotification(text) => text.clone(),
            ReplyContent::System(text) => text.clone(),
            ReplyContent::Text(text) => text.clone(),
        }
    }

    #[cfg(feature = "iced")]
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

const MAX_REPLY_PREVIEW_CHARS: usize = 500;

fn truncate_reply_text(body: &str) -> Arc<String> {
    if body.chars().count() <= MAX_REPLY_PREVIEW_CHARS {
        return Arc::new(body.to_string());
    }

    let mut truncated: String = body.chars().take(MAX_REPLY_PREVIEW_CHARS).collect();
    truncated.push('…');
    Arc::new(truncated)
}

pub(crate) fn get_reply_details(
    details: &InReplyToDetails,
    profile_store: &ProfileStore,
    room_id: &RoomId,
) -> Vec<ReplyToDetails> {
    let mut replies = Vec::new();

    let mut current_event = details.event.clone();
    let mut current_id = details.event_id.clone();

    loop {
        let ConvertTimelineReplyResult(next_opt, converted) =
            convert_timeline_reply(&current_event, profile_store, current_id, room_id);

        replies.push(converted);

        if let Some((next_event, next_id)) = next_opt {
            current_event = next_event;
            current_id = next_id;
        } else {
            break;
        }
    }

    replies
}

struct ConvertTimelineReplyResult(
    Option<(TimelineDetails<Box<EmbeddedEvent>>, OwnedEventId)>,
    ReplyToDetails,
);

fn convert_timeline_reply(
    event: &TimelineDetails<Box<EmbeddedEvent>>,
    profile_store: &ProfileStore,
    event_id: OwnedEventId,
    room_id: &RoomId,
) -> ConvertTimelineReplyResult {
    let embedded = match event {
        TimelineDetails::Error(e) => {
            return ConvertTimelineReplyResult(
                None,
                ReplyToDetails {
                    event_id: Arc::new(event_id),
                    event: TimelineDetails::Error(e.clone()),
                },
            );
        }
        TimelineDetails::Pending => {
            return ConvertTimelineReplyResult(
                None,
                ReplyToDetails {
                    event_id: Arc::new(event_id),
                    event: TimelineDetails::Pending,
                },
            );
        }
        TimelineDetails::Unavailable => {
            return ConvertTimelineReplyResult(
                None,
                ReplyToDetails {
                    event_id: Arc::new(event_id),
                    event: TimelineDetails::Unavailable,
                },
            );
        }
        TimelineDetails::Ready(emb) => emb,
    };

    let mut next_data = None;

    let content = match &embedded.content {
        TimelineItemContent::CallInvite => ReplyContent::CallInvite,
        TimelineItemContent::FailedToParseMessageLike { .. } => {
            ReplyContent::Error(Arc::new("Failed to parse message".to_string()))
        }
        TimelineItemContent::FailedToParseState { .. } => {
            ReplyContent::Error(Arc::new("Failed to parse state".to_string()))
        }
        TimelineItemContent::MembershipChange(_) => {
            ReplyContent::System(Arc::new("Membership change".to_string()))
        }
        TimelineItemContent::MsgLike(msglike) => {
            if let Some(details) = &msglike.in_reply_to {
                next_data = Some((details.event.clone(), details.event_id.clone()))
            }
            match &msglike.kind {
                MsgLikeKind::LiveLocation(_) => ReplyContent::Location,
                MsgLikeKind::Poll(_) => ReplyContent::Poll,
                MsgLikeKind::Message(msg) => match msg.msgtype() {
                    MessageType::Audio(_) => ReplyContent::Audio,
                    MessageType::Emote(content) => {
                        ReplyContent::Emote(truncate_reply_text(&content.body))
                    }
                    MessageType::File(_) | MessageType::Video(_) | MessageType::Image(_) => {
                        ReplyContent::Media
                    }
                    MessageType::Location(_) => ReplyContent::Location,
                    MessageType::Notice(content) => {
                        ReplyContent::Text(truncate_reply_text(&content.body))
                    }
                    MessageType::ServerNotice(content) => {
                        ReplyContent::Text(truncate_reply_text(&content.body))
                    }
                    MessageType::Text(content) => {
                        ReplyContent::Text(truncate_reply_text(&content.body))
                    }
                    MessageType::VerificationRequest(_) => {
                        ReplyContent::Text(Arc::new("Verification request".to_string()))
                    }
                    _ => ReplyContent::Error(Arc::new("Unknown message type".to_string())),
                },
                MsgLikeKind::Redacted => ReplyContent::Redacted,
                MsgLikeKind::Sticker(_) => ReplyContent::Media,
                MsgLikeKind::UnableToDecrypt(_) => {
                    ReplyContent::Error(Arc::new("Unable to decrypt".to_string()))
                }
                MsgLikeKind::Other(other) => {
                    ReplyContent::System(Arc::new(other.event_type().to_string()))
                }
            }
        }
        TimelineItemContent::OtherState(other) => {
            ReplyContent::System(Arc::new(other.state_key().to_string()))
        }
        TimelineItemContent::ProfileChange(_) => {
            ReplyContent::System(Arc::new("Profile change".to_string()))
        }
        TimelineItemContent::RtcNotification { call_intent, .. } => {
            ReplyContent::RtcNotification(if let Some(intent) = call_intent {
                Arc::new(format!("{} call", intent))
            } else {
                Arc::new("Call".to_string())
            })
        }
    };

    ConvertTimelineReplyResult(
        next_data,
        ReplyToDetails {
            event_id: Arc::new(event_id),
            event: TimelineDetails::Ready(ReplyEvent {
                sender: profile_store.get_member(room_id, &embedded.sender),
                content,
            }),
        },
    )
}
