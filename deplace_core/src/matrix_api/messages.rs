use matrix_sdk_ui::timeline::{AttachmentSource, TimelineEventItemId};
use std::{io::Cursor, sync::Arc};

use ego_tree::NodeRef;
use image::ImageReader;
use matrix_sdk::{
    attachment::{AttachmentInfo, BaseFileInfo, BaseImageInfo, BaseVideoInfo, Thumbnail},
    room::edit::EditedContent,
    send_queue::RoomSendQueueUpdate,
};
use mime_guess::mime;
use ruma::{
    OwnedEventId, OwnedTransactionId, OwnedUserId,
    events::{
        AnyMessageLikeEventContent, Mentions,
        room::message::{
            Relation, RoomMessageEventContent, RoomMessageEventContentWithoutRelation,
        },
    },
};
use scraper::{Html, Node};
use tokio::sync::{broadcast::error::RecvError, watch};
use url::Url;

use crate::{Shared, timeline::Timeline};

use super::attachments::MatrixAttachment;

/// Where a queued attachment upload currently stands.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum AttachmentUploadStatus {
    #[default]
    Queued,
    Progress {
        current: usize,
        total: usize,
    },
    Done,
    Failed,
}

#[derive(Clone)]
pub struct AttachmentUpload {
    status: Arc<Shared<AttachmentUploadStatus>>,
    wake: watch::Receiver<()>,
}

impl std::fmt::Debug for AttachmentUpload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AttachmentUpload {{ status: {:?} }}", self.status.get())
    }
}

impl AttachmentUpload {
    pub fn status(&self) -> Arc<AttachmentUploadStatus> {
        self.status.get()
    }

    pub fn watch(&self) -> watch::Receiver<()> {
        self.wake.clone()
    }
}

impl Timeline {
    pub async fn send_message(&self, html: String, replies_to: Option<OwnedEventId>) -> bool {
        let mut mentions = Mentions::default();

        let (body, formatted_body, _urls) = process_string_to_message(&html, &mut mentions);

        if body.is_empty() || &body == "\n" {
            tracing::warn!("Body is empty, not committing message");
            return false;
        }

        let mut message_content = if let Some(formatted_body) = formatted_body {
            RoomMessageEventContent::text_html(body, formatted_body)
        } else {
            RoomMessageEventContent::text_plain(body)
        };
        message_content.mentions = Some(mentions);

        if let Some(reply_to_id) = replies_to {
            message_content.relates_to = Some(Relation::Reply(
                matrix_sdk::ruma::events::relation::Reply::with_event_id(reply_to_id),
            ));
        }

        let content = AnyMessageLikeEventContent::RoomMessage(message_content);
        match self.send(content).await {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("Failed to send message: {:?}", e);
                false
            }
        }
    }

    pub fn spawn_message_send(&self, html: String, replies_to: Option<OwnedEventId>) {
        let clone = self.clone();
        self.inner
            .handle
            .spawn(async move { clone.send_message(html, replies_to).await });
    }

    pub async fn send_deplace_attachment(
        &self,
        attachment: MatrixAttachment,
        replies_to: Option<OwnedEventId>,
        txn_id: Option<OwnedTransactionId>,
    ) -> Option<OwnedTransactionId> {
        let size = attachment.data.len() as u32;
        let mime_type = attachment.mime_type.clone();
        let data = attachment.data.clone();
        let source_path = attachment.source_path.clone();
        let probe_start = std::time::Instant::now();
        let (info, thumbnail) = tokio::task::spawn_blocking(move || match mime_type.type_() {
            mime::IMAGE => {
                let img = ImageReader::new(Cursor::new(&data))
                    .with_guessed_format()
                    .ok()
                    .and_then(|r| r.decode().ok());

                let dimensions = img.as_ref().map(|i| (i.width(), i.height()));

                let bh = img.as_ref().and_then(|img| {
                    let thumb = img.thumbnail(64, 64);
                    let rgba = thumb.to_rgba8();
                    blurhash::encode(4, 3, rgba.width(), rgba.height(), &rgba).ok()
                });

                let info = BaseImageInfo {
                    width: dimensions.map(|(w, _)| w.into()),
                    height: dimensions.map(|(_, h)| h.into()),
                    size: Some(size.into()),
                    blurhash: bh,
                    is_animated: None,
                };

                (AttachmentInfo::Image(info), None)
            }
            mime::VIDEO => {
                let metadata = super::video_info::probe_video(
                    &data,
                    source_path.as_deref(),
                    &format!(".{}", mime_type.subtype()),
                );

                let thumbnail = metadata.thumbnail_jpeg.map(|jpeg| {
                    (
                        jpeg,
                        metadata.thumbnail_width.unwrap_or_default().into(),
                        metadata.thumbnail_height.unwrap_or_default().into(),
                    )
                });

                let info = BaseVideoInfo {
                    height: metadata.height.map(Into::into),
                    width: metadata.width.map(Into::into),
                    size: Some(size.into()),
                    blurhash: metadata.blurhash,
                    duration: metadata.duration,
                };

                (AttachmentInfo::Video(info), thumbnail)
            }
            _ => (
                AttachmentInfo::File(BaseFileInfo {
                    size: Some(size.into()),
                }),
                None,
            ),
        })
        .await
        .ok()?;

        tracing::info!(
            filename = %attachment.filename,
            size,
            probe_ms = probe_start.elapsed().as_millis() as u64,
            has_thumbnail = thumbnail.is_some(),
            "attachment metadata prepared"
        );

        let thumbnail = thumbnail.map(|(data, width, height)| Thumbnail {
            size: u32::try_from(data.len()).unwrap_or(u32::MAX).into(),
            data,
            content_type: mime::IMAGE_JPEG,
            width,
            height,
        });

        let txn_id = txn_id.unwrap_or_else(ruma::TransactionId::new);

        let config = matrix_sdk_ui::timeline::AttachmentConfig {
            txn_id: Some(txn_id.clone()),
            info: Some(info),
            thumbnail,
            caption: None,
            in_reply_to: replies_to,
            mentions: None,
            extra_content: None,
        };

        tracing::debug!(filename = %attachment.filename, size, "queuing attachment for upload");

        // Media upload progress must be opted in client-wide.
        self.room()
            .client()
            .send_queue()
            .enable_upload_progress(true);

        let queue_start = std::time::Instant::now();
        if let Err(e) = self
            .send_attachment(
                AttachmentSource::Data {
                    bytes: attachment.data.into(),
                    filename: attachment.filename,
                },
                attachment.mime_type,
                config,
            )
            .use_send_queue()
            .await
        {
            tracing::warn!("Failed to send attachment: {:?}", e);
            return None;
        }

        tracing::info!(
            size,
            queue_ms = queue_start.elapsed().as_millis() as u64,
            "attachment queued successfully"
        );

        Some(txn_id)
    }

    pub fn spawn_attachment_send(
        &self,
        attachment: MatrixAttachment,
        replies_to: Option<OwnedEventId>,
        txn_id: Option<OwnedTransactionId>,
    ) {
        let clone = self.clone();
        self.inner.handle.spawn(async move {
            clone
                .send_deplace_attachment(attachment, replies_to, txn_id)
                .await
        });
    }

    pub fn spawn_attachment_upload(
        &self,
        attachment: MatrixAttachment,
        replies_to: Option<OwnedEventId>,
    ) -> AttachmentUpload {
        let status = Arc::new(Shared::new(AttachmentUploadStatus::Queued));
        let (wake_tx, wake_rx) = watch::channel(());

        let handle = AttachmentUpload {
            status: status.clone(),
            wake: wake_rx,
        };

        let fail = {
            let status = status.clone();
            let wake_tx = wake_tx.clone();
            move || {
                status.set(AttachmentUploadStatus::Failed);
                wake_tx.send(()).ok();
            }
        };

        let timeline = self.clone();
        self.inner.handle.spawn(async move {
            let queue = timeline.room().send_queue();

            let (_echoes, mut rx) = match queue.subscribe().await {
                Ok(subscribed) => subscribed,
                Err(e) => {
                    tracing::warn!("Failed to subscribe to send queue: {}", e);
                    fail();
                    return;
                }
            };

            let txn_id = match timeline
                .send_deplace_attachment(attachment, replies_to, None)
                .await
            {
                Some(txn_id) => txn_id,
                None => {
                    fail();
                    return;
                }
            };

            loop {
                match rx.recv().await {
                    Ok(RoomSendQueueUpdate::MediaUpload {
                        related_to,
                        progress,
                        ..
                    }) if related_to == txn_id => {
                        status.change(|s| {
                            let previous = match s {
                                AttachmentUploadStatus::Progress { current, .. } => *current,
                                _ => 0,
                            };
                            *s = AttachmentUploadStatus::Progress {
                                current: progress.current.max(previous),
                                total: progress.total,
                            };
                        });
                        wake_tx.send(()).ok();

                        if progress.total > 0 && progress.current >= progress.total {
                            status.set(AttachmentUploadStatus::Done);
                            wake_tx.send(()).ok();
                            return;
                        }
                    }
                    Ok(RoomSendQueueUpdate::SentEvent { transaction_id, .. })
                        if transaction_id == txn_id =>
                    {
                        status.set(AttachmentUploadStatus::Done);
                        wake_tx.send(()).ok();
                        return;
                    }
                    Ok(RoomSendQueueUpdate::SendError {
                        transaction_id,
                        error,
                        ..
                    }) if transaction_id == txn_id => {
                        tracing::warn!("Attachment upload failed: {}", error);
                        fail();
                        return;
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(n)) => {
                        tracing::warn!("Missed {n} send queue updates for an upload");
                    }
                    Err(_) => {
                        fail();
                        return;
                    }
                }
            }
        });

        handle
    }

    pub async fn edit_message(&self, message: OwnedEventId, html: String) -> bool {
        if html.is_empty() || &html == "\n" {
            tracing::warn!("Body is empty, not committing message");
            return false;
        }

        let body =
            EditedContent::RoomMessage(RoomMessageEventContentWithoutRelation::text_plain(html));

        match self
            .edit(
                &matrix_sdk_ui::timeline::TimelineEventItemId::EventId(message),
                body,
            )
            .await
        {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("Failed to edit message: {:?}", e);
                false
            }
        }
    }

    pub fn spawn_message_edit(&self, message: OwnedEventId, html: String) {
        let clone = self.clone();
        self.inner
            .handle
            .spawn(async move { clone.edit_message(message, html).await });
    }

    pub fn spawn_reaction_toggle(&self, item_id: Arc<TimelineEventItemId>, reaction: Arc<String>) {
        let clone = self.clone();
        self.inner
            .handle
            .spawn(async move { clone.toggle_reaction(&item_id, reaction.as_ref()).await });
    }

    //     pub fn spawn_sending_stuff(
    //         &self,
    //         text: Option<String>,
    //         replying_to: Option<Arc<OwnedEventId>>,
    //         attachment: Vec<MatrixAttachment>,
    //     ) {
    //         let clone = self.clone();
    //         self.inner.handle.spawn(async move {
    //             let mut tasks = Vec::new();
    //
    //             for attachment in attachment {
    //
    //             }
    //         });
    //     }
}

fn process_string_to_message(
    html: &str,
    mentions: &mut Mentions,
) -> (String, Option<String>, Vec<Url>) {
    let fragment = Html::parse_fragment(html);

    let mut body = String::new();
    let mut formatted_body = String::new();
    let mut urls = Vec::new();

    for node in fragment.tree.root().children() {
        walk_node(node, mentions, &mut body, &mut formatted_body, &mut urls);
    }

    let formatted_body = (formatted_body != body).then_some(formatted_body);

    (body, formatted_body, urls)
}

fn walk_node(
    node: NodeRef<'_, Node>,
    mentions: &mut Mentions,
    body: &mut String,
    formatted: &mut String,
    urls: &mut Vec<Url>,
) {
    match node.value() {
        Node::Text(text) => {
            let content = text.text.replace("\u{a0}", " ");
            body.push_str(&content);
            formatted.push_str(&content);
        }
        Node::Element(elem) => {
            if let Some(url) = elem.attr("data-url") {
                let display_text = extract_text(node);

                body.push_str(&display_text);
                formatted.push_str(&format!("<a href=\"{}\">{}</a>", url, display_text));
                if let Ok(parsed) = Url::parse(url) {
                    urls.push(parsed);
                }
                return;
            }
            if let Some(data_type) = elem.attr("data-type")
                && let Some(id) = elem.attr("data-id")
            {
                let display_text = extract_text(node).trim_start_matches('@').to_string();

                if data_type == "room_mention" {
                    body.push_str("#room");
                    mentions.room = true;
                    formatted.push_str(&format!(
                        "<a href=\"https://matrix.to/#/{}\">{}</a>",
                        id, display_text
                    ));
                } else if data_type == "user_mention" {
                    if let Ok(user_id) = OwnedUserId::try_from(id) {
                        mentions.user_ids.insert(user_id);
                    } else {
                        tracing::warn!("Invalid user ID in mention: {id}");
                    }

                    body.push_str(&display_text);
                    formatted.push_str(&format!(
                        "<a href=\"https://matrix.to/#/{}\">{}</a>",
                        id, display_text
                    ));
                }
                return;
            }

            match elem.name() {
                "html" | "body" => {
                    for child in node.children() {
                        walk_node(child, mentions, body, formatted, urls);
                    }
                }
                "br" => {
                    body.push('\n');
                    formatted.push_str("<br>");
                }
                other => tracing::warn!("Unknown element: {other}; {:?}", elem),
            }
        }
        _ => {}
    }
}

fn extract_text(node: NodeRef<'_, Node>) -> String {
    let mut text = String::new();
    for child in node.children() {
        if let Node::Text(t) = child.value() {
            text.push_str(&t.text);
        } else {
            text.push_str(&extract_text(child));
        }
    }
    text
}
