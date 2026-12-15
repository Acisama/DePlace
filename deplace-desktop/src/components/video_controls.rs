//! A self-contained video player: owns the [`DePlaceVideoShared`] cell
//! itself, so it can self-poll the *whole* lifecycle (load, play/pause, seek).
//!
//! The bar's own widgets talk in a private [`Local`] message type, handle what it produces right here
//! (toggling pause, seeking)

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use deplace_core::formatting::format_bytes;
use deplace_core::media::MediaState;
use deplace_core::media::video::{LoadedVideo, Video};
use deplace_core::state::media_fetcher::DownloadProgress;
use deplace_core::structure::Structure;
use deplace_core::theme::Theme;
use deplace_core::timeline::event::message::content::VideoMessage;
use iced::Length::Fill;
use iced::advanced::shell::Bus;
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::border::{self, Radius};
use iced::mouse::Interaction;
use iced::{Alignment, widget as w};
use iced::{
    Color, Element, Event, Length, Rectangle, Renderer, Size, Theme as IcedTheme, Vector,
    Widget as _, window,
};
use iced_video_player::{Video as IcedVideo, VideoPlayer};

use crate::common::{animated_button, pie_progress, structure, theme};
use crate::helpers::{default_animation_scale, one_and_half_padding, scaled_duration, smoothstep};
use crate::modules::home::{DOWNLOAD_ICON, EXIT_FULLSCREEN_ICON, FULLSCREEN_ICON};
use crate::{EMPTY_WIDGET, MONO_FONT};

use super::animated_button::style::ButtonStyle;
use super::render_media::{Fallback, blur_fallback, render_thumbnail};
use super::{ColoredRounded, default_button, phosphor_icon};

/// How long the bar takes to slide fully in or out.
const SLIDE_DURATION: Duration = Duration::from_millis(200);
/// How close together two clicks on the video count as a double click.
/// This here matches iced's own `mouse::Click`
const DOUBLE_CLICK: Duration = Duration::from_millis(300);
/// How long the real video takes to crossfade in over `fallback` once the
/// cell resolves to `Loaded` -- mirrors `RenderMedia`'s own fade duration.
const FADE_DURATION: Duration = Duration::from_millis(250);
/// How long the cursor has to rest in fullscreen before the bar hides
/// itself, so the picture is not covered by it the whole time.
const IDLE_TIMEOUT: Duration = Duration::from_millis(500);

enum VideoStatus {
    Downloading { text: String, percentage: f32 },
    Decrypting,
    Preparing,
    Failed,
}

impl VideoStatus {
    fn view(&self, theme: Theme, structure: Structure, opacity: f32) -> Element<'static, Local> {
        match self {
            VideoStatus::Downloading { text, percentage } => w::column![
                pie_progress(
                    *percentage,
                    structure.large_font_size * 2.0,
                    theme.text.normal.to_iced().scale_alpha(opacity),
                    structure.border_thickness,
                    None
                ),
                w::text(text.clone())
                    .size(structure.font_size)
                    .font(MONO_FONT)
                    .color(theme.text.normal.to_iced().scale_alpha(opacity))
            ]
            .padding(structure.small_gap)
            .spacing(structure.small_gap)
            .align_x(Alignment::Center)
            .boxed(),
            VideoStatus::Decrypting => w::column![
                phosphor_icon(phosphor_svgs::icon::key::FILL)
                    .size(structure.large_font_size * 2.0)
                    .color(theme.text.normal.to_iced().scale_alpha(opacity)),
                w::text("Decrypting...".to_string())
                    .size(structure.font_size)
                    .font(MONO_FONT)
                    .color(theme.text.normal.to_iced().scale_alpha(opacity))
            ]
            .padding(structure.small_gap)
            .spacing(structure.small_gap)
            .align_x(Alignment::Center)
            .boxed(),
            VideoStatus::Preparing => w::column![
                phosphor_icon(phosphor_svgs::icon::speedometer::FILL)
                    .size(structure.large_font_size * 2.0)
                    .color(theme.text.normal.to_iced().scale_alpha(opacity)),
                w::text("Preparing...".to_string())
                    .size(structure.font_size)
                    .font(MONO_FONT)
                    .color(theme.text.normal.to_iced().scale_alpha(opacity))
            ]
            .padding(structure.small_gap)
            .spacing(structure.small_gap)
            .align_x(Alignment::Center)
            .boxed(),
            VideoStatus::Failed => w::column![
                phosphor_icon(phosphor_svgs::icon::warning::FILL)
                    .size(structure.large_font_size * 2.0)
                    .color(theme.colors.error.to_iced().scale_alpha(opacity)),
                w::text("Failed...".to_string())
                    .size(structure.font_size)
                    .font(MONO_FONT)
                    .color(theme.colors.error.to_iced().scale_alpha(opacity))
            ]
            .padding(structure.small_gap)
            .spacing(structure.small_gap)
            .align_x(Alignment::Center)
            .boxed(),
        }
    }
}

pub fn video_controls<'a, Message>(
    cell: Video,
    fallback: impl Fn(Radius, f32) -> Element<'a, Message> + 'a,
) -> VideoControls<'a, Message>
where
    Message: 'a,
{
    VideoControls {
        cell,
        fallback: Box::new(fallback),
        radius: Radius::default(),
        content: None,
        not_started: None,
        bar: None,
        status_overlay: None,
        is_encrypted: false,
        cached: false,
        is_fullscreen: false,
        on_fullscreen_toggle: None,
        animation_scale: default_animation_scale(),
    }
}

pub struct VideoControls<'a, Message> {
    cell: Video,
    fallback: Fallback<'a, Message>,
    radius: Radius,

    /// The fallback, crossfade, or real video player (built lazily)
    /// for whatever `Phase` the cell is currently in
    content: Option<Element<'a, Message>>,

    not_started: Option<Element<'a, Local>>,
    bar: Option<Element<'a, Local>>,
    status_overlay: Option<Element<'a, Local>>,

    is_encrypted: bool,

    cached: bool,

    is_fullscreen: bool,
    on_fullscreen_toggle: Option<Message>,

    /// Multiplier for the crossfade and the bar slide, `0.0` disables both.
    animation_scale: f32,
}

/// Where the cell is in its lifecycle, mirroring
/// `RenderMedia`'s own `Phase` -- drives both what `content_for` draws and
/// whether `update` still needs to keep polling/animating every frame.
#[derive(Clone, Copy)]
enum Phase {
    NotStarted,
    Pending,
    /// Crossfading in since the `Instant`, over the `Duration` (already
    /// scaled). Never entered while animations are disabled.
    Fading(Instant, Duration),
    Done,
}

#[derive(Clone, Copy, Debug)]
enum Local {
    /// A click on the video itself pauses, or goes fullscreen on a double click.
    VideoPressed,
    TogglePause,
    Seek(f32),
    SeekReleased,
    StartDownload,
    /// Writes an already downloaded video out and starts playing it.
    StartPlayback,
    ToggleMute,
    SetVolume(f32),
    ToggleFullscreen,
}

fn build_not_started(phase: Phase, cached: bool) -> Element<'static, Local> {
    let theme = theme();
    let structure = structure();

    // A video the media store already holds is written to a temp file on press,
    // anything else has to be downloaded first.
    if !matches!(phase, Phase::NotStarted) {
        return EMPTY_WIDGET.boxed();
    }

    if cached {
        return play_overlay(phosphor_svgs::icon::play::FILL, Local::StartPlayback);
    }

    match phase {
        Phase::NotStarted => w::container(
            animated_button(
                w::row![
                    phosphor_icon(DOWNLOAD_ICON).size(structure.font_size * 1.1),
                    w::text("Download video").size(structure.font_size),
                ]
                .align_y(Alignment::Center)
                .spacing(structure.small_gap),
            )
            .padding(one_and_half_padding(structure.small_gap))
            .style(
                ButtonStyle::default()
                    .backgrounds(Some(theme.solid_bg), Some(theme.solid_hover_bg))
                    .standard_text_color(theme)
                    .both_borders(
                        border::rounded(structure.inner_border_radius)
                            .color(theme.border)
                            .width(structure.border_thickness),
                    ),
            )
            .on_press(Local::StartDownload),
        )
        .width(Fill)
        .height(Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .boxed(),
        _ => EMPTY_WIDGET.boxed(),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_bar(
    radius: Radius,
    paused: bool,
    progress: f32,
    muted: bool,
    volume: f32,
    is_fullscreen: bool,
    at_end: bool,
    scrubbing: bool,
) -> Element<'static, Local> {
    let theme = theme();
    let structure = structure();

    let icon_size = structure.large_font_size;
    let icon_color = theme.text.normal;

    let (play_icon, overlay_icon) = if at_end {
        (
            phosphor_svgs::icon::arrow_clockwise::BOLD,
            Some(phosphor_svgs::icon::arrow_clockwise::BOLD),
        )
    } else if paused {
        (
            phosphor_svgs::icon::play::FILL,
            Some(phosphor_svgs::icon::play::FILL),
        )
    } else {
        (phosphor_svgs::icon::pause::FILL, None)
    };

    // The big play button in the middle is in the way while a seek is
    // dragged, and the drag itself pauses the video, so it would pop up
    let overlay_icon = if scrubbing { None } else { overlay_icon };

    let volume_icon = if muted || volume <= 0.0 {
        phosphor_svgs::icon::speaker_slash::FILL
    } else {
        phosphor_svgs::icon::speaker_high::FILL
    };

    let content = w::row![
        default_button(phosphor_icon(play_icon).size(icon_size).color(icon_color))
            .on_press(Local::TogglePause),
        w::slider(0.0..=1.0, progress, Local::Seek)
            .step(0.001)
            .width(Fill)
            .on_release(Local::SeekReleased)
            .style(move |_, _| w::slider::Style {
                rail: w::slider::Rail {
                    backgrounds: (theme.accent.into(), theme.solid_hover_bg.into()),
                    width: structure.font_size / 2.0,
                    border: border::rounded(structure.font_size / 4.0),
                },
                handle: w::slider::Handle {
                    shape: w::slider::HandleShape::Circle {
                        radius: structure.font_size / 2.0
                    },
                    background: theme.accent.into(),
                    border_color: Color::TRANSPARENT,
                    border_width: 0.0,
                },
            }),
        default_button(phosphor_icon(volume_icon).size(icon_size).color(icon_color))
            .on_press(Local::ToggleMute),
        w::slider(0.0..=1.0, volume, Local::SetVolume)
            .step(0.01)
            .width(80.0)
            .style(move |_, _| w::slider::Style {
                rail: w::slider::Rail {
                    backgrounds: (theme.accent.into(), theme.solid_hover_bg.into()),
                    width: structure.font_size / 4.0,
                    border: border::rounded(structure.font_size / 8.0),
                },
                handle: w::slider::Handle {
                    shape: w::slider::HandleShape::Circle {
                        radius: structure.font_size / 4.0
                    },
                    background: theme.accent.into(),
                    border_color: Color::TRANSPARENT,
                    border_width: 0.0,
                },
            }),
        default_button(
            phosphor_icon(if is_fullscreen {
                EXIT_FULLSCREEN_ICON
            } else {
                FULLSCREEN_ICON
            })
            .size(icon_size)
            .color(icon_color)
        )
        .on_press(Local::ToggleFullscreen)
    ]
    .spacing(structure.gap)
    .align_y(Alignment::Center);

    let content = w::column![
        w::mouse_area(w::container(EMPTY_WIDGET).width(Fill).height(Fill))
            .on_press(Local::VideoPressed)
            .interaction(Interaction::Pointer),
        w::container(content)
            .width(Fill)
            .colored_rounded(
                theme.backdrop,
                Radius::default().bottom(radius.bottom_right),
            )
            .padding(structure.small_gap)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
    ]
    .boxed();

    let overlay = match overlay_icon {
        Some(overlay_icon) => play_overlay(overlay_icon, Local::VideoPressed),
        None => EMPTY_WIDGET.boxed(),
    };

    w::stack![content, overlay].boxed()
}

/// The big centred button a video shows while it is paused
fn play_overlay(icon: &'static str, message: Local) -> Element<'static, Local> {
    let theme = theme();
    let structure = structure();
    let icon_size = structure.large_font_size;

    w::container(
        default_button(
            w::container(
                phosphor_icon(icon)
                    .size(icon_size * 2.0)
                    .color(theme.text.normal),
            )
            .padding(structure.gap)
            .colored_rounded_with_border(
                theme.solid_bg,
                icon_size + structure.gap,
                structure.border_thickness,
                theme.border,
            ),
        )
        .on_press(message),
    )
    .width(Fill)
    .height(Fill)
    .center(Fill)
    .boxed()
}

fn build_status_overlay(status: Option<&VideoStatus>, alpha: f32) -> Element<'static, Local> {
    let theme = theme();
    let structure = structure();

    match status {
        Some(status) => w::container(status.view(theme, structure, alpha))
            .colored_rounded_with_border(
                theme.solid_bg.to_iced().scale_alpha(alpha),
                structure.inner_border_radius,
                structure.border_thickness,
                theme.border.to_iced().scale_alpha(alpha),
            )
            .boxed(),
        None => EMPTY_WIDGET.boxed(),
    }
}

/// How visible the status overlay should be for the given `Phase`: fully
/// shown throughout `Pending` (nothing else is fading yet), fading out in
/// step with the real video's own crossfade during `Fading`, then gone for
/// good once `Done`.
fn status_alpha(phase: Phase) -> f32 {
    match phase {
        Phase::Pending => 1.0,
        Phase::Fading(started, duration) => {
            1.0 - (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
        }
        Phase::Done => 0.0,
        Phase::NotStarted => 0.0,
    }
}

fn video_element<'a, Message: Clone + 'a>(
    video: Arc<IcedVideo>,
    radius: Radius,
    opacity: f32,
    content_fit: iced::ContentFit,
) -> Element<'a, Message> {
    w::container(
        VideoPlayer::new(video)
            .content_fit(content_fit)
            .radius(radius),
    )
    .width(Fill)
    .height(Fill)
    .center(Fill)
    .clip(true)
    .style(move |_| {
        w::container::Style::default()
            .border(border::rounded(radius))
            .background(Color::BLACK.scale_alpha(opacity))
    })
    .boxed()
}

impl<'a, Message> VideoControls<'a, Message>
where
    Message: Clone + 'a,
{
    pub fn radius(mut self, radius: impl Into<Radius>) -> Self {
        self.radius = radius.into();
        self
    }

    fn video(&self) -> Option<Arc<IcedVideo>> {
        match self.cell.state().read().as_ref() {
            MediaState::Loaded {
                data: (video, _file),
                ..
            } => Some(video.clone()),
            _ => None,
        }
    }

    pub fn on_fullscreen_toggle(mut self, on_fullscreen_toggle: Message) -> Self {
        self.on_fullscreen_toggle = Some(on_fullscreen_toggle);
        self
    }

    pub fn fullscreen(mut self, is_fullscreen: bool) -> Self {
        self.is_fullscreen = is_fullscreen;
        self
    }

    pub fn encrypted(mut self, is_encrypted: bool) -> Self {
        self.is_encrypted = is_encrypted;
        self
    }

    pub fn cached(mut self, cached: bool) -> Self {
        self.cached = cached;
        self
    }

    /// Multiplier for the crossfade and bar slide durations, `0.0` disables
    /// both. Defaults to `Structure::animation_scale`.
    pub fn animation_scale(mut self, scale: f32) -> Self {
        self.animation_scale = scale;
        self
    }

    /// Fill the space in timeline videos, but fit the whole picture in
    /// fullscreen so nothing is cut off and black bars fill the rest.
    fn content_fit(&self) -> iced::ContentFit {
        match self.is_fullscreen {
            true => iced::ContentFit::Contain,
            false => iced::ContentFit::Cover,
        }
    }

    fn content_for(&self, phase: Phase) -> Element<'a, Message> {
        match phase {
            Phase::Pending | Phase::NotStarted => (self.fallback)(self.radius, 1.0),
            Phase::Fading(started, duration) => {
                let t = (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);

                match self.video() {
                    Some(video) => w::stack![
                        video_element(video, self.radius, t, self.content_fit()),
                        (self.fallback)(self.radius, 1.0 - t),
                    ]
                    .width(Fill)
                    .height(Fill)
                    .boxed(),
                    // Shouldn't happen (nothing moves the cell backwards
                    // out of `Loaded`), but fall back to the plain
                    // fallback rather than panicking if it ever does.
                    None => (self.fallback)(self.radius, 1.0),
                }
            }
            Phase::Done => match self.video() {
                Some(video) => video_element(video, self.radius, 1.0, self.content_fit()),
                None => (self.fallback)(self.radius, 1.0),
            },
        }
    }

    fn ensure_content(&mut self, phase: Phase) -> &mut Element<'a, Message> {
        if self.content.is_none() {
            self.content = Some(self.content_for(phase));
        }
        #[allow(clippy::unwrap_used)]
        self.content.as_mut().unwrap()
    }

    fn rebuild_content(&mut self, tree: &mut Tree, renderer: &Renderer, size: Size, phase: Phase) {
        let mut content = self.content_for(phase);
        tree.children[0].diff(&mut content);
        content.layout(
            &mut tree.children[0],
            renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        self.content = Some(content);
    }

    fn ensure_not_started(&mut self, phase: Phase) -> &mut Element<'a, Local> {
        if self.not_started.is_none() {
            self.not_started = Some(build_not_started(phase, self.cached));
        }
        #[allow(clippy::unwrap_used)]
        self.not_started.as_mut().unwrap()
    }

    fn rebuild_not_started(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        size: Size,
        phase: Phase,
    ) {
        let mut not_started = build_not_started(phase, self.cached);
        tree.children[3].diff(&mut not_started);
        not_started.layout(
            &mut tree.children[3],
            renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        tree.children[3].translation = Vector::ZERO;
        self.not_started = Some(not_started);
    }

    fn bar_for(&self, video: Option<&Arc<IcedVideo>>) -> Element<'static, Local> {
        match video {
            Some(video) => {
                let volume = video.volume_state();
                build_bar(
                    self.radius,
                    video.paused(),
                    self.progress(None),
                    volume.muted(),
                    volume.volume(),
                    self.is_fullscreen,
                    video.eos(),
                    false,
                )
            }
            None => EMPTY_WIDGET.boxed(),
        }
    }

    fn ensure_bar(&mut self) -> &mut Element<'a, Local> {
        if self.bar.is_none() {
            let video = self.video();
            self.bar = Some(self.bar_for(video.as_ref()));
        }
        #[allow(clippy::unwrap_used)]
        self.bar.as_mut().unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn rebuild_bar(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        width: f32,
        max_height: f32,
        paused: bool,
        progress: f32,
        muted: bool,
        volume: f32,
        is_fullscreen: bool,
        at_end: bool,
        scrubbing: bool,
    ) -> f32 {
        let mut bar = build_bar(
            self.radius,
            paused,
            progress,
            muted,
            volume,
            is_fullscreen,
            at_end,
            scrubbing,
        );
        tree.children[1].diff(&mut bar);
        bar.layout(
            &mut tree.children[1],
            renderer,
            &layout::Limits::new(Size::new(width, 0.0), Size::new(width, max_height)),
        );
        self.bar = Some(bar);
        tree.children[1].size.height
    }

    fn rebuild_bar_empty(&mut self, tree: &mut Tree, renderer: &Renderer, width: f32) -> f32 {
        let mut bar: Element<'a, Local> = EMPTY_WIDGET.boxed();
        tree.children[1].diff(&mut bar);
        bar.layout(
            &mut tree.children[1],
            renderer,
            &layout::Limits::new(Size::ZERO, Size::new(width, 0.0)),
        );
        self.bar = Some(bar);
        tree.children[1].size.height
    }

    fn ensure_status_overlay(&mut self, phase: Phase) -> &mut Element<'a, Local> {
        if self.status_overlay.is_none() {
            let status = self.download_status();
            self.status_overlay = Some(build_status_overlay(status.as_ref(), status_alpha(phase)));
        }
        #[allow(clippy::unwrap_used)]
        self.status_overlay.as_mut().unwrap()
    }

    fn rebuild_status_overlay(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        bounds: Size,
        status: Option<&VideoStatus>,
        phase: Phase,
    ) {
        let mut overlay = build_status_overlay(status, status_alpha(phase));
        tree.children[2].diff(&mut overlay);
        overlay.layout(
            &mut tree.children[2],
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let size = tree.children[2].size;
        tree.children[2].translation = Vector::new(
            (bounds.width - size.width) / 2.0,
            (bounds.height - size.height) / 2.0,
        );
        self.status_overlay = Some(overlay);
    }

    /// Cheap enough to call every frame: `file_download_progress` is a
    /// `Mutex<IndexMap>` lookup that clones a couple of `Arc<AtomicU64>`s,
    /// the same cost class as `Video::position()`/`paused()`.
    fn download_status(&self) -> Option<VideoStatus> {
        let Some(progress) = self
            .cell
            .extra()
            .media_processor
            .file_download_progress(self.cell.parameters_key())
        else {
            if !matches!(self.cell.state().read().as_ref(), MediaState::Loading) {
                return None;
            }

            // An already downloaded video is only copied out of the media
            // store, anything else is downloading right now.
            return Some(if self.cached {
                VideoStatus::Preparing
            } else {
                VideoStatus::Downloading {
                    text: "Downloading Video...".to_string(),
                    percentage: 0.0,
                }
            });
        };

        match progress {
            DownloadProgress::Downloading {
                total_bytes,
                downloaded_bytes,
                ..
            } => {
                let downloaded = downloaded_bytes.load(Ordering::Relaxed);
                let total = total_bytes.load(Ordering::Relaxed);

                if total > 0 && downloaded >= total && self.is_encrypted {
                    return Some(VideoStatus::Decrypting);
                }

                let total = match total {
                    0 => self.cell.size(),
                    total => Some(total),
                };

                match total {
                    Some(total) => Some(VideoStatus::Downloading {
                        text: format!(
                            "Downloading Video ({}/{})",
                            format_bytes(downloaded, deplace_core::settings::DataSizeUnit::Bytes),
                            format_bytes(total, deplace_core::settings::DataSizeUnit::Bytes)
                        ),
                        percentage: downloaded as f32 / total as f32,
                    }),
                    None => Some(VideoStatus::Downloading {
                        text: format!(
                            "Downloading Video... ({})",
                            format_bytes(downloaded, deplace_core::settings::DataSizeUnit::Bytes)
                        ),
                        percentage: 0.0,
                    }),
                }
            }
            DownloadProgress::Completed { .. } => Some(VideoStatus::Preparing),
            DownloadProgress::Failed { .. } => Some(VideoStatus::Failed),
        }
    }

    fn progress(&self, dragging: Option<f32>) -> f32 {
        if let Some(fraction) = dragging {
            return fraction;
        }

        let Some(video) = self.video() else {
            return 0.0;
        };

        let duration = video.duration().as_secs_f64();
        if duration <= 0.0 {
            return 0.0;
        }

        (video.position().as_secs_f64() / duration).clamp(0.0, 1.0) as f32
    }
}

struct State {
    phase: Phase,
    shown: bool,
    /// The `shown` value being slid away from, when that started, and how
    /// long the slide takes (already scaled).
    transition: Option<(bool, Instant, Duration)>,
    dragging: Option<f32>,
    resume_after_drag: bool,
    last_seeked: Option<f32>,
    last_video_press: Option<Instant>,
    /// When the cursor last moved, which in fullscreen decides whether the
    /// bar stays in view.
    last_cursor_move: Option<Instant>,
    /// Start playing as soon as the video is ready, after a play press.
    autoplay: bool,
}

impl State {
    fn new(phase: Phase) -> Self {
        State {
            phase,
            shown: false,
            transition: None,
            dragging: None,
            resume_after_drag: false,
            last_seeked: None,
            last_video_press: None,
            last_cursor_move: None,
            autoplay: false,
        }
    }

    /// How far through the slide the bar currently is: `0.0` fully hidden
    /// below the bottom edge, `1.0` fully shown.
    fn amount(&self) -> f32 {
        let target = if self.shown { 1.0 } else { 0.0 };

        match self.transition {
            Some((from, started, duration)) if started.elapsed() < duration => {
                let t = smoothstep(
                    (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0),
                );
                let from_amount: f32 = if from { 1.0 } else { 0.0 };
                from_amount + (target - from_amount) * t
            }
            _ => target,
        }
    }
}

impl<'a, Message> Meta for VideoControls<'a, Message> {}

impl<'a, Message> Widget<Message, IcedTheme, Renderer> for VideoControls<'a, Message>
where
    Message: Clone + 'a,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        // A cache hit (already `Loaded` the moment this widget is built)
        // skips the fade entirely rather than animating in every time the
        // same row is scrolled back into view.
        let phase = match self.cell.state().read().as_ref() {
            MediaState::Loaded { .. } => Phase::Done,
            // Nothing is read from the media store until the row asks for it,
            // so a video starts out waited for rather than loading.
            MediaState::LoadNotStarted { .. } => Phase::NotStarted,
            // `Loading`/`Failed`: the fetch is already underway (or already
            // failed) elsewhere
            _ => Phase::Pending,
        };
        tree::State::new(State::new(phase))
    }

    fn diff(&mut self, tree: &mut Tree) {
        let phase = tree.state.downcast_ref::<State>().phase;

        if tree.children.len() < 4 {
            tree.children.resize_with(4, Tree::empty);
        }
        tree.children[0].diff(self.ensure_content(phase));
        tree.children[1].diff(self.ensure_bar());
        tree.children[2].diff(self.ensure_status_overlay(phase));
        tree.children[3].diff(self.ensure_not_started(phase));
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: Fill,
            height: Fill,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let phase = tree.state.downcast_ref::<State>().phase;

        self.ensure_content(phase)
            .layout(&mut tree.children[0], renderer, limits);
        tree.children[0].translation = Vector::ZERO;

        let size = tree.children[0].size;
        tree.size = size;

        self.ensure_bar().layout(
            &mut tree.children[1],
            renderer,
            &layout::Limits::new(
                Size::new(size.width, 0.0),
                Size::new(size.width, size.height),
            ),
        );
        let bar_height = tree.children[1].size.height;

        let amount = if self.video().is_some() {
            tree.state.downcast_ref::<State>().amount()
        } else {
            0.0
        };
        tree.children[1].translation = Vector::new(0.0, size.height - bar_height * amount);

        self.ensure_status_overlay(phase).layout(
            &mut tree.children[2],
            renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let overlay_size = tree.children[2].size;
        tree.children[2].translation = Vector::new(
            (size.width - overlay_size.width) / 2.0,
            (size.height - overlay_size.height) / 2.0,
        );

        self.ensure_not_started(phase).layout(
            &mut tree.children[3],
            renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        tree.children[3].translation = Vector::ZERO;
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds(), viewport);
        let phase = tree.state.downcast_ref::<State>().phase;

        let mut children = layout.iter_mut(&mut tree.children);
        if let Some((child_layout, child_tree)) = children.next() {
            self.ensure_content(phase).operate(
                child_tree,
                child_layout,
                viewport,
                renderer,
                operation,
            );
        }
        if let Some((child_layout, child_tree)) = children.next() {
            self.ensure_bar()
                .operate(child_tree, child_layout, viewport, renderer, operation);
        }
        let _ = children.next(); // Skip status overlay (index 2)
        if let Some((child_layout, child_tree)) = children.next() {
            self.ensure_not_started(phase).operate(
                child_tree,
                child_layout,
                viewport,
                renderer,
                operation,
            );
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();

        // Every cursor move restarts the fullscreen idle timer and brings the
        // bar back into view right away.
        if self.is_fullscreen && matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. })) {
            tree.state.downcast_mut::<State>().last_cursor_move = Some(Instant::now());
            shell.request_redraw();
        }

        {
            let phase = tree.state.downcast_ref::<State>().phase;
            let mut children = layout.iter_mut(&mut tree.children);
            if let Some((content_layout, content_tree)) = children.next() {
                self.ensure_content(phase).update(
                    content_tree,
                    event,
                    content_layout,
                    cursor,
                    renderer,
                    shell,
                    viewport,
                );
            }
        }

        if shell.is_event_captured() {
            return;
        }

        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            let status = self.download_status();
            let video = self.video();
            let size = Size::new(bounds.width, bounds.height);

            // Phase transitions.
            {
                let state = tree.state.downcast_mut::<State>();

                match state.phase {
                    Phase::NotStarted
                        if !matches!(
                            self.cell.state().read().as_ref(),
                            MediaState::LoadNotStarted { .. }
                        ) =>
                    {
                        state.phase = Phase::Pending;
                    }
                    // Always fades
                    Phase::Pending if video.is_some() => {
                        state.phase = match scaled_duration(FADE_DURATION, self.animation_scale) {
                            Some(duration) => Phase::Fading(Instant::now(), duration),
                            // Animations disabled: no crossfade.
                            None => Phase::Done,
                        };
                    }
                    Phase::Fading(started, duration) if started.elapsed() >= duration => {
                        state.phase = Phase::Done;
                    }
                    _ => {}
                }

                // Pressing play on a video that was already downloaded should
                // start it, not just show its first frame.
                if !matches!(state.phase, Phase::NotStarted)
                    && state.autoplay
                    && let Some(video) = &video
                {
                    state.autoplay = false;
                    video.set_paused(false);
                }
            }
            let phase = tree.state.downcast_ref::<State>().phase;

            // `download_status()` reflects `media_processor`'s own tracked
            // progress, which deliberately keeps a `Completed`/`Failed` entry
            // around forever once set (the header's own download indicator
            // relies on that to keep showing the last outcome) -- so it never
            // naturally goes back to `None` on its own. Once this video's own
            // `Phase` is `Done` there's nothing left for *this* overlay to
            // say regardless of what that still reports, so it's forced to
            // `None` here rather than leaning on `status_alpha(Done) == 0.0`
            // alone to hide it: this also stops `status.is_some()` below from
            // keeping the redraw loop spinning forever once settled.
            let status = if matches!(phase, Phase::Done) {
                None
            } else {
                status
            };

            self.rebuild_content(tree, renderer, size, phase);
            self.rebuild_not_started(tree, renderer, size, phase);
            self.rebuild_status_overlay(tree, renderer, size, status.as_ref(), phase);

            // `animated_button` only advances its hover transition on
            // `RedrawRequested`, so the not-started overlay has to see it too.
            if matches!(phase, Phase::NotStarted)
                && let Some((ns_layout, ns_tree)) = layout.iter_mut(&mut tree.children).nth(3)
                && let Some(not_started) = &mut self.not_started
            {
                let mut local_bus = Bus::new();
                let mut local_shell = shell.local(&mut local_bus);
                not_started.update(
                    ns_tree,
                    event,
                    ns_layout,
                    cursor,
                    renderer,
                    &mut local_shell,
                    viewport,
                );
                shell.request_redraw_at(local_shell.redraw_request());
            }

            let mut bar_animating = false;

            if let Some(video) = &video
                && !matches!(phase, Phase::Pending)
            {
                let (amount, transitioning, dragging_active, paused, progress) = {
                    let state = tree.state.downcast_mut::<State>();

                    let hovered = cursor.is_over(bounds);
                    // Only hovering shows the bar, a paused video keeps
                    // nothing on screen but the picture itself. In fullscreen
                    // it also goes away again once the cursor rests, starting
                    // the count when the bar first comes up.
                    let moved = *state.last_cursor_move.get_or_insert_with(Instant::now);
                    let resting = self.is_fullscreen && moved.elapsed() >= IDLE_TIMEOUT;
                    let target_shown = (hovered && !resting) || state.dragging.is_some();
                    if target_shown != state.shown {
                        state.transition = scaled_duration(SLIDE_DURATION, self.animation_scale)
                            .map(|duration| (state.shown, Instant::now(), duration));
                        state.shown = target_shown;
                    }

                    if let Some(value) = state.dragging
                        && state.last_seeked != Some(value)
                    {
                        state.last_seeked = Some(value);
                        // TODO: Make this performant enough so it can be done live
                        // let target = video.duration().mul_f32(value);
                        // if let Err(error) = video.seek(target, false) {
                        //     tracing::warn!(?error, "failed to seek video");
                        // }
                    }

                    (
                        state.amount(),
                        state
                            .transition
                            .is_some_and(|(_, started, duration)| started.elapsed() < duration),
                        state.dragging.is_some(),
                        video.paused(),
                        self.progress(state.dragging),
                    )
                };

                let volume = video.volume_state();
                let bar_height = self.rebuild_bar(
                    tree,
                    renderer,
                    bounds.width,
                    bounds.height,
                    paused,
                    progress,
                    volume.muted(),
                    volume.volume(),
                    self.is_fullscreen,
                    video.eos(),
                    dragging_active,
                );
                tree.children[1].translation =
                    Vector::new(0.0, bounds.height - bar_height * amount);

                // Fullscreen has to keep redrawing while the bar is in view:
                // that is how the idle timeout below gets noticed.
                bar_animating = transitioning
                    || (amount > 0.0 && !paused)
                    || dragging_active
                    || (self.is_fullscreen && amount > 0.0);
            } else {
                self.rebuild_bar_empty(tree, renderer, bounds.width);
                tree.children[1].translation = Vector::new(0.0, bounds.height);
            }

            self.rebuild_status_overlay(tree, renderer, size, status.as_ref(), phase);

            if matches!(phase, Phase::Pending | Phase::Fading(..))
                || bar_animating
                || status.is_some()
            {
                shell.request_redraw();
            }

            return;
        }

        let phase = tree.state.downcast_ref::<State>().phase;

        let mut local_bus = Bus::new();
        let mut local_shell = shell.local(&mut local_bus);

        if matches!(phase, Phase::NotStarted)
            && let Some((ns_layout, ns_tree)) = layout.iter_mut(&mut tree.children).nth(3)
            && let Some(not_started) = &mut self.not_started
        {
            not_started.update(
                ns_tree,
                event,
                ns_layout,
                cursor,
                renderer,
                &mut local_shell,
                viewport,
            );
        }

        if let Some(video) = self.video() {
            let amount = tree.state.downcast_ref::<State>().amount();

            if amount >= 0.5 {
                let paused = video.paused();
                let dragging = tree.state.downcast_ref::<State>().dragging;
                let progress = self.progress(dragging);
                let volume = video.volume_state();

                self.rebuild_bar(
                    tree,
                    renderer,
                    bounds.width,
                    bounds.height,
                    paused,
                    progress,
                    volume.muted(),
                    volume.volume(),
                    self.is_fullscreen,
                    video.eos(),
                    dragging.is_some(),
                );

                if let Some((bar_layout, bar_tree)) = layout.iter_mut(&mut tree.children).nth(1)
                    && let Some(bar) = &mut self.bar
                {
                    bar.update(
                        bar_tree,
                        event,
                        bar_layout,
                        cursor,
                        renderer,
                        &mut local_shell,
                        viewport,
                    );
                }
            }
        }

        shell.invalidate(local_shell.invalidation());
        shell.request_redraw_at(local_shell.redraw_request());
        if local_shell.is_event_captured() {
            shell.capture_event();
        }

        if local_bus.is_empty() {
            return;
        }

        let state = tree.state.downcast_mut::<State>();
        for (message, _receipt) in local_bus.drain() {
            match message {
                Local::VideoPressed => {
                    if let Some(video) = self.video() {
                        // The two clicks of a double click cancel each other
                        // out, so all that is left is the fullscreen toggle.
                        let double = state
                            .last_video_press
                            .is_some_and(|at| at.elapsed() < DOUBLE_CLICK);
                        state.last_video_press = if double { None } else { Some(Instant::now()) };
                        video.set_paused(!video.paused());

                        if double && let Some(message) = &self.on_fullscreen_toggle {
                            shell.publish(message.clone());
                        }
                    }
                }
                Local::TogglePause => {
                    if let Some(video) = self.video() {
                        video.set_paused(!video.paused());
                    }
                }
                Local::Seek(value) => {
                    if let Some(video) = self.video() {
                        if state.dragging.is_none() {
                            state.resume_after_drag = !video.paused();
                            video.set_paused(true);
                        }
                        state.dragging = Some(value);
                    }
                }
                Local::SeekReleased => {
                    if let Some(video) = self.video()
                        && let Some(value) = state.dragging.take()
                    {
                        let target = video.duration().mul_f32(value);
                        if let Err(error) = video.seek(target, false) {
                            tracing::warn!(?error, "failed to seek video");
                        }
                        video.set_paused(!state.resume_after_drag);
                    }
                }
                Local::StartDownload => {
                    self.cell.start_loading::<LoadedVideo>(false);
                    shell.request_redraw();
                }
                Local::StartPlayback => {
                    state.autoplay = true;
                    self.cell.clone().start_loading::<LoadedVideo>(false);
                    shell.request_redraw();
                }
                Local::ToggleMute => {
                    if let Some(video) = self.video() {
                        let volume = video.volume_state();
                        volume.set_muted(!volume.muted());
                        shell.request_redraw();
                    }
                }
                Local::SetVolume(value) => {
                    if let Some(video) = self.video() {
                        let volume = video.volume_state();
                        volume.set_volume(value);
                        // A drag away from zero is clearly meant to be heard.
                        if value > 0.0 {
                            volume.set_muted(false);
                        }
                        shell.request_redraw();
                    }
                }
                Local::ToggleFullscreen => {
                    if let Some(message) = &self.on_fullscreen_toggle {
                        shell.publish(message.clone());
                    }
                }
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let amount = tree.state.downcast_ref::<State>().amount();

        if amount >= 0.5
            && let Some(bar) = &self.bar
            && let Some((bar_layout, bar_tree)) = layout.iter(&tree.children).nth(1)
        {
            let interaction =
                bar.mouse_interaction(bar_tree, bar_layout, cursor, viewport, renderer);
            if interaction != mouse::Interaction::default() {
                return interaction;
            }
        }

        let phase = tree.state.downcast_ref::<State>().phase;
        if matches!(phase, Phase::NotStarted)
            && let Some(ns) = &self.not_started
            && let Some((ns_layout, ns_tree)) = layout.iter(&tree.children).nth(3)
        {
            let interaction = ns.mouse_interaction(ns_tree, ns_layout, cursor, viewport, renderer);
            if interaction != mouse::Interaction::default() {
                return interaction;
            }
        }

        let interaction = match (&self.content, layout.iter(&tree.children).next()) {
            (Some(content), Some((content_layout, content_tree))) => {
                content.mouse_interaction(content_tree, content_layout, cursor, viewport, renderer)
            }
            _ => mouse::Interaction::default(),
        };

        // Hide the cursor along with the controls
        let state = tree.state.downcast_ref::<State>();
        if self.is_fullscreen
            && !state.shown
            && cursor.is_over(layout.bounds())
            && interaction == mouse::Interaction::default()
        {
            return mouse::Interaction::Hidden;
        }

        interaction
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &IcedTheme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };

        // Children clip against the video, not against the chat
        if let Some(content) = &self.content
            && let Some((content_layout, content_tree)) = layout.iter(&tree.children).next()
        {
            renderer.with_layer(clip, |renderer| {
                content.draw(
                    content_tree,
                    renderer,
                    theme,
                    style,
                    content_layout,
                    cursor,
                    &clip,
                );
            });
        }

        if let Some(overlay) = &self.status_overlay
            && let Some((overlay_layout, overlay_tree)) = layout.iter(&tree.children).nth(2)
        {
            renderer.with_layer(clip, |renderer| {
                overlay.draw(
                    overlay_tree,
                    renderer,
                    theme,
                    style,
                    overlay_layout,
                    cursor,
                    &clip,
                );
            });
        }

        let amount = tree.state.downcast_ref::<State>().amount();

        if amount > 0.0
            && let Some(bar) = &self.bar
            && let Some((bar_layout, bar_tree)) = layout.iter(&tree.children).nth(1)
        {
            renderer.with_layer(clip, |renderer| {
                bar.draw(bar_tree, renderer, theme, style, bar_layout, cursor, &clip);
            });
        }

        let phase = tree.state.downcast_ref::<State>().phase;
        if matches!(phase, Phase::NotStarted)
            && let Some(not_started) = &self.not_started
            && let Some((ns_layout, ns_tree)) = layout.iter(&tree.children).nth(3)
        {
            renderer.with_layer(clip, |renderer| {
                not_started.draw(ns_tree, renderer, theme, style, ns_layout, cursor, &clip);
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, IcedTheme, Renderer>> {
        let phase = tree.state.downcast_ref::<State>().phase;
        let Some((content_layout, content_tree)) = layout.iter_mut(&mut tree.children).next()
        else {
            return vec![];
        };

        self.ensure_content(phase).overlay(
            content_tree,
            content_layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

impl<'a, Message> From<VideoControls<'a, Message>> for Element<'a, Message>
where
    Message: Clone + 'a,
{
    fn from(widget: VideoControls<'a, Message>) -> Self {
        widget.boxed()
    }
}

pub fn video_fallback<'a, T: 'a>(
    message: &VideoMessage,
    theme: Theme,
) -> Box<dyn Fn(Radius, f32) -> Element<'a, T>> {
    let thumbnail = message.thumbnail().clone();
    let blur_preview = message.blur_preview().clone();

    let (width, height) = message.video().dimensions();

    Box::new(move |radius, opacity| {
        thumbnail
            .clone()
            .map(|thumbnail| {
                render_thumbnail(thumbnail.clone(), false)
                    .width(width)
                    .height(height)
                    .radius(radius)
                    .opacity(opacity)
                    .fallback(blur_fallback(blur_preview.clone(), theme))
                    .boxed()
            })
            .unwrap_or_else(|| blur_fallback(blur_preview.clone(), theme)(radius, opacity))
    })
}
