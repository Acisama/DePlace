use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

use matrix_sdk::media::{MediaRequestParameters, MediaThumbnailSettings, UniqueKey};
use matrix_sdk_ui::timeline::MsgLikeKind;
use ruma::{
    RoomId,
    events::room::{
        MediaSource,
        message::{FileInfo, MessageType, UrlPreview},
    },
};

use crate::{
    formatting::{format_thumbnail_name, sanitize_filename},
    helpers::get_dimensions,
    media::{cache::Image, video::Video},
    rich_text::FormattedBody,
    state::AppState,
    structure::Structure,
    thumbnail_format,
};

#[cfg(feature = "iced")]
use iced::advanced::image::Handle as ImageHandle;
#[cfg(not(feature = "iced"))]
pub type ImageHandle = ();

fn string_to_option(s: &str) -> Option<Arc<String>> {
    if s.is_empty() {
        None
    } else {
        Some(Arc::new(s.to_string()))
    }
}

#[derive(Debug)]
pub enum MessageContent {
    Audio,
    Emote {
        body: Option<Arc<String>>,
        formatted_body: Option<FormattedBody>,
    },
    Empty,
    File {
        caption: Option<Arc<String>>,
        formatted_caption: Option<FormattedBody>,
        filename: Arc<String>,
        source: MediaSource,
        info: Option<Box<FileInfo>>,
    },
    Image(Arc<ImageMessage>),
    Location,
    Notice {
        body: Option<Arc<String>>,
        formatted_body: Option<FormattedBody>,
    },
    ServerNotice {
        body: Option<Arc<String>>,
    },
    Text {
        body: Option<Arc<String>>,
        formatted_body: Option<FormattedBody>,
        // TODO: Show them
        _url_previews: Option<Vec<UrlPreview>>,
    },
    Video(Arc<VideoMessage>),
    VerificationRequest {
        body: Option<Arc<String>>,
        formatted_body: Option<FormattedBody>,
    },
    Sticker,
    Poll,
    Redacted,
    UnableToDecrypt,
    Other {
        event_type: Arc<String>,
    },
    LiveLocation,
}

impl MessageContent {
    pub(crate) fn from_msglike(value: &MsgLikeKind, room_id: &RoomId, state: &AppState) -> Self {
        let result = match value {
            MsgLikeKind::Message(msg) => match msg.msgtype() {
                MessageType::Audio(_) => MessageContent::Audio,
                MessageType::Emote(emote) => MessageContent::Emote {
                    body: string_to_option(&emote.body),
                    formatted_body: FormattedBody::new(
                        Some(&emote.body),
                        emote.formatted.as_ref(),
                        state.profile_store_ref(),
                        room_id,
                    ),
                },
                MessageType::File(file) => MessageContent::File {
                    caption: file.caption().map(|s| Arc::new(s.to_string())),
                    formatted_caption: FormattedBody::new(
                        file.caption(),
                        file.formatted_caption(),
                        state.profile_store_ref(),
                        room_id,
                    ),
                    filename: Arc::new(sanitize_filename(file.filename())),
                    source: file.source.clone(),
                    info: file.info.clone(),
                },
                MessageType::Image(image) => {
                    let structure = Structure::default();
                    let (width, height) = get_dimensions(
                        image.info.as_ref().map(|i| (i.width, i.height)),
                        structure.chat.max_media_height,
                        structure.chat.max_media_width,
                        10.0,
                        structure.chat.text_size * 2.0,
                    );

                    let parameters = MediaRequestParameters {
                        source: image.source.clone(),
                        format: thumbnail_format(width as u64, height as u64),
                    };

                    let filename = sanitize_filename(image.filename());

                    let thumbnail = image.info.as_ref().and_then(|info| {
                        let source = info.thumbnail_source.as_ref()?;

                        let (width, height) = get_dimensions(
                            info.thumbnail_info.as_ref().map(|i| (i.width, i.height)),
                            structure.chat.max_media_height,
                            structure.chat.max_media_width,
                            10.0,
                            structure.chat.text_size * 2.0,
                        );
                        let width_u = width as u32;
                        let height_u = height as u32;

                        Some(state.image_cache().get(
                            &MediaRequestParameters {
                                source: source.clone(),
                                format: matrix_sdk::media::MediaFormat::Thumbnail(
                                    MediaThumbnailSettings::new(width_u.into(), height_u.into()),
                                ),
                            },
                            None,
                            (width_u, height_u),
                            &format_thumbnail_name(&filename, width_u, height_u),
                        ))
                    });

                    let size = image
                        .info
                        .as_ref()
                        .and_then(|info| info.size.map(|u| u.into()));

                    let dp_image = state.image_cache().get(
                        &parameters,
                        size,
                        (width as u32, height as u32),
                        &filename,
                    );

                    MessageContent::Image(Arc::new(ImageMessage {
                        caption: image.caption().map(|s| s.to_string()),
                        formatted_caption: FormattedBody::new(
                            image.caption(),
                            image.formatted_caption(),
                            state.profile_store_ref(),
                            room_id,
                        ),
                        #[cfg(feature = "iced")]
                        blur_preview: image.info.as_ref().and_then(|info| {
                            use crate::helpers::{blurhash_to_image, thumbhash_to_image};

                            info.thumbhash
                                .as_ref()
                                .map(thumbhash_to_image)
                                .unwrap_or_else(|| {
                                    info.blurhash.as_ref().and_then(|b| blurhash_to_image(b))
                                })
                        }),

                        thumbnail: thumbnail.unwrap_or(dp_image.clone()),
                        image: dp_image,
                    }))
                }
                MessageType::Location(_) => MessageContent::Location,
                MessageType::Notice(notice) => MessageContent::Notice {
                    body: string_to_option(&notice.body),
                    formatted_body: FormattedBody::new(
                        Some(&notice.body),
                        notice.formatted.as_ref(),
                        state.profile_store_ref(),
                        room_id,
                    ),
                },
                MessageType::ServerNotice(server_notice) => MessageContent::ServerNotice {
                    body: string_to_option(&server_notice.body),
                },
                MessageType::Text(text) => MessageContent::Text {
                    body: string_to_option(&text.body),
                    formatted_body: FormattedBody::new(
                        Some(&text.body),
                        text.formatted.as_ref(),
                        state.profile_store_ref(),
                        room_id,
                    ),
                    _url_previews: text.url_previews.clone(),
                },
                MessageType::VerificationRequest(request) => MessageContent::VerificationRequest {
                    body: string_to_option(&request.body),
                    formatted_body: FormattedBody::new(
                        Some(&request.body),
                        request.formatted.as_ref(),
                        state.profile_store_ref(),
                        room_id,
                    ),
                },
                MessageType::Video(video) => {
                    let structure = Structure::default();
                    let (width, height) = get_dimensions(
                        video.info.as_ref().map(|i| (i.width, i.height)),
                        structure.chat.max_media_height,
                        structure.chat.max_media_width,
                        10.0,
                        structure.chat.text_size * 2.0,
                    );

                    // A video plays the whole file, so its request must name the
                    // file as well. The download reports its progress under this
                    // exact key, which is how the player finds it.
                    let parameters = MediaRequestParameters {
                        source: video.source.clone(),
                        format: matrix_sdk::media::MediaFormat::File,
                    };

                    let filename = sanitize_filename(video.filename());

                    let thumbnail = video.info.as_ref().and_then(|info| {
                        let source = info.thumbnail_source.as_ref()?;

                        let (width, height) = get_dimensions(
                            info.thumbnail_info.as_ref().map(|i| (i.width, i.height)),
                            structure.chat.max_media_height,
                            structure.chat.max_media_width,
                            10.0,
                            structure.chat.text_size * 2.0,
                        );
                        let width_u = width as u32;
                        let height_u = height as u32;

                        Some(state.image_cache().get(
                            &MediaRequestParameters {
                                source: source.clone(),
                                format: matrix_sdk::media::MediaFormat::Thumbnail(
                                    MediaThumbnailSettings::new(width_u.into(), height_u.into()),
                                ),
                            },
                            None,
                            (width_u, height_u),
                            &format_thumbnail_name(&filename, width_u, height_u),
                        ))
                    });

                    let size = video
                        .info
                        .as_ref()
                        .and_then(|info| info.size.map(|u| u.into()));

                    let dp_video = state.video_cache().get(
                        &parameters,
                        size,
                        (width as u32, height as u32),
                        &filename,
                    );

                    MessageContent::Video(Arc::new(VideoMessage {
                        caption: video.caption().map(|s| s.to_string()),
                        formatted_caption: FormattedBody::new(
                            video.caption(),
                            video.formatted_caption(),
                            state.profile_store_ref(),
                            room_id,
                        ),
                        #[cfg(feature = "iced")]
                        blur_preview: video.info.as_ref().and_then(|info| {
                            use crate::helpers::{blurhash_to_image, thumbhash_to_image};

                            info.thumbhash
                                .as_ref()
                                .map(thumbhash_to_image)
                                .unwrap_or_else(|| {
                                    info.blurhash.as_ref().and_then(|b| blurhash_to_image(b))
                                })
                        }),

                        is_encrypted: matches!(&video.source, MediaSource::Encrypted(_)),
                        cached: state
                            .video_cache()
                            .extra()
                            .is_cached(&parameters.unique_key()),

                        thumbnail,
                        video: dp_video,
                    }))
                }
                other => MessageContent::Other {
                    event_type: Arc::new(other.msgtype().to_string()),
                },
            },
            MsgLikeKind::LiveLocation(_) => MessageContent::LiveLocation,
            MsgLikeKind::Other(other) => MessageContent::Other {
                event_type: Arc::new(other.event_type().to_string()),
            },
            MsgLikeKind::Poll(_) => MessageContent::Poll,
            MsgLikeKind::Sticker(_) => MessageContent::Sticker,
            MsgLikeKind::UnableToDecrypt(_) => MessageContent::UnableToDecrypt,
            MsgLikeKind::Redacted => MessageContent::Redacted,
        };

        if matches!(&result, MessageContent::Text { body, .. } | MessageContent::Emote { body, .. } if body.is_none())
        {
            return MessageContent::Empty;
        }
        result
    }
}

// `MediaSource`/`FileInfo` (ruma) don't implement `Hash`, so this is hashed
// by hand instead of derived. `info` is intentionally left out: it's
// metadata (dimensions, mime type, byte size) that never changes
// independently of the `source`/`filename` it describes.
impl Hash for MessageContent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            MessageContent::Emote {
                body,
                formatted_body,
            }
            | MessageContent::Notice {
                body,
                formatted_body,
            }
            | MessageContent::VerificationRequest {
                body,
                formatted_body,
            } => {
                body.hash(state);
                formatted_body.hash(state);
            }
            MessageContent::Text {
                body,
                formatted_body,
                ..
            } => {
                body.hash(state);
                formatted_body.hash(state);
            }
            MessageContent::ServerNotice { body } => body.hash(state),
            MessageContent::File {
                caption,
                formatted_caption,
                filename,
                source,
                info: _,
            } => {
                caption.hash(state);
                formatted_caption.hash(state);
                filename.hash(state);
                media_source_uri(source).hash(state);
            }
            MessageContent::Other { event_type } => event_type.hash(state),
            MessageContent::Audio | MessageContent::Empty => {}
            MessageContent::Image(image) => image.hash(state),

            MessageContent::Video(video) => video.hash(state),

            MessageContent::Location
            | MessageContent::Sticker
            | MessageContent::Poll
            | MessageContent::Redacted
            | MessageContent::UnableToDecrypt
            | MessageContent::LiveLocation => {}
        }
    }
}

fn media_source_uri(source: &MediaSource) -> &str {
    match source {
        MediaSource::Plain(uri) => uri.as_str(),
        MediaSource::Encrypted(file) => file.url.as_str(),
    }
}

impl MessageContent {
    pub fn copyable_text(&self) -> Option<Arc<String>> {
        match self {
            MessageContent::Audio => None,
            MessageContent::Emote { body, .. } => body.clone(),
            MessageContent::Empty => None,
            MessageContent::File { caption, .. } => caption.clone(),
            MessageContent::Image { .. } => None,
            MessageContent::Location => None,
            MessageContent::Notice { body, .. } => body.clone(),
            MessageContent::ServerNotice { body } => body.clone(),
            MessageContent::Text { body, .. } => body.clone(),
            MessageContent::Video { .. } => None,
            MessageContent::VerificationRequest { body, .. } => body.clone(),
            MessageContent::Sticker => None,
            MessageContent::Poll => None,
            MessageContent::Redacted => None,
            MessageContent::UnableToDecrypt => None,
            MessageContent::Other { .. } => None,
            MessageContent::LiveLocation => None,
        }
    }
}

#[derive(Debug)]
pub struct ImageMessage {
    caption: Option<String>,
    formatted_caption: Option<FormattedBody>,

    #[cfg(feature = "iced")]
    blur_preview: Option<ImageHandle>,

    thumbnail: Image,
    image: Image,
}

impl Hash for ImageMessage {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.caption.hash(state);
        self.image.parameters_key().hash(state);
        self.thumbnail.parameters_key().hash(state);
    }
}

impl ImageMessage {
    pub fn caption(&self) -> &Option<String> {
        &self.caption
    }

    pub fn formatted_caption(&self) -> &Option<FormattedBody> {
        &self.formatted_caption
    }

    pub fn thumbnail(&self) -> &Image {
        &self.thumbnail
    }

    pub fn image(&self) -> &Image {
        &self.image
    }

    #[cfg(feature = "iced")]
    pub fn blur_preview(&self) -> &Option<ImageHandle> {
        &self.blur_preview
    }
}

#[derive(Debug)]
pub struct VideoMessage {
    caption: Option<String>,
    formatted_caption: Option<FormattedBody>,

    #[cfg(feature = "iced")]
    blur_preview: Option<ImageHandle>,
    thumbnail: Option<Image>,

    video: Video,

    is_encrypted: bool,
    cached: bool,
}

impl Hash for VideoMessage {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.caption.hash(state);
        self.video.parameters_key().hash(state);
        self.thumbnail
            .as_ref()
            .map(|t| t.parameters_key())
            .hash(state);
    }
}

impl VideoMessage {
    pub fn caption(&self) -> &Option<String> {
        &self.caption
    }

    pub fn formatted_caption(&self) -> &Option<FormattedBody> {
        &self.formatted_caption
    }

    #[cfg(feature = "iced")]
    pub fn blur_preview(&self) -> &Option<ImageHandle> {
        &self.blur_preview
    }

    pub fn thumbnail(&self) -> &Option<Image> {
        &self.thumbnail
    }

    pub fn video(&self) -> &Video {
        &self.video
    }

    pub fn is_encrypted(&self) -> bool {
        self.is_encrypted
    }

    pub fn cached(&self) -> bool {
        self.cached
    }
}
