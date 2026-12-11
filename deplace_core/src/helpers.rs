use std::fmt::Display;

#[cfg(feature = "iced")]
use iced::advanced::image::Handle as ImageHandle;
use matrix_sdk::{
    Media,
    media::{MediaFormat, MediaRequestParameters},
};
use matrix_sdk_ui::timeline::MemberProfileChange;
#[cfg(feature = "iced")]
use ruma::serde::Base64;
use ruma::{
    UInt,
    events::{
        RedactContent, StateEventContentChange, StaticStateEventContent,
        room::{MediaSource, member::Change},
    },
    presence::PresenceState,
};

use crate::formatting::fit_dimensions;

pub trait MatrixClientExt {
    fn get_file_content(
        &self,
        source: MediaSource,
        use_cache: bool,
    ) -> impl std::future::Future<Output = matrix_sdk::Result<Vec<u8>>> + Send;
}

impl MatrixClientExt for Media {
    /// Convenience method to get the content of a file media source.
    async fn get_file_content(
        &self,
        source: MediaSource,
        use_cache: bool,
    ) -> matrix_sdk::Result<Vec<u8>> {
        self.get_media_content(
            &MediaRequestParameters {
                source,
                format: MediaFormat::File,
            },
            use_cache,
        )
        .await
    }
}

pub trait DisplayString {
    fn display_string(&self) -> String;
}

impl DisplayString for MemberProfileChange {
    fn display_string(&self) -> String {
        let mut changes = Vec::new();

        if let Some(Change { old, new }) = self.displayname_change() {
            if let Some(new) = new {
                if let Some(old) = old {
                    changes.push(format!(
                        "changed their display name from '{}' to '{}'",
                        old, new
                    ));
                } else {
                    changes.push(format!("set their display name to '{}'", new));
                }
            } else {
                changes.push("removed their display name".to_string());
            }
        }

        if let Some(Change { old, new }) = &self.avatar_url_change() {
            if new.is_some() && old.is_none() {
                changes.push("set their profile picture".to_string());
            } else if new.is_none() && old.is_some() {
                changes.push("removed their profile picture".to_string());
            } else {
                changes.push("changed their profile picture".to_string());
            }
        }

        changes.join(" and ")
    }
}

impl DisplayString for PresenceState {
    fn display_string(&self) -> String {
        match self {
            PresenceState::Unavailable => "Idle".to_string(),
            PresenceState::Online => "Online".to_string(),
            PresenceState::Offline => "Offline".to_string(),
            other => other.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum EventChange<T> {
    Unset(T),
    Set(T),
    Changed { old: T, new: T },
    Something,
}

impl<T> EventChange<T> {
    /// The value the property was set to, if it currently has one.
    pub fn current(&self) -> Option<&T> {
        match self {
            EventChange::Set(v) | EventChange::Changed { new: v, .. } => Some(v),
            EventChange::Unset(_) | EventChange::Something => None,
        }
    }

    pub fn display_string_with_render_fn<C: Display>(
        &self,
        render_fn: impl Fn(&T) -> C,
        property_name: &str,
    ) -> String {
        match self {
            EventChange::Unset(_) => format!("unset {}", property_name),
            EventChange::Set(_) => format!("set {}", property_name),
            EventChange::Changed { old, new } => {
                format!(
                    "changed {} from {} to {}",
                    property_name,
                    render_fn(old),
                    render_fn(new)
                )
            }
            EventChange::Something => format!("changed {}", property_name),
        }
    }
}

impl<T: Display> EventChange<T> {
    pub fn display_string(&self, property_name: &str) -> String {
        match self {
            EventChange::Unset(_) => format!("unset {}", property_name),
            EventChange::Set(_) => format!("set {}", property_name),
            EventChange::Changed { old, new } => {
                format!("changed {} from {} to {}", property_name, old, new)
            }
            EventChange::Something => format!("changed {}", property_name),
        }
    }
}

pub fn get_current_and_prev<T, C>(
    change: &StateEventContentChange<T>,
    get_val1: impl FnOnce(&T) -> Option<C>,
    get_val2: impl FnOnce(&<T as StaticStateEventContent>::PossiblyRedacted) -> Option<C>,
) -> EventChange<C>
where
    T: RedactContent + Clone + StaticStateEventContent,
{
    if let StateEventContentChange::Original {
        content,
        prev_content,
    } = change
    {
        let current = get_val1(content);
        let prev = prev_content.as_ref().and_then(get_val2);

        match (current, prev) {
            (Some(current), Some(prev)) => EventChange::Changed {
                old: prev,
                new: current,
            },
            (Some(current), None) => EventChange::Set(current),
            (None, Some(prev)) => EventChange::Unset(prev),
            (None, None) => EventChange::Something,
        }
    } else {
        EventChange::Something
    }
}

#[macro_export]
macro_rules! get_change {
    ($change:expr, |$arg:ident| $body:expr) => {
        $crate::helpers::get_current_and_prev(
            $change,
            |$arg| $body, // The compiler type-checks $arg as &T here
            |$arg| $body, // The compiler type-checks $arg as &T::PossiblyRedacted here
        )
    };
}

pub fn get_dimensions(
    info: Option<(Option<UInt>, Option<UInt>)>,
    max_width: f32,
    max_height: f32,
    min_width: f32,
    min_height: f32,
) -> (f32, f32) {
    fit_dimensions(
        info.as_ref()
            .and_then(|i| {
                i.0.map(|w| {
                    let u: u64 = w.into();
                    u as f32
                })
            })
            .unwrap_or(max_width),
        info.as_ref()
            .and_then(|i| {
                i.1.map(|h| {
                    let u: u64 = h.into();
                    u as f32
                })
            })
            .unwrap_or(max_height),
        max_width,
        max_height,
        min_width,
        min_height,
    )
}

#[cfg(feature = "iced")]
pub fn blurhash_to_image(hash: &str) -> Option<ImageHandle> {
    let width = 32;
    let height = 32;

    let pixels = match blurhash::decode(hash, width, height, 1.2) {
        Ok(pixels) => pixels,
        Err(e) => {
            tracing::error!("Failed to decode blurhash: {:?}", e);
            return None;
        }
    };

    Some(ImageHandle::from_rgba(width, height, pixels))
}

#[cfg(feature = "iced")]
pub fn thumbhash_to_image(hash: &Base64) -> Option<ImageHandle> {
    let (width, height, pixels) = match thumbhash::thumb_hash_to_rgba(hash.as_bytes()) {
        Ok(decoded) => decoded,
        Err(e) => {
            tracing::error!("Failed to decode thumbhash: {:?}", e);
            return None;
        }
    };

    Some(ImageHandle::from_rgba(width as u32, height as u32, pixels))
}
