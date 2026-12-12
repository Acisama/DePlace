use std::f32::consts::{FRAC_PI_2, TAU};
use std::time::{Duration, Instant};

use crate::components::animation_clock::elapsed_seconds;
use crate::helpers::{default_animation_scale, scaled_duration};

const HOVER_DURATION: Duration = Duration::from_millis(100);

/// How many times per second the arc of a spinner goes around.
const SPIN_SPEED: f32 = 0.8;

/// Which share of the circle that arc covers.
const SPIN_SHARE: f32 = 0.3;

use iced::advanced::svg;
use iced::widget::canvas::{self, Canvas, Frame, Geometry, Path, Stroke, path::Arc};
use iced::{Color, Element, Event, Length, Radians, Rectangle, Renderer, Theme, Widget, mouse};

pub struct PieProgress {
    pub value: f32, // 0.0..=1.0
    pub color: Color,
    pub thickness: f32,
    pub icon: Option<svg::Handle>,
    /// Multiplier for the hover animation, `0.0` disables it.
    pub animation_scale: f32,
    /// Turn a short arc around the icon forever instead of filling the ring
    /// up to `value`, for work that is running but has no progress to show.
    pub spinning: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PieState {
    hovered: bool,
    hover_changed: Option<Instant>,
}

impl<Message> canvas::Program<Message> for PieProgress {
    type State = PieState;

    fn update(
        &self,
        state: &mut PieState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let duration = scaled_duration(HOVER_DURATION, self.animation_scale);

        if let Event::Window(iced::window::Event::RedrawRequested(_)) = event
            && self.spinning
        {
            // Ask for the next frame so the arc keeps turning, a spinner
            // does nothing else
            return Some(canvas::Action::request_redraw());
        }

        if let Event::Window(iced::window::Event::RedrawRequested(_)) = event
            && let Some(duration) = duration
            && state
                .hover_changed
                .is_some_and(|at| at.elapsed() < duration)
        {
            return Some(canvas::Action::request_redraw());
        }

        if let Event::Mouse(mouse::Event::CursorMoved { .. }) = event {
            let hovered = cursor.is_over(bounds);
            if hovered != state.hovered {
                state.hovered = hovered;
                state.hover_changed = duration.map(|_| Instant::now());
                return Some(canvas::Action::request_redraw());
            }
        }
        None
    }

    fn draw(
        &self,
        state: &PieState,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let center = frame.center();
        let edge = bounds.width.min(bounds.height) / 2.0 - 0.5;

        if self.spinning {
            let thickness = self.thickness;
            let ring_radius = edge - thickness / 2.0;
            let inner = edge - 2.0 * thickness - thickness / 2.0;

            // The arc starts where the shared clock stands now, so it keeps
            // turning for as long as the spinner is on screen
            let start = elapsed_seconds() * SPIN_SPEED * TAU;
            let arc = Path::new(|b| {
                b.arc(Arc {
                    center,
                    radius: ring_radius,
                    start_angle: Radians(start),
                    end_angle: Radians(start + SPIN_SHARE * TAU),
                });
            });
            frame.stroke(
                &arc,
                Stroke::default()
                    .with_width(thickness)
                    .with_color(self.color),
            );

            if let Some(handle) = &self.icon {
                draw_icon(handle, &mut frame, center, inner, self.color);
            }

            return vec![frame.into_geometry()];
        }

        // Animation progress: 0.0 = not hovered, 1.0 = fully hovered
        let t = match (
            state.hover_changed,
            scaled_duration(HOVER_DURATION, self.animation_scale),
        ) {
            (Some(at), Some(duration)) => {
                (at.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0)
            }
            _ => 1.0,
        };
        let t = t * t * (3.0 - 2.0 * t); // smoothstep easing
        let p = if state.hovered { t } else { 1.0 - t };

        let thickness = self.thickness * (1.0 + p); // thickness -> 2 * thickness
        let ring_radius = edge - thickness / 2.0; // grow inward, never clipped
        let inner = edge - 2.0 * thickness - thickness / 2.0; // gap grows with the ring
        let color = self.color;

        // Outline ring
        frame.stroke(
            &Path::circle(center, ring_radius),
            Stroke::default().with_width(thickness).with_color(color),
        );

        // Filled pie, sweeping from empty to a full circle as value goes 0 -> 1
        let v = self.value.clamp(0.0, 1.0);
        if v >= 1.0 {
            frame.fill(&Path::circle(center, inner), color);
        } else if v > 0.0 {
            let start = -FRAC_PI_2; // 12 o'clock
            let pie = Path::new(|b| {
                // `arc` starts its own sub-path at the arc's start point, so the
                // center has to be connected explicitly before closing back to it.
                b.arc(Arc {
                    center,
                    radius: inner,
                    start_angle: Radians(start),
                    end_angle: Radians(start + v * TAU),
                });
                b.line_to(center);
                b.close();
            });
            frame.fill(&pie, color);
        }

        // Icon fills the same inner radius the pie itself draws to, so its
        // gap to the ring scales together with the ring's hover animation.
        // Phosphor's "fill" glyphs are inscribed with their own margin inside
        // a 256x256 viewBox (e.g. check-circle-fill's circle has radius 104
        // out of 128), so scale the drawn icon up to compensate.
        if let Some(handle) = &self.icon {
            draw_icon(handle, &mut frame, center, inner, color);
        }

        vec![frame.into_geometry()]
    }
}

/// Draws the icon in the middle of the ring.
///
/// Phosphor's filled icons leave a margin inside their 256 by 256 box, so the
/// icon is drawn a bit larger to sit flush with the ring the pie draws.
fn draw_icon(
    handle: &svg::Handle,
    frame: &mut Frame,
    center: iced::Point,
    inner: f32,
    color: Color,
) {
    const PHOSPHOR_FILL_INSET: f32 = 128.0 / 104.0;
    let icon_radius = inner * PHOSPHOR_FILL_INSET;
    let icon_bounds = Rectangle::new(
        iced::Point::new(center.x - icon_radius, center.y - icon_radius),
        iced::Size::new(icon_radius * 2.0, icon_radius * 2.0),
    );
    frame.draw_svg(icon_bounds, svg::Svg::new(handle.clone()).color(color));
}

pub fn pie_progress<'a, Message: 'a>(
    value: f32,
    size: impl Into<Length>,
    color: impl Into<Color>,
    thickness: f32,
    icon: Option<&'static str>,
) -> Element<'a, Message> {
    let size = size.into();
    Canvas::new(PieProgress {
        value,
        color: color.into(),
        thickness,
        icon: icon.map(|svg_content| svg::Handle::from_memory(svg_content.as_bytes())),
        animation_scale: default_animation_scale(),
        spinning: false,
    })
    .width(size)
    .height(size)
    .boxed()
}

/// An icon with a short arc turning around it, for something that is running
/// but has no progress to report, like a call stream that is being set up.
pub fn spinner<'a, Message: 'a>(
    icon: &'static str,
    size: impl Into<Length>,
    color: impl Into<Color>,
    thickness: f32,
) -> Element<'a, Message> {
    let size = size.into();
    Canvas::new(PieProgress {
        value: 0.0,
        color: color.into(),
        thickness,
        icon: Some(svg::Handle::from_memory(icon.as_bytes())),
        animation_scale: default_animation_scale(),
        spinning: true,
    })
    .width(size)
    .height(size)
    .boxed()
}
