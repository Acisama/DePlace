use crate::{
    common::*,
    components::profile::{OpenMediaOverlayExt, OpenProfileOverlayExt},
    modules::home::overlay::OverlayMediaType,
};
use std::fmt::Debug;

use chrono_tz::Tz;
use deplace_core::{
    formatting::format_date_divider,
    rich_text::Mention,
    settings::{DataSizeUnit, DateFormat, HourFormat},
    timeline::event::{TimelineEvent, message::Message},
};
use iced::Alignment;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk_ui::timeline::TimelineEventItemId;

mod content;
mod render;
mod system;

pub use render::render_message;
use render::{render_event_with_buttons, render_rtc_notification, render_timeline_start};
use system::render_system_event;

/// The message an item in the timeline can receive
#[derive(Debug, Clone)]
pub enum TimelineItemMessage {
    None,
    JoinCall,
    EventEnter(Rectangle),
    EventExit,
    MediaMouseEnter,
    MediaMouseLeave,
    ToggleVideoPause(Arc<iced_video_player::Video>),
    EditAction(w::text_editor::Action),
    SubmitEdit,
    CancelEdit,
    OpenProfileOverlay {
        member: Member,
        bounds: Rectangle,
    },
    HelpHover(Option<HelpKey>),
    OpenPinMenu {
        event_id: Arc<OwnedEventId>,
        message: Arc<Message>,
        is_pinned: bool,
    },
    OpenDeleteMenu(Arc<Message>),
    Mention(Mention),
    LinkClick(String),
    OpenMediaOverlay(OverlayMediaType),
    ToggleReaction {
        reaction: Arc<String>,
        identifier: Arc<TimelineEventItemId>,
    },
    DownloadFile {
        source: MediaSource,
        file_name: Arc<String>,
    },
    CopyText(Arc<String>),
    MessageReplyPressed(Arc<OwnedEventId>),
}

impl OpenProfileOverlayExt for TimelineItemMessage {
    fn open_profile(member: Member, bounds: Rectangle) -> Self {
        Self::OpenProfileOverlay { member, bounds }
    }
}

impl OpenMediaOverlayExt for TimelineItemMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        Self::OpenMediaOverlay(media)
    }
}

impl HelpOverMessage for TimelineItemMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        TimelineItemMessage::HelpHover(help)
    }
}

pub enum TimelineItemAction {
    HoverEntered(Rectangle),
    HoverExited,
    MediaHoverEntered,
    MediaHoverExited,
    OpenProfileOverlay {
        member: Member,
        bounds: Rectangle,
    },
    HelpHover(Option<HelpKey>),
    OpenPinMenu {
        event_id: Arc<OwnedEventId>,
        message: Arc<Message>,
        is_pinned: bool,
    },
    OpenDeleteMenu(Arc<Message>),
    Mention(Mention),
    LinkClick(String),
    OpenMediaOverlay(OverlayMediaType),
    ToggleReaction {
        reaction: Arc<String>,
        identifier: Arc<TimelineEventItemId>,
    },
    DownloadFile {
        source: MediaSource,
        filename: Arc<String>,
    },
    CopyText(Arc<String>),
    JoinCall,
    SubmitEdit,
    CancelEdit,
    MessageReplyPressed(Arc<OwnedEventId>),
    EditAction(w::text_editor::Action),
}

pub trait MessageUpdateExt {
    fn update(&self, message: TimelineItemMessage) -> Option<TimelineItemAction>;
}

impl MessageUpdateExt for TimelineEvent {
    fn update(&self, message: TimelineItemMessage) -> Option<TimelineItemAction> {
        match message {
            TimelineItemMessage::MessageReplyPressed(event_id) => {
                Some(TimelineItemAction::MessageReplyPressed(event_id))
            }
            TimelineItemMessage::JoinCall => Some(TimelineItemAction::JoinCall),
            TimelineItemMessage::DownloadFile { source, file_name } => {
                Some(TimelineItemAction::DownloadFile {
                    source,
                    filename: file_name,
                })
            }
            TimelineItemMessage::ToggleReaction {
                reaction,
                identifier,
            } => Some(TimelineItemAction::ToggleReaction {
                reaction,
                identifier,
            }),
            TimelineItemMessage::None => None,
            TimelineItemMessage::OpenMediaOverlay(params) => {
                Some(TimelineItemAction::OpenMediaOverlay(params))
            }
            TimelineItemMessage::LinkClick(link) => Some(TimelineItemAction::LinkClick(link)),
            TimelineItemMessage::Mention(mention) => Some(TimelineItemAction::Mention(mention)),
            TimelineItemMessage::OpenPinMenu {
                event_id,
                message,
                is_pinned,
            } => Some(TimelineItemAction::OpenPinMenu {
                event_id,
                message,
                is_pinned,
            }),
            TimelineItemMessage::OpenDeleteMenu(message) => {
                Some(TimelineItemAction::OpenDeleteMenu(message))
            }
            TimelineItemMessage::HelpHover(help) => Some(TimelineItemAction::HelpHover(help)),
            TimelineItemMessage::OpenProfileOverlay { member, bounds } => {
                Some(TimelineItemAction::OpenProfileOverlay { member, bounds })
            }
            TimelineItemMessage::EditAction(action) => Some(TimelineItemAction::EditAction(action)),
            TimelineItemMessage::SubmitEdit => Some(TimelineItemAction::SubmitEdit),
            TimelineItemMessage::CancelEdit => Some(TimelineItemAction::CancelEdit),
            TimelineItemMessage::MediaMouseEnter => Some(TimelineItemAction::MediaHoverEntered),
            TimelineItemMessage::MediaMouseLeave => Some(TimelineItemAction::MediaHoverExited),
            TimelineItemMessage::EventEnter(bounds) => {
                Some(TimelineItemAction::HoverEntered(bounds))
            }
            TimelineItemMessage::EventExit => Some(TimelineItemAction::HoverExited),
            TimelineItemMessage::ToggleVideoPause(video) => {
                video.set_paused(!video.paused());
                None
            }
            TimelineItemMessage::CopyText(text) => Some(TimelineItemAction::CopyText(text)),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_event(
    event: &TimelineEvent,
    theme: Theme,
    structure: Structure,
    is_focused: bool,
    is_hovered: bool,
    media_hovered: bool,
    help_state: HelpState<HelpKey>,
    index: usize,
    room: &DePlaceRoom,
    editing_content: Option<&'static sweeten::text_editor::Content>,
    is_being_replied_to: bool,
    timezone: Tz,
    hour_format: HourFormat,
    date_format: DateFormat,
    data_size_unit: DataSizeUnit,
) -> iced::Element<'static, TimelineItemMessage> {
    let render_error_message = |text: String| {
        w::text(text)
            .color(theme.colors.error)
            .size(structure.chat.text_size)
            .boxed()
    };

    let gap = structure.small_gap;

    match event {
        TimelineEvent::DateDivider { date, .. } => w::row![
            w::container("")
                .width(Fill)
                .height(structure.divider_width)
                .style(move |_| ContainerStyle::default()
                    .background(theme.border)
                    .border(border::rounded(structure.divider_width / 2.0))),
            w::text(format_date_divider(*date, timezone)).color(theme.text.dim),
            w::container("")
                .width(Fill)
                .height(structure.divider_width)
                .style(move |_| ContainerStyle::default()
                    .background(theme.border)
                    .border(border::rounded(structure.divider_width / 2.0))),
        ]
        .align_y(Alignment::Center)
        .spacing(structure.small_gap)
        .boxed(),
        TimelineEvent::FailedToParseMessageLike(failed) => render_error_message(format!(
            "Failed to parse message like: event_type={:?}, error={:?}",
            failed.event_type(),
            failed.error()
        )),
        TimelineEvent::FailedToParseState(failed) => render_error_message(format!(
            "Failed to parse state: event_type={:?}, state_key={:?}, error={:?}",
            failed.event_type(),
            failed.state_key(),
            failed.error()
        )),
        TimelineEvent::ReadMarker => w::container(
            w::container(Space::new())
                .width(Fill)
                .height(structure.divider_width)
                .style(move |_| ContainerStyle::default().background(theme.accent)),
        )
        .padding(padding::vertical(structure.small_gap))
        .boxed(),
        TimelineEvent::TimelineStart => render_timeline_start(theme, structure, room),
        // Grouped system rows get their own design later.
        TimelineEvent::System { events, .. } if events.len() > 1 => w::container(
            w::text(format!("{} system messages", events.len()))
                .size(structure.chat.text_size)
                .color(theme.text.dim),
        )
        .padding(padding::vertical(structure.small_gap / 2.0))
        .boxed(),
        TimelineEvent::System {
            events,
            // TODO: Use this
            is_pinned: _,
        } => render_event_with_buttons(
            w::lazy(
                (
                    events[0].clone(),
                    is_hovered,
                    timezone,
                    hour_format,
                    date_format,
                ),
                move |(event, is_hovered, timezone, hour_format, date_format)| {
                    render_system_event(
                        event,
                        theme,
                        structure,
                        *is_hovered,
                        *timezone,
                        *hour_format,
                        *date_format,
                    )
                },
            ),
            structure,
            theme,
            is_hovered,
            false,
            false,
            false,
            gap,
        ),
        TimelineEvent::RtcNotification(notification) => render_event_with_buttons(
            render_rtc_notification(
                notification.as_ref(),
                theme,
                structure,
                timezone,
                hour_format,
            ),
            structure,
            theme,
            is_hovered,
            false,
            false,
            false,
            gap,
        ),
        TimelineEvent::Message {
            connect_next,
            connect_previous,
            ..
        } => render_event_with_buttons(
            w::lazy(
                (
                    event.clone(),
                    help_state,
                    index,
                    is_hovered,
                    media_hovered,
                    edit_gen(),
                    timezone,
                    hour_format,
                    date_format,
                    data_size_unit,
                ),
                move |(
                    event,
                    help_state,
                    index,
                    is_hovered,
                    media_hovered,
                    _edit_gen,
                    timezone,
                    hour_format,
                    date_format,
                    data_size_unit,
                )| {
                    let TimelineEvent::Message {
                        message,
                        show_header,
                        replies_to,
                        is_pinned,
                        extra_read_by,
                        ..
                    } = event
                    else {
                        return EMPTY_WIDGET.boxed();
                    };
                    render_message(
                        message,
                        extra_read_by,
                        *show_header,
                        replies_to,
                        *is_pinned,
                        editing_content.is_some() || is_being_replied_to,
                        *timezone,
                        *hour_format,
                        *date_format,
                        *data_size_unit,
                        theme,
                        structure,
                        false,
                        *help_state,
                        *index,
                        *is_hovered,
                        *media_hovered,
                        editing_content,
                    )
                },
            ),
            structure,
            theme,
            is_hovered,
            is_focused,
            *connect_previous,
            *connect_next,
            gap,
        ),
    }
}
