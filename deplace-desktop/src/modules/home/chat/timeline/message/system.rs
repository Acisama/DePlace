use crate::common::*;
use chrono_tz::Tz;
use deplace_core::{
    formatting::format_message_long_date,
    settings::{DateFormat, HourFormat},
    timeline::event::system::{SystemEvent, SystemMessage},
};
use iced::Alignment;
use matrix_sdk_ui::timeline::MembershipChange;

use super::TimelineItemMessage;

pub fn render_system_event(
    event: &SystemEvent,
    theme: Theme,
    structure: Structure,
    is_hovered: bool,
    timezone: Tz,
    hour_format: HourFormat,
    date_format: DateFormat,
) -> Element<'static, TimelineItemMessage> {
    let icon = event.message().icon();
    let icon_color = event.message().icon_color(theme);

    let col_width = structure.chat_col_width();
    let text_size = structure.chat.text_size;

    let sender_name = move || event.sender().render_name_with_overlay(text_size);

    let content = render_system_message(event.message(), theme, structure, sender_name);
    let content = if is_hovered {
        w::row![
            content,
            w::text(format_message_long_date(
                event.timestamp(),
                timezone,
                hour_format,
                date_format,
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

fn render_system_message(
    message: &SystemMessage,
    theme: Theme,
    structure: Structure,
    sender_name: impl Fn() -> Element<'static, TimelineItemMessage>,
) -> Element<'static, TimelineItemMessage> {
    let text_size = structure.chat.text_size;

    if let SystemMessage::MembershipChange(change, subject) = message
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
        let mut children: Vec<Element<'static, TimelineItemMessage>> = vec![sender_name().boxed()];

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

    match message {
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
        SystemMessage::PolicyRuleServer => basic_text("changed the server's policy".to_string()),
        SystemMessage::PolicyRuleUser => basic_text("changed their policy".to_string()),
        SystemMessage::RoomAvatar { text, .. } => basic_text(text.to_string()),
        SystemMessage::RoomCanonicalAlias { text, .. } => basic_text(text.to_string()),
        SystemMessage::RoomCreate => basic_text("created the room".to_string()),
        SystemMessage::RoomEncryption => basic_text("enabled room encryption".to_string()),
        SystemMessage::RoomGuestAccess { text, .. } => basic_text(text.to_string()),
        SystemMessage::RoomHistoryVisibility { text, .. } => basic_text(text.to_string()),
        SystemMessage::RoomJoinRules { text, .. } => basic_text(text.to_string()),
        SystemMessage::RoomName { text, .. } => basic_text(text.to_string()),
        SystemMessage::RoomPinnedEvents => {
            basic_text("changed the room's pinned events".to_string())
        }
        SystemMessage::RoomPowerLevels => basic_text("changed the room's power levels".to_string()),
        SystemMessage::RoomServerAcl => basic_text("changed the room's server ACL".to_string()),
        SystemMessage::RoomThirdPartyInvite => {
            basic_text("changed the room's third party invite".to_string())
        }
        SystemMessage::RoomTombstone => basic_text("changed the room's tombstone".to_string()),
        SystemMessage::RoomTopic { text, .. } => basic_text(text.to_string()),
        SystemMessage::SpaceChild => basic_text("changed the space's child".to_string()),
        SystemMessage::SpaceParent => basic_text("changed the space's parent".to_string()),
    }
}
