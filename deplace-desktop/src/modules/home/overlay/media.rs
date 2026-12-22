use crate::{
    common::*,
    components::{
        default_button,
        profile::OpenMediaOverlayExt,
        render_media::render_image,
        render_media_label, screen_share,
        video_controls::{video_controls, video_fallback},
    },
    modules::home::{DOWNLOAD_ICON, EXIT_FULLSCREEN_ICON},
};
use chrono_tz::Tz;
use deplace_core::{
    formatting::format_message_long_date,
    matrix_api::attachments::download_file_to_picked,
    media::cache::Image,
    screen_share::ScreenShareSlot,
    settings::{DataSizeUnit, DateFormat, HourFormat},
    timeline::event::{
        TimeStamp,
        message::content::{ImageMessage, VideoMessage},
    },
};
use iced::{Alignment, Length};
use macros::iced_cache;
use matrix_sdk::{
    media::{MediaFormat, MediaRequestParameters},
    ruma::events::room::MediaSource,
};
use matrix_sdk_ui::timeline::TimelineEventItemId;

#[derive(Debug, Clone)]
pub enum OverlayMediaType {
    Image {
        image: Arc<ImageMessage>,
        sender: Member,
        timestamp: TimeStamp,
        identifier: Arc<TimelineEventItemId>,
    },
    Avatar {
        image: Image,
        source: AnyProfile,
    },
    Video(Arc<VideoMessage>),
    /// Somebody in the call shares their screen, which keeps updating while it
    /// is shown here.
    ScreenShare(Arc<ScreenShareSlot>),
}

impl OverlayMediaType {
    pub fn image(
        image: Arc<ImageMessage>,
        sender: Member,
        timestamp: TimeStamp,
        identifier: Arc<TimelineEventItemId>,
    ) -> Self {
        OverlayMediaType::Image {
            image,
            sender,
            timestamp,
            identifier,
        }
    }

    pub fn avatar(image: Image, source: AnyProfile) -> Self {
        OverlayMediaType::Avatar { image, source }
    }

    pub fn video(video: Arc<VideoMessage>) -> Self {
        OverlayMediaType::Video(video)
    }

    pub fn screen_share(slot: Arc<ScreenShareSlot>) -> Self {
        OverlayMediaType::ScreenShare(slot)
    }

    /// Media that takes over the whole window while it is open.
    pub fn wants_fullscreen(&self) -> bool {
        matches!(
            self,
            OverlayMediaType::Video(_) | OverlayMediaType::ScreenShare(_)
        )
    }
}

impl Hash for OverlayMediaType {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            OverlayMediaType::Image { .. } => 0.hash(state),
            OverlayMediaType::Avatar { image, .. } => {
                1.hash(state);
                image.filename().hash(state);
                image.extension().hash(state);
            }
            OverlayMediaType::Video { .. } => 2.hash(state),
            OverlayMediaType::ScreenShare(slot) => {
                3.hash(state);
                slot.id().hash(state);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum MediaOverlayMessage {
    Close,
    HelpHover(Option<HelpKey>),
    LeaveFullscreen,
    OpenMediaOverlay(OverlayMediaType),
    DownloadFile {
        source: MediaSource,
        filename: String,
    },
}

impl HelpOverMessage for MediaOverlayMessage {
    fn help_over(help: Option<HelpKey>) -> Self {
        MediaOverlayMessage::HelpHover(help)
    }
}

impl OpenMediaOverlayExt for MediaOverlayMessage {
    fn open_media_overlay(media: OverlayMediaType) -> Self {
        MediaOverlayMessage::OpenMediaOverlay(media)
    }
}

pub enum MediaOverlayAction {
    Close,
    HelpHover(Option<HelpKey>),
    LeaveFullscreen,
    OpenMediaOverlay(OverlayMediaType),
    Run(Task<()>),
}

#[iced_cache(Debug, Clone)]
pub struct MediaOverlay {
    state: AppState,

    #[hash]
    media: OverlayMediaType,

    timezone: Receiver<Tz>,
    hour_format: Receiver<HourFormat>,
    date_format: Receiver<DateFormat>,
    data_size_unit: Receiver<DataSizeUnit>,
}

impl PartialEq for MediaOverlay {
    fn eq(&self, other: &Self) -> bool {
        matches!(
            (&self.media, &other.media),
            (
                OverlayMediaType::Image { .. },
                OverlayMediaType::Image { .. }
            ) | (
                OverlayMediaType::Avatar { .. },
                OverlayMediaType::Avatar { .. }
            ) | (
                OverlayMediaType::Video { .. },
                OverlayMediaType::Video { .. }
            ) | (
                OverlayMediaType::ScreenShare(_),
                OverlayMediaType::ScreenShare(_)
            )
        )
    }
}

impl ExtraHash for MediaOverlay {
    fn extra_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.timezone.borrow().hash(state);
        self.hour_format.borrow().hash(state);
        self.date_format.borrow().hash(state);
    }
}

impl MediaOverlay {
    pub fn new(state: &AppState, media: OverlayMediaType) -> Self {
        let settings = state.settings();

        let media = match media {
            OverlayMediaType::Avatar { image, source } => {
                let name = image
                    .filename()
                    .rsplit_once('_')
                    .map_or(image.filename(), |(id, _size)| id);

                let full = state.image_cache().get(
                    &MediaRequestParameters {
                        source: image.source().clone(),
                        format: MediaFormat::File,
                    },
                    None,
                    image.dimensions(),
                    name,
                );

                OverlayMediaType::Avatar {
                    image: full,
                    source,
                }
            }
            other => other,
        };

        Self {
            media,

            timezone: settings.timezone.watch(),
            hour_format: settings.hour_format.watch(),
            date_format: settings.date_format.watch(),
            data_size_unit: settings.data_size_unit.watch(),

            state: state.clone(),
        }
    }

    /// Whether the overlaid media fills the window itself, so callers can drive
    /// the window's fullscreen state along with opening and closing it.
    pub fn wants_fullscreen(&self) -> bool {
        self.media.wants_fullscreen()
    }
}

impl IcedWidget<MediaOverlayMessage, MediaOverlayAction> for MediaOverlay {
    fn update(&mut self, message: MediaOverlayMessage) -> Option<MediaOverlayAction> {
        match message {
            MediaOverlayMessage::LeaveFullscreen => Some(MediaOverlayAction::LeaveFullscreen),
            MediaOverlayMessage::HelpHover(help_key) => {
                Some(MediaOverlayAction::HelpHover(help_key))
            }
            MediaOverlayMessage::OpenMediaOverlay(media) => {
                Some(MediaOverlayAction::OpenMediaOverlay(media))
            }
            MediaOverlayMessage::Close => Some(MediaOverlayAction::Close),
            MediaOverlayMessage::DownloadFile { source, filename } => {
                let state = self.state.clone();
                Some(MediaOverlayAction::Run(Task::future(async move {
                    download_file_to_picked(source, filename, state).await
                })))
            }
        }
    }

    fn view(&self) -> Element<'static, MediaOverlayMessage> {
        let theme = theme();
        let structure = structure();

        let header = structure.header;

        let (image, header_content, filename, size) = match &self.media {
            OverlayMediaType::Video(message) => {
                return w::container(
                    video_controls(message.video().clone(), video_fallback(message, theme))
                        .fullscreen(true)
                        .on_fullscreen_toggle(MediaOverlayMessage::LeaveFullscreen),
                )
                .width(Fill)
                .height(Fill)
                .boxed();
            }
            OverlayMediaType::ScreenShare(slot) => {
                // The share keeps arriving, so the only control offered is the
                // way out
                return w::stack![
                    // A black background so that media that didn't fit the aspect ratio has
                    // black bars
                    w::container(screen_share(slot.clone(), 0.0.into()))
                        .width(Fill)
                        .height(Fill)
                        .colored_rounded(Color::BLACK, iced::border::Radius::from(0.0)),
                    w::container(
                        default_button(
                            phosphor_icon(EXIT_FULLSCREEN_ICON)
                                .size(header.icon_size)
                                .color(theme.text.normal)
                        )
                        .on_press(MediaOverlayMessage::LeaveFullscreen)
                    )
                    .width(Fill)
                    .height(Fill)
                    .padding(structure.gap)
                    .align_x(Alignment::End)
                    .align_y(Alignment::End)
                ]
                .boxed();
            }
            OverlayMediaType::Image {
                image,
                sender,
                timestamp,
                ..
            } => (
                image.image().clone(),
                w::row![
                    sender.render_icon(header.button_size),
                    w::column![
                        sender.render_name_still(structure.font_size),
                        w::text(format_message_long_date(
                            *timestamp,
                            *self.timezone.borrow(),
                            *self.hour_format.borrow(),
                            *self.date_format.borrow()
                        ))
                        .size(structure.small_font_size)
                        .color(theme.text.dim)
                    ]
                    .spacing(structure.small_gap / 4.0)
                ]
                .align_y(Alignment::Center)
                .spacing(structure.small_gap)
                .boxed(),
                image.image().filename().to_string(),
                image.image().size(),
            ),
            OverlayMediaType::Avatar { image, source } => (
                image.clone(),
                w::rich_text![
                    w::span("Avatar of ").color(theme.text.normal),
                    source.name_span()
                ]
                .size(structure.font_size)
                .boxed(),
                match image.extension() {
                    Some(extension) => format!("{}.{extension}", image.filename()),
                    None => image.filename().to_string(),
                },
                None,
            ),
        };

        w::column![
            floating_tile(
                theme,
                structure,
                w::row![
                    w::container(header_content).width(Length::FillPortion(1)),
                    w::container(render_media_label(
                        filename.clone(),
                        size,
                        *self.data_size_unit.borrow(),
                        structure.font_size
                    ))
                    .align_x(Alignment::Center)
                    .width(Length::FillPortion(1)),
                    w::row![
                        Space::new().width(Fill),
                        w::container(
                            animated_button(phosphor_icon(DOWNLOAD_ICON))
                                .padding(structure.small_gap / 2.0)
                                .style(
                                    ButtonStyle::default()
                                        .with_hovered_background(theme.solid_hover_bg)
                                        .standard_text_color(theme)
                                        .both_borders(border::rounded(
                                            structure.semi_large_border_radius()
                                        ))
                                )
                                .on_press(MediaOverlayMessage::DownloadFile {
                                    source: image.source().clone(),
                                    filename
                                })
                        )
                        .height(header.button_size)
                        .width(header.button_size),
                        w::container(
                            w::container(EMPTY_WIDGET)
                                .width(structure.divider_width)
                                .height(Fill)
                                .colored_rounded(theme.border, structure.divider_width / 2.0)
                        )
                        .padding(padding::vertical(structure.small_gap)),
                        close_button(
                            MediaOverlayMessage::Close,
                            header.button_size,
                            header.height
                        )
                    ]
                    .width(Length::FillPortion(1))
                    .spacing(structure.small_gap)
                    .align_y(Alignment::Center)
                ]
                .align_y(Alignment::Center)
                .height(Fill)
                .width(Fill)
            )
            .width(Fill)
            .padding(padding::left(header.button_padding()))
            .height(header.height),
            w::container(render_image(image.clone(),).fallback(Box::new(
                move |_radius, opacity| {
                    w::container(
                        w::container(
                            w::text("Media loading...")
                                .color(theme.text.dim.to_iced().scale_alpha(opacity))
                                .size(structure.large_font_size),
                        )
                        .style(move |_| ContainerStyle {
                            background: Some(theme.solid_bg.to_iced().scale_alpha(opacity).into()),
                            border: Border {
                                color: theme.border.into(),
                                width: structure.border_thickness,
                                radius: structure.inner_border_radius.into(),
                            },
                            ..Default::default()
                        })
                        .padding(structure.small_gap),
                    )
                    .width(Fill)
                    .height(Fill)
                    .center(Fill)
                    .boxed()
                }
            )))
            .width(Fill)
            .height(Fill)
            .center(Fill)
        ]
        .width(Fill)
        .height(Fill)
        .spacing(structure.gap)
        .boxed()
    }
}
