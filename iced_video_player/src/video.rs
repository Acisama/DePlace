use crate::Error;
use gstreamer as gst;
use gstreamer_app as gst_app;
use gstreamer_app::prelude::*;
use gstreamer_video::VideoMeta;
use iced::widget::image as img;
use std::num::NonZeroU8;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// How long [`Video::from_gst_pipeline`] waits for the video appsink to
/// negotiate its caps after the pipeline started playing. A fixed short
/// window (this used to be 5 seconds of `pipeline.state(...)`) is not
/// enough for custom pipelines whose demuxer first has to seek through a
/// large file -- the caps simply have not appeared yet when it expires.
const CAPS_WAIT: Duration = Duration::from_secs(60);

/// How often [`Video::from_gst_pipeline`] polls the appsink pad for its
/// caps and the bus for pipeline errors while waiting for [`CAPS_WAIT`].
const CAPS_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Position in the media.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Position {
    /// Position based on time.
    ///
    /// Not the most accurate format for videos.
    Time(Duration),
    /// Position based on nth frame.
    Frame(u64),
}

impl From<Position> for gst::GenericFormattedValue {
    fn from(pos: Position) -> Self {
        match pos {
            Position::Time(t) => gst::ClockTime::from_nseconds(t.as_nanos() as _).into(),
            Position::Frame(f) => gst::format::Default::from_u64(f).into(),
        }
    }
}

impl From<Duration> for Position {
    fn from(t: Duration) -> Self {
        Position::Time(t)
    }
}

impl From<u64> for Position {
    fn from(f: u64) -> Self {
        Position::Frame(f)
    }
}

#[derive(Debug)]
pub(crate) struct Frame(gst::Sample);

impl Frame {
    pub fn empty() -> Self {
        Self(gst::Sample::builder().build())
    }

    pub fn readable(&'_ self) -> Option<gst::BufferMap<'_, gst::buffer::Readable>> {
        self.0.buffer().and_then(|x| x.map_readable().ok())
    }

    /// Get the Y-plane stride (line pitch) in bytes from the frame's VideoMeta.
    /// Falls back to the caps stride: VP8/VP9 pools pad rows, and assuming
    /// `stride == width` there skews the picture.
    pub fn stride(&self) -> Option<u32> {
        self.0
            .buffer()
            .and_then(|buffer| {
                buffer
                    .meta::<VideoMeta>()
                    .map(|meta| meta.stride()[0] as u32)
            })
            .or_else(|| {
                let caps = self.0.caps()?;
                gstreamer_video::VideoInfo::from_caps(&caps)
                    .ok()
                    .map(|info| info.stride()[0] as u32)
            })
    }

    /// Byte offset of the UV plane, from the frame's VideoMeta.
    ///
    /// Falls back to the caps, whose plane height is padded (a 359-row frame
    /// has 360: `stride * height` reads chroma one row early, as a green bar).
    pub fn uv_offset(&self, stride: u32, height: u32) -> u64 {
        self.0
            .buffer()
            .and_then(|buffer| buffer.meta::<VideoMeta>())
            .map(|meta| meta.offset()[1] as u64)
            .or_else(|| {
                let caps = self.0.caps()?;
                gstreamer_video::VideoInfo::from_caps(&caps)
                    .ok()
                    .map(|info| info.offset()[1] as u64)
            })
            .unwrap_or_else(|| u64::from(stride * height))
    }
}

#[derive(Debug)]
pub(crate) struct Internal {
    pub(crate) id: u64,

    pub(crate) bus: gst::Bus,
    pub(crate) source: gst::Pipeline,
    pub(crate) alive: Arc<AtomicBool>,
    pub(crate) worker: Option<std::thread::JoinHandle<()>>,

    /// Kept up to date by the appsink's caps, not fixed at startup: a rotation
    /// tag only reaches the pipeline after the first frames were negotiated.
    pub(crate) size: Arc<Mutex<(i32, i32)>>,
    pub(crate) framerate: f64,
    pub(crate) duration: Duration,
    pub(crate) speed: f64,
    pub(crate) sync_av: bool,

    pub(crate) frame: Arc<Mutex<Frame>>,
    pub(crate) upload_frame: Arc<AtomicBool>,
    pub(crate) last_frame_time: Arc<Mutex<Instant>>,
    pub(crate) looping: bool,
    pub(crate) is_eos: bool,
    pub(crate) restart_stream: bool,
    pub(crate) sync_av_avg: u64,
    pub(crate) sync_av_counter: u64,

    pub(crate) subtitle_text: Arc<Mutex<Option<String>>>,
    pub(crate) upload_text: Arc<AtomicBool>,

    pub(crate) volume: VolumeState,
}

impl Internal {
    /// Size of the frame that is shown as `(width, height)`, so a rotated
    /// stream reports its swapped size.
    pub(crate) fn size(&self) -> (i32, i32) {
        *self.size.lock().expect("lock size")
    }

    pub(crate) fn seek(&self, position: impl Into<Position>, accurate: bool) -> Result<(), Error> {
        let position = position.into();

        // gstreamer complains if the start & end value types aren't the same
        match &position {
            Position::Time(_) => self.source.seek(
                self.speed,
                gst::SeekFlags::FLUSH
                    | if accurate {
                        gst::SeekFlags::ACCURATE
                    } else {
                        gst::SeekFlags::empty()
                    },
                gst::SeekType::Set,
                gst::GenericFormattedValue::from(position),
                gst::SeekType::Set,
                gst::ClockTime::NONE,
            )?,
            Position::Frame(_) => self.source.seek(
                self.speed,
                gst::SeekFlags::FLUSH
                    | if accurate {
                        gst::SeekFlags::ACCURATE
                    } else {
                        gst::SeekFlags::empty()
                    },
                gst::SeekType::Set,
                gst::GenericFormattedValue::from(position),
                gst::SeekType::Set,
                gst::format::Default::NONE,
            )?,
        };

        *self.subtitle_text.lock().expect("lock subtitle_text") = None;
        self.upload_text.store(true, Ordering::SeqCst);

        Ok(())
    }

    pub(crate) fn set_speed(&mut self, speed: f64) -> Result<(), Error> {
        let Some(position) = self.source.query_position::<gst::ClockTime>() else {
            return Err(Error::Caps);
        };
        if speed > 0.0 {
            self.source.seek(
                speed,
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::SeekType::Set,
                position,
                gst::SeekType::End,
                gst::ClockTime::from_seconds(0),
            )?;
        } else {
            self.source.seek(
                speed,
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::SeekType::Set,
                gst::ClockTime::from_seconds(0),
                gst::SeekType::Set,
                position,
            )?;
        }
        self.speed = speed;
        Ok(())
    }

    pub(crate) fn restart_stream(&mut self) -> Result<(), Error> {
        self.is_eos = false;
        self.set_paused(false);
        self.seek(0, false)?;
        Ok(())
    }

    pub(crate) fn set_paused(&mut self, paused: bool) {
        self.source
            .set_state(if paused {
                gst::State::Paused
            } else {
                gst::State::Playing
            })
            .unwrap(/* state was changed in ctor; state errors caught there */);

        // Set restart_stream flag to make the stream restart on the next Message::NextFrame
        if self.is_eos && !paused {
            self.restart_stream = true;
        }
    }

    pub(crate) fn paused(&self) -> bool {
        self.source.state(gst::ClockTime::ZERO).1 == gst::State::Paused
    }

    /// Syncs audio with video when there is (inevitably) latency presenting the frame.
    pub(crate) fn set_av_offset(&mut self, offset: Duration) {
        if self.sync_av {
            self.sync_av_counter += 1;
            self.sync_av_avg = self.sync_av_avg * (self.sync_av_counter - 1) / self.sync_av_counter
                + offset.as_nanos() as u64 / self.sync_av_counter;
            if self.sync_av_counter.is_multiple_of(128) {
                self.source
                    .set_property("av-offset", -(self.sync_av_avg as i64));
            }
        }
    }
}

/// The audio volume of one video, shared between the UI and the audio chain.
///
/// The UI only stores into these atomics and the audio chain reads the newest
/// value per buffer, so dragging the slider never locks or races anything.
#[derive(Clone, Debug)]
pub struct VolumeState {
    /// Volume as `f32` bits, so the atomic can hold a fraction.
    volume: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
}

impl Default for VolumeState {
    fn default() -> Self {
        Self {
            volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            muted: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl VolumeState {
    /// Sets the multiplier: `0.0` is silent, `1.0` is the file's own level.
    pub fn set_volume(&self, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        self.volume.store(volume.to_bits(), Ordering::Relaxed);
    }

    /// Reads back the multiplier last written by [`Self::set_volume`].
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }

    /// Sets whether the audio is muted, without touching the volume.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    /// Reads back whether the audio is muted.
    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    /// The multiplier a playback chain should apply right now: `0.0` if muted.
    pub fn effective(&self) -> f64 {
        if self.muted() {
            0.0
        } else {
            f64::from(self.volume())
        }
    }
}

/// A multimedia video loaded from a URI (e.g., a local file path or HTTP stream).
#[derive(Debug)]
pub struct Video(pub(crate) RwLock<Internal>);

impl Drop for Video {
    fn drop(&mut self) {
        let inner = self.0.get_mut().expect("failed to lock");

        inner
            .source
            .set_state(gst::State::Null)
            .expect("failed to set state");

        inner.alive.store(false, Ordering::SeqCst);
        if let Some(worker) = inner.worker.take()
            && let Err(err) = worker.join()
        {
            match err.downcast_ref::<String>() {
                Some(e) => log::error!("Video thread panicked: {e}"),
                None => log::error!("Video thread panicked with unknown reason"),
            }
        }
    }
}

impl Video {
    /// Create a new video player from a given video which loads from `uri`.
    /// Note that live sources will report the duration to be zero.
    pub fn new(uri: &url::Url) -> Result<Self, Error> {
        gst::init()?;

        // Videos can be stored in landscape with the rotation kept as a tag.
        // `video-direction=auto` picks that tag up and turns the frames, so
        // they are not shown on their side.
        let pipeline = format!(
            "playbin uri=\"{}\" text-sink=\"appsink name=iced_text sync=true drop=true\" video-sink=\"videoflip video-direction=auto ! videoscale ! videoconvert ! appsink name=iced_video drop=true caps=video/x-raw,format=NV12,pixel-aspect-ratio=1/1\"",
            uri.as_str()
        );
        let pipeline = gst::parse::launch(pipeline.as_ref())?
            .downcast::<gst::Pipeline>()
            .map_err(|_| Error::Cast)?;

        let video_sink: gst::Element = pipeline.property("video-sink");
        let pad = video_sink.pads().first().cloned().unwrap();
        let pad = pad.dynamic_cast::<gst::GhostPad>().unwrap();
        let bin = pad
            .parent_element()
            .unwrap()
            .downcast::<gst::Bin>()
            .unwrap();
        let video_sink = bin.by_name("iced_video").unwrap();
        let video_sink = video_sink.downcast::<gst_app::AppSink>().unwrap();

        let text_sink: gst::Element = pipeline.property("text-sink");
        let text_sink = text_sink.downcast::<gst_app::AppSink>().unwrap();

        Self::from_gst_pipeline(
            pipeline,
            video_sink,
            Some(text_sink),
            VolumeState::default(),
        )
    }

    /// Creates a new video based on an existing GStreamer pipeline and appsink.
    /// Expects an `appsink` plugin with `caps=video/x-raw,format=NV12`.
    ///
    /// An optional `text_sink` can be provided, which enables subtitle messages
    /// to be emitted.
    ///
    /// The `volume` state is applied by the worker when the pipeline itself has
    /// a `volume` property; custom pipelines apply it in their audio chain.
    ///
    /// **Note:** Many functions of [`Video`] assume a `playbin` pipeline.
    /// Non-`playbin` pipelines given here may not have full functionality.
    pub fn from_gst_pipeline(
        pipeline: gst::Pipeline,
        video_sink: gst_app::AppSink,
        text_sink: Option<gst_app::AppSink>,
        volume: VolumeState,
    ) -> Result<Self, Error> {
        gst::init()?;
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);

        // We need to ensure we stop the pipeline if we hit an error,
        // or else there may be audio left playing in the background.
        macro_rules! cleanup {
            ($expr:expr) => {
                $expr.map_err(|e| {
                    let _ = pipeline.set_state(gst::State::Null);
                    e
                })
            };
        }

        let pad = video_sink.pads().first().cloned().unwrap();

        cleanup!(pipeline.set_state(gst::State::Playing))?;

        // Wait until the decoder negotiated caps on the video appsink's sink
        // pad. This can legitimately take a long time for custom pipelines:
        // e.g. a pull-based source (`appsrc`) feeding a large non-faststart
        // container makes the demuxer seek through the whole file before its
        // first pad appears. `pipeline.state(timeout)` can't be used for this
        // wait: it returns `Ok` (with `Async`) as soon as the timeout expires
        // while the state is still unsettled, so a following caps query races
        // the decoder setup and fails despite a perfectly fine pipeline. So
        // poll the pad itself with a generous deadline, and fail immediately
        // when the pipeline posts a real error instead of waiting for the
        // timeout.
        let bus = cleanup!(pipeline.bus().ok_or(Error::Bus))?;
        let deadline = std::time::Instant::now() + CAPS_WAIT;
        loop {
            if pad.current_caps().is_some() {
                break;
            }

            if let Some(message) = bus.pop()
                && let gst::MessageView::Error(error) = message.view()
            {
                cleanup!(Err(error.error()))?;
            }

            if std::time::Instant::now() >= deadline {
                cleanup!(Err(Error::Caps))?;
            }

            std::thread::sleep(CAPS_POLL_INTERVAL);
        }

        // extract resolution and framerate
        // TODO(jazzfool): maybe we want to extract some other information too?
        let caps = cleanup!(pad.current_caps().ok_or(Error::Caps))?;
        let s = cleanup!(caps.structure(0).ok_or(Error::Caps))?;
        let width = cleanup!(s.get::<i32>("width").map_err(|_| Error::Caps))?;
        let height = cleanup!(s.get::<i32>("height").map_err(|_| Error::Caps))?;
        let framerate = cleanup!(s.get::<gst::Fraction>("framerate").map_err(|_| Error::Caps))?;
        // A GStreamer framerate fraction of 0/1 means "variable/unknown" --
        // e.g. an H.264 stream whose VUI timing info is missing or absurd
        // (h264parse then negotiates 0/1 caps). Such files still play fine:
        // playback timing comes from the demuxer/clock, not from this value,
        // so treat it as 0 (unknown) instead of refusing playback. A zero
        // denominator would divide to inf/NaN, clamp it away the same way.
        let framerate = framerate.numer() as f64 / framerate.denom().max(1) as f64;

        // Only genuinely impossible values (NaN, infinite, negative) are
        // fatal.
        if framerate.is_nan() || framerate.is_infinite() || framerate < 0.0 {
            let _ = pipeline.set_state(gst::State::Null);
            return Err(Error::Framerate(framerate));
        }

        let duration = Duration::from_nanos(
            pipeline
                .query_duration::<gst::ClockTime>()
                .map(|duration| duration.nseconds())
                .unwrap_or(0),
        );

        let sync_av = pipeline.has_property("av-offset", None);

        // `videoflip` swaps the frame size once it saw the rotation tag, which
        // happens after the caps above were read, so follow the pad's caps
        // instead of trusting that first reading.
        let size = Arc::new(Mutex::new((width, height)));
        let size_ref = Arc::clone(&size);
        pad.connect_notify(Some("caps"), move |pad, _| {
            let Some(caps) = pad.current_caps() else {
                return;
            };
            let Some(structure) = caps.structure(0) else {
                return;
            };
            let (Ok(width), Ok(height)) = (
                structure.get::<i32>("width"),
                structure.get::<i32>("height"),
            ) else {
                return;
            };
            *size_ref.lock().expect("lock") = (width, height);
        });

        // NV12 = 12bpp
        let frame = Arc::new(Mutex::new(Frame::empty()));
        let upload_frame = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let last_frame_time = Arc::new(Mutex::new(Instant::now()));

        let frame_ref = Arc::clone(&frame);
        let upload_frame_ref = Arc::clone(&upload_frame);
        let alive_ref = Arc::clone(&alive);
        let last_frame_time_ref = Arc::clone(&last_frame_time);

        let subtitle_text = Arc::new(Mutex::new(None));
        let upload_text = Arc::new(AtomicBool::new(false));
        let subtitle_text_ref = Arc::clone(&subtitle_text);
        let upload_text_ref = Arc::clone(&upload_text);

        let volume_ref = volume.clone();
        let pipeline_ref = pipeline.clone();

        let worker = std::thread::spawn(move || {
            let mut clear_subtitles_at = None;
            let mut applied_volume = None;

            while alive_ref.load(Ordering::Acquire) {
                // hand-built pipelines apply it in their own
                // audio chain instead, so this is only a fallback.
                let wanted = volume_ref.effective();
                if applied_volume != Some(wanted) && pipeline_ref.has_property("volume", None) {
                    pipeline_ref.set_property("volume", wanted);
                    applied_volume = Some(wanted);
                }

                let pull_result = (|| -> Result<(), gst::FlowError> {
                    let sample =
                        if pipeline_ref.state(gst::ClockTime::ZERO).1 != gst::State::Playing {
                            video_sink
                                .try_pull_preroll(gst::ClockTime::from_mseconds(16))
                                .ok_or(gst::FlowError::Eos)?
                        } else {
                            video_sink
                                .try_pull_sample(gst::ClockTime::from_mseconds(16))
                                .ok_or(gst::FlowError::Eos)?
                        };

                    *last_frame_time_ref
                        .lock()
                        .map_err(|_| gst::FlowError::Error)? = Instant::now();

                    let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                    let frame_pts = buffer.pts().ok_or(gst::FlowError::Error)?;
                    {
                        let mut frame_guard =
                            frame_ref.lock().map_err(|_| gst::FlowError::Error)?;
                        *frame_guard = Frame(sample);
                    }

                    upload_frame_ref.swap(true, Ordering::SeqCst);

                    if let Some(at) = clear_subtitles_at
                        && frame_pts >= at
                    {
                        *subtitle_text_ref
                            .lock()
                            .map_err(|_| gst::FlowError::Error)? = None;
                        upload_text_ref.store(true, Ordering::SeqCst);
                        clear_subtitles_at = None;
                    }

                    let text = text_sink
                        .as_ref()
                        .and_then(|sink| sink.try_pull_sample(gst::ClockTime::from_seconds(0)));
                    if let Some(text) = text {
                        let text = text.buffer().ok_or(gst::FlowError::Error)?;
                        let text_duration = text.duration().ok_or(gst::FlowError::Error)?;

                        let map = text.map_readable().map_err(|_| gst::FlowError::Error)?;
                        let text = std::str::from_utf8(map.as_slice())
                            .map_err(|_| gst::FlowError::Error)?
                            .to_string();
                        *subtitle_text_ref
                            .lock()
                            .map_err(|_| gst::FlowError::Error)? = Some(text);
                        upload_text_ref.store(true, Ordering::SeqCst);
                        // should be text_pts + text_duration
                        // but playbin can specify text-offset which does not update the text buffer pts
                        // so we'll just take it as starting on this frame
                        clear_subtitles_at = Some(frame_pts + text_duration);
                    }

                    Ok(())
                })();

                if let Err(error) = pull_result {
                    if matches!(error, gst::FlowError::Error) {
                        log::error!("error pulling frame");
                    }
                    // A failed pull can return instantly: a flushing or
                    // EOS'd appsink makes `try_pull_*` bail out without
                    // waiting out its timeout, so without a backoff this
                    // loop busy-spins and pegs a CPU core per video.
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
            }
        });

        Ok(Video(RwLock::new(Internal {
            id,

            bus: pipeline.bus().unwrap(),
            source: pipeline,
            alive,
            worker: Some(worker),

            size,
            framerate,
            duration,
            speed: 1.0,
            sync_av,

            frame,
            upload_frame,
            last_frame_time,
            looping: false,
            is_eos: false,
            restart_stream: false,
            sync_av_avg: 0,
            sync_av_counter: 0,

            subtitle_text,
            upload_text,

            volume,
        })))
    }

    pub(crate) fn read(&self) -> impl Deref<Target = Internal> + '_ {
        self.0.read().expect("lock")
    }

    pub(crate) fn write(&self) -> impl DerefMut<Target = Internal> + '_ {
        self.0.write().expect("lock")
    }

    // pub(crate) fn get_mut(&mut self) -> impl DerefMut<Target = Internal> + '_ {
    //     self.0.get_mut().expect("lock")
    // }

    /// Get the size/resolution of the video as `(width, height)`.
    pub fn size(&self) -> (i32, i32) {
        self.read().size()
    }

    /// Get the framerate of the video as frames per second.
    ///
    /// Returns `0.0` when the stream has no known framerate (variable/unknown
    /// caps, e.g. H.264 with unusable VUI timing info).
    pub fn framerate(&self) -> f64 {
        self.read().framerate
    }

    /// The shared atomics the UI writes to change this video's volume.
    ///
    /// Whatever plays the audio reads them, so writes never lock the pipeline.
    pub fn volume_state(&self) -> VolumeState {
        self.read().volume.clone()
    }

    /// Set the volume multiplier of the audio.
    /// `0.0` = 0% volume, `1.0` = 100% volume.
    ///
    /// This uses a linear scale, for example `0.5` is perceived as half as loud.
    pub fn set_volume(&self, volume: f32) {
        self.read().volume.set_volume(volume);
    }

    /// Get the volume multiplier of the audio.
    pub fn volume(&self) -> f32 {
        self.read().volume.volume()
    }

    /// Set if the audio is muted or not, without changing the volume.
    pub fn set_muted(&self, muted: bool) {
        self.read().volume.set_muted(muted);
    }

    /// Get if the audio is muted or not.
    pub fn muted(&self) -> bool {
        self.read().volume.muted()
    }

    /// Get if the stream ended or not.
    pub fn eos(&self) -> bool {
        self.read().is_eos
    }

    /// Get if the media will loop or not.
    pub fn looping(&self) -> bool {
        self.read().looping
    }

    /// Set if the media will loop or not.
    pub fn set_looping(&self, looping: bool) {
        self.write().looping = looping;
    }

    /// Set if the media is paused or not.
    pub fn set_paused(&self, paused: bool) {
        self.write().set_paused(paused)
    }

    /// Get if the media is paused or not.
    pub fn paused(&self) -> bool {
        self.read().paused()
    }

    /// Jumps to a specific position in the media.
    /// Passing `true` to the `accurate` parameter will result in more accurate seeking,
    /// however, it is also slower. For most seeks (e.g., scrubbing) this is not needed.
    pub fn seek(&self, position: impl Into<Position>, accurate: bool) -> Result<(), Error> {
        self.write().seek(position, accurate)
    }

    /// Steps forward exactly one frame in playback.
    /// This can be especially useful while the video is paused to make pipeline changes visible, without resuming playback.
    pub fn step_one_frame(&self) {
        self.write().source.send_event(gst::event::Step::new(
            gst::GenericFormattedValue::Buffers(Some(gst::format::Buffers::from_u64(1))),
            1.0,
            true,
            false,
        ));
    }

    /// Set the playback speed of the media.
    /// The default speed is `1.0`.
    pub fn set_speed(&self, speed: f64) -> Result<(), Error> {
        self.write().set_speed(speed)
    }

    /// Get the current playback speed.
    pub fn speed(&self) -> f64 {
        self.read().speed
    }

    /// Get the current playback position in time.
    pub fn position(&self) -> Duration {
        Duration::from_nanos(
            self.read()
                .source
                .query_position::<gst::ClockTime>()
                .map_or(0, |pos| pos.nseconds()),
        )
    }

    /// Get the media duration.
    pub fn duration(&self) -> Duration {
        self.read().duration
    }

    /// Restarts a stream; seeks to the first frame and unpauses, sets the `eos` flag to false.
    pub fn restart_stream(&self) -> Result<(), Error> {
        self.write().restart_stream()
    }

    /// Set the subtitle URL to display.
    pub fn set_subtitle_url(&self, url: &url::Url) -> Result<(), Error> {
        let paused = self.paused();
        let mut inner = self.write();
        inner.source.set_state(gst::State::Ready)?;
        inner.source.set_property("suburi", url.as_str());
        inner.set_paused(paused);
        Ok(())
    }

    /// Get the current subtitle URL.
    pub fn subtitle_url(&self) -> Option<url::Url> {
        url::Url::parse(
            &self
                .read()
                .source
                .property::<Option<String>>("current-suburi")?,
        )
        .ok()
    }

    /// Get the underlying GStreamer pipeline.
    pub fn pipeline(&self) -> gst::Pipeline {
        self.read().source.clone()
    }

    /// Generates a list of thumbnails based on a set of positions in the media, downscaled by a given factor.
    ///
    /// Slow; only needs to be called once for each instance.
    /// It's best to call this at the very start of playback, otherwise the position may shift.
    pub fn thumbnails<I>(
        &mut self,
        positions: I,
        downscale: NonZeroU8,
    ) -> Result<Vec<img::Handle>, Error>
    where
        I: IntoIterator<Item = Position>,
    {
        let downscale = u8::from(downscale) as u32;

        let paused = self.paused();
        let muted = self.muted();
        let pos = self.position();

        self.set_paused(false);
        self.set_muted(true);

        let out = {
            let inner = self.read();
            let (width, height) = inner.size();
            positions
                .into_iter()
                .map(|pos| {
                    inner.seek(pos, true)?;
                    inner.upload_frame.store(false, Ordering::SeqCst);
                    while !inner.upload_frame.load(Ordering::SeqCst) {
                        std::hint::spin_loop();
                    }
                    let frame_guard = inner.frame.lock().map_err(|_| Error::Lock)?;
                    let frame = frame_guard.readable().ok_or(Error::Lock)?;
                    let stride = frame_guard.stride();
                    let chroma_offset =
                        frame_guard.uv_offset(stride.unwrap_or(width as u32), height as u32);

                    Ok(img::Handle::from_rgba(
                        width as u32 / downscale,
                        height as u32 / downscale,
                        yuv_to_rgba(
                            frame.as_slice(),
                            width as _,
                            height as _,
                            downscale,
                            stride,
                            chroma_offset,
                        ),
                    ))
                })
                .collect()
        };

        self.set_paused(paused);
        self.set_muted(muted);
        self.seek(pos, true)?;

        out
    }
}

fn yuv_to_rgba(
    yuv: &[u8],
    width: u32,
    height: u32,
    downscale: u32,
    stride: Option<u32>,
    chroma_offset: u64,
) -> Vec<u8> {
    // Never accept a stride smaller than the width: some pools report one.
    let stride = stride.map_or(width, |stride| stride.max(width));

    let uv_start = chroma_offset;
    let mut rgba = vec![];

    for y in 0..height / downscale {
        for x in 0..width / downscale {
            let x_src = x * downscale;
            let y_src = y * downscale;

            // NV12 memory layout with stride:
            // Y plane: stride bytes per row, starting at offset 0
            // UV plane: stride bytes per row (same stride), starting at offset stride * height
            // Each pixel is 1 byte Y, and every 2x2 block shares 2 bytes (U, V)
            let y_offset = (y_src * stride + x_src) as usize;
            let uv_offset = (uv_start + u64::from((y_src / 2) * stride + (x_src / 2) * 2)) as usize;

            let y = yuv[y_offset] as f32;
            let u = yuv[uv_offset] as f32;
            let v = yuv[uv_offset + 1] as f32;

            let r = 1.164 * (y - 16.0) + 1.596 * (v - 128.0);
            let g = 1.164 * (y - 16.0) - 0.813 * (v - 128.0) - 0.391 * (u - 128.0);
            let b = 1.164 * (y - 16.0) + 2.018 * (u - 128.0);

            rgba.push(r as u8);
            rgba.push(g as u8);
            rgba.push(b as u8);
            rgba.push(0xFF);
        }
    }

    rgba
}
