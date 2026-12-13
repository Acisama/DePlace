//! The newest picture of somebody's shared screen.
//!
//! The call thread decodes a share on a thread of its own and drops each
//! picture into a [`ScreenShareSlot`], which the desktop reads while it draws.
//! A picture nobody drew yet is simply replaced, so the ui never lags behind.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use bytes::Bytes;
use livekit::webrtc::prelude::BoxVideoFrame;
use livekit::webrtc::video_frame::native::VideoFrameBufferExt;
use livekit::webrtc::video_frame::{I420Buffer, VideoBufferType};

/// One decoded picture of a shared screen, in the two planes every video
/// decoder produces.
pub struct ScreenShareFrame {
    /// Counts up with every picture, so a reader can tell whether it already
    /// drew this one.
    pub generation: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Brightness, one byte per pixel, rows packed tightly.
    pub luma: Bytes,
    /// Colour, two bytes per pixel pair, so a quarter the size of the
    /// brightness plane: the blue-ish part first, the red-ish one second.
    pub chroma: Bytes,
}

/// Prints only the name. Every message in the app is formatted for the debug
/// metrics, and a picture turned into a string would be megabytes per frame.
impl std::fmt::Debug for ScreenShareFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ScreenShareFrame")
    }
}

impl ScreenShareFrame {
    /// Reads one frame the way the decoder hands it over. Decoders pick their
    /// own layout, so this is the one place that knows them all.
    fn new(generation: u64, frame: &BoxVideoFrame) -> Option<Self> {
        let buffer = &frame.buffer;
        let (width, height) = (buffer.width(), buffer.height());

        if width == 0 || height == 0 {
            return None;
        }

        match buffer.buffer_type() {
            VideoBufferType::I420 => {
                let i420 = buffer.as_i420()?;

                Self::from_i420(generation, i420, width, height)
            }

            // The plain layout with a platform twist, so let libwebrtc turn it
            // into the plain one
            VideoBufferType::Native => {
                let i420 = buffer.as_native()?.to_i420();

                Self::from_i420(generation, &i420, width, height)
            }

            // Here both colour parts already sit next to each other in one
            // buffer, which is just what the graphics card wants
            VideoBufferType::NV12 => {
                let nv12 = buffer.as_nv12()?;
                let (luma, chroma) = nv12.data();
                let (luma_stride, chroma_stride) = nv12.strides();

                Some(Self {
                    generation,
                    width,
                    height,
                    luma: pack_rows(luma, luma_stride, width, height),
                    chroma: pack_rows(chroma, chroma_stride, width, height / 2),
                })
            }

            other => {
                tracing::debug!("Dropping a screen share frame in an unreadable layout: {other:?}");

                None
            }
        }
    }

    /// Takes the two planes of the plain layout, where the colour parts sit
    /// apart, and puts them next to each other for the graphics card.
    fn from_i420(generation: u64, i420: &I420Buffer, width: u32, height: u32) -> Option<Self> {
        let (luma, blue, red) = i420.data();
        let (luma_stride, blue_stride, red_stride) = i420.strides();

        let (blue_stride, red_stride) = (blue_stride as usize, red_stride as usize);
        let (chroma_width, chroma_height) = ((width / 2) as usize, (height / 2) as usize);
        let mut chroma = Vec::with_capacity(chroma_width * chroma_height * 2);

        for row in 0..chroma_height {
            let blue_row = blue.get(row * blue_stride..).unwrap_or_default();
            let red_row = red.get(row * red_stride..).unwrap_or_default();

            for column in 0..chroma_width {
                chroma.push(blue_row.get(column).copied().unwrap_or(0));
                chroma.push(red_row.get(column).copied().unwrap_or(0));
            }
        }

        Some(Self {
            generation,
            width,
            height,
            luma: pack_rows(luma, luma_stride, width, height),
            chroma: Bytes::from(chroma),
        })
    }
}

/// Copies the rows of a plane next to each other, without the padding a
/// decoder leaves at the end of a row.
fn pack_rows(plane: &[u8], stride: u32, width: u32, rows: u32) -> Bytes {
    let (stride, width) = (stride.max(width) as usize, width as usize);
    let mut packed = Vec::with_capacity(width * rows as usize);

    for row in 0..rows as usize {
        let from = row * stride;
        let to = (from + width).min(plane.len());

        packed.extend_from_slice(plane.get(from..to).unwrap_or_default());
    }

    // A decoder that hands over less than it announced leaves black stripes,
    // which beats a picture of the wrong shape
    packed.resize(width * rows as usize, 0);

    Bytes::from(packed)
}

/// The newest frame of one shared screen, shared between the call thread that
/// fills it and the ui that draws it.
#[derive(Debug)]
pub struct ScreenShareSlot {
    /// Never reused, so the renderer can tell one share from another.
    id: u64,
    frame: Mutex<Option<ScreenShareFrame>>,
    /// Counts up while the slot lives, so numbers never repeat when the same
    /// person starts sharing again.
    generation: AtomicU64,
}

impl Default for ScreenShareSlot {
    fn default() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);

        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            frame: Mutex::new(None),
            generation: AtomicU64::new(0),
        }
    }
}

impl ScreenShareSlot {
    /// Tells this share apart from every other one.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The newest frame, or nothing as long as no picture arrived yet.
    pub fn frame(&self) -> Option<ScreenShareFrame> {
        let guard = self.frame.lock().unwrap_or_else(PoisonError::into_inner);

        guard.as_ref().map(|frame| ScreenShareFrame {
            generation: frame.generation,
            width: frame.width,
            height: frame.height,
            luma: frame.luma.clone(),
            chroma: frame.chroma.clone(),
        })
    }

    /// The number of the newest picture, which only changes when one lands, so
    /// a reader can check for news without copying anything.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Whether there is a picture waiting right now, without copying it.
    pub fn has_frame(&self) -> bool {
        self.frame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Makes one received frame the newest picture and says whether it was
    /// readable, so the caller only wakes the ui when there is news.
    pub(crate) fn publish(&self, frame: &BoxVideoFrame) -> bool {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;

        let Some(frame) = ScreenShareFrame::new(generation, frame) else {
            return false;
        };

        let mut guard = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = Some(frame);

        true
    }

    /// Forgets the picture when the share is over. The number keeps counting
    /// up, so a reader notices that what it still holds is gone.
    pub(crate) fn clear(&self) {
        let mut guard = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = None;
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
}
