use std::f32::consts::{FRAC_PI_2, TAU};

use iced::advanced::text::Alignment as TextAlignment;
use iced::alignment::Vertical;
use iced::widget::canvas::{
    self, Canvas, Fill, Frame, Geometry, Path, Stroke, Style, Text, fill::Rule, path::Arc,
};
use iced::{
    Color, Element, Event, Font, Length, Point, Radians, Rectangle, Renderer, Theme, Widget as _,
    font, mouse,
};

use crate::MONO_FONT;
use crate::helpers::lerp_color;

/// How far the hover shadow reaches in from the rim, as a multiple of
/// `hover_border_width`.
const SHADOW_DEPTH_SCALE: f32 = 4.0;
/// How many concentric bands approximate the shadow's radial falloff.
const SHADOW_BANDS: u32 = 12;

const EMPTY_TEXT: &str = "No data to show";

type MessageFn<T, Message> = Box<dyn Fn(&T) -> Message>;

/// Builds up a pie chart via chained setters, e.g.
/// `pie_chart(values).gap(2.0).color(Item::color).on_press(Item::clicked)`.
pub struct PieChart<T, Message> {
    values: Vec<T>,
    height: Length,
    /// Pixel-space gap left between adjoining slices, measured along the arc.
    gap: f32,
    hover_color: Color,
    hover_border_width: f32,
    text_size: f32,
    amount: Box<dyn Fn(&T) -> f32>,
    color: Box<dyn Fn(&T) -> Color>,
    name: Box<dyn Fn(&T) -> String>,
    on_press: Option<MessageFn<T, Message>>,
    on_hover: Option<MessageFn<T, Message>>,
    /// Fires once, with the slice that was just left, whether the cursor
    /// moved into the gap/background or off the chart entirely.
    on_exit: Option<MessageFn<T, Message>>,
}

pub fn pie_chart<T, Message>(values: Vec<T>) -> PieChart<T, Message> {
    PieChart {
        values,
        height: Length::Fill,
        gap: 0.0,
        hover_color: Color::TRANSPARENT,
        hover_border_width: 0.0,
        text_size: 0.0,
        amount: Box::new(|_| 1.0),
        color: Box::new(|_| Color::WHITE),
        name: Box::new(|_| String::new()),
        on_press: None,
        on_hover: None,
        on_exit: None,
    }
}

impl<T, Message> PieChart<T, Message> {
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub fn hover_color(mut self, hover_color: impl Into<Color>) -> Self {
        self.hover_color = hover_color.into();
        self
    }

    pub fn hover_border_width(mut self, hover_border_width: f32) -> Self {
        self.hover_border_width = hover_border_width;
        self
    }

    pub fn text_size(mut self, text_size: f32) -> Self {
        self.text_size = text_size;
        self
    }

    pub fn amount(mut self, amount: impl Fn(&T) -> f32 + 'static) -> Self {
        self.amount = Box::new(amount);
        self
    }

    pub fn color(mut self, color: impl Fn(&T) -> Color + 'static) -> Self {
        self.color = Box::new(color);
        self
    }

    pub fn name(mut self, name: impl Fn(&T) -> String + 'static) -> Self {
        self.name = Box::new(name);
        self
    }

    pub fn on_press(mut self, on_press: impl Fn(&T) -> Message + 'static) -> Self {
        self.on_press = Some(Box::new(on_press));
        self
    }

    pub fn on_hover(mut self, on_hover: impl Fn(&T) -> Message + 'static) -> Self {
        self.on_hover = Some(Box::new(on_hover));
        self
    }

    pub fn on_exit(mut self, on_exit: impl Fn(&T) -> Message + 'static) -> Self {
        self.on_exit = Some(Box::new(on_exit));
        self
    }
}

impl<T, Message> PieChart<T, Message> {
    /// Horizontal distance from the rim to the shared vertical line labels on
    /// that side line up with, scaled with the label text itself so larger
    /// text still clears the rim by a proportional margin.
    fn leader_out(&self) -> f32 {
        self.text_size * (2.0 / 3.0)
    }

    /// Vertical room reserved per label when stacking a side's labels evenly;
    /// also what the chart grows its height to fit, one row per label.
    /// Scaled with the label text so rows don't crowd as it grows.
    fn label_line_spacing(&self) -> f32 {
        self.text_size * 1.6
    }

    /// Largest size the empty-state text can use while still fitting within
    /// the circle, estimated from a rough per-character width ratio since
    /// measuring the actual shaped text isn't worth the extra plumbing here.
    /// Never shrunk past half the configured text size, so a cramped chart
    /// still gets legible (if smaller) text instead of one that can vanish
    /// to nothing — and so the clamp below always has a valid min <= max.
    fn empty_text_size(&self, radius: f32) -> f32 {
        // Fraction of the diameter left for text after border breathing
        // room, and a rough per-character width relative to font size.
        let available_width = radius * 2.0 * 0.8;
        let char_count = EMPTY_TEXT.chars().count().max(1) as f32;
        let min_size = self.text_size * 0.5;
        (available_width / (char_count * 0.55)).clamp(min_size, self.text_size)
    }

    /// Margin reserved on every side so a label at the very top or bottom of
    /// the circle (where the leader line points straight up/down) still
    /// lands fully inside the canvas instead of clipping past its edge.
    fn radius(&self, bounds: Rectangle) -> f32 {
        let margin = self.leader_out() + self.text_size;
        (bounds.width.min(bounds.height) / 2.0 - margin).max(0.0)
    }

    /// Each label sits at its slice's natural height, so the more of them
    /// are stacked on one side, the taller the circle needs to be to keep
    /// them from crowding into each other.
    fn resolved_height(&self) -> Length {
        let total: f32 = self.values.iter().map(|value| (self.amount)(value)).sum();
        let mut left_count: usize = 0;
        let mut right_count: usize = 0;
        if total > 0.0 {
            let mut angle = -FRAC_PI_2;
            for value in &self.values {
                let share = (self.amount)(value) / total;
                if share <= 0.0 {
                    continue;
                }
                let end = angle + share * TAU;
                let bisector = angle + (end - angle) / 2.0;
                if bisector.cos() < 0.0 {
                    left_count += 1;
                } else {
                    right_count += 1;
                }
                angle = end;
            }
        }
        let rows = left_count.max(right_count).max(1) as f32;
        self.height.max(rows * self.label_line_spacing())
    }

    /// Finds the index of the slice that contains `position`, if any.
    ///
    /// Mirrors the sweep in `draw`: slices are laid out clockwise starting at
    /// 12 o'clock, so a hit position is converted to the same "progress
    /// around the circle starting at 12 o'clock" measure before comparing it
    /// against each slice's cumulative share.
    fn hit_index(&self, bounds: Rectangle, position: Point) -> Option<usize> {
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let dx = position.x - center.x;
        let dy = position.y - center.y;
        if dx.hypot(dy) > self.radius(bounds) {
            return None;
        }

        let total: f32 = self.values.iter().map(|value| (self.amount)(value)).sum();
        if total <= 0.0 {
            return None;
        }

        let progress = (dy.atan2(dx) + FRAC_PI_2).rem_euclid(TAU);

        let mut cumulative = 0.0;
        for (index, value) in self.values.iter().enumerate() {
            let share = (self.amount)(value) / total;
            if share <= 0.0 {
                continue;
            }
            cumulative += share * TAU;
            if progress < cumulative {
                return Some(index);
            }
        }
        (!self.values.is_empty()).then(|| self.values.len() - 1)
    }

    fn hit_test(&self, bounds: Rectangle, position: Point) -> Option<&T> {
        self.hit_index(bounds, position)
            .map(|index| &self.values[index])
    }
}

/// Switching directly from one slice to another still has to report the
/// first one's `on_exit` before the second's `on_hover`, but a single event
/// can only publish one message: `hovered` updates (and the visuals reflect
/// it) immediately, while the second message waits in `pending_enter` for
/// the redraw that publishing the first one triggers.
#[derive(Default, Clone, Copy, PartialEq)]
pub struct HoverState {
    hovered: Option<usize>,
    pending_enter: Option<usize>,
}

impl<T, Message> canvas::Program<Message> for PieChart<T, Message> {
    type State = HoverState;

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: iced::advanced::mouse::Cursor,
    ) -> iced::advanced::mouse::Interaction {
        if cursor.position_in(bounds).is_some() && self.on_press.is_some() {
            iced::advanced::mouse::Interaction::Pointer
        } else {
            iced::advanced::mouse::Interaction::None
        }
    }

    fn update(
        &self,
        state: &mut HoverState,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let hovered = cursor
                    .position_in(bounds)
                    .and_then(|position| self.hit_index(bounds, position));
                if hovered == state.hovered {
                    return None;
                }
                let previous = state.hovered;
                state.hovered = hovered;

                if let Some(index) = previous
                    && let Some(on_exit) = &self.on_exit
                {
                    state.pending_enter = hovered;
                    return Some(canvas::Action::publish(on_exit(&self.values[index])));
                }
                // Publishing always triggers a redraw too, so this covers
                // both jobs at once when there's a slice to report hovering.
                if let Some(index) = hovered
                    && let Some(on_hover) = &self.on_hover
                {
                    return Some(canvas::Action::publish(on_hover(&self.values[index])));
                }
                Some(canvas::Action::request_redraw())
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                let previous = state.hovered.take()?;
                if let Some(on_exit) = &self.on_exit {
                    Some(canvas::Action::publish(on_exit(&self.values[previous])))
                } else {
                    Some(canvas::Action::request_redraw())
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let on_press = self.on_press.as_ref()?;
                let position = cursor.position_in(bounds)?;
                let value = self.hit_test(bounds, position)?;
                Some(canvas::Action::publish(on_press(value)).and_capture())
            }
            Event::Window(iced::window::Event::RedrawRequested(_)) => {
                let index = state.pending_enter.take()?;
                let on_hover = self.on_hover.as_ref()?;
                Some(canvas::Action::publish(on_hover(&self.values[index])))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &HoverState,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let center = frame.center();
        let radius = self.radius(bounds);

        let total: f32 = self.values.iter().map(|value| (self.amount)(value)).sum();
        if total <= 0.0 {
            // Nothing to show a share of, so draw just the circle's outline
            // rather than leaving the chart blank.
            frame.stroke(
                &Path::circle(center, radius),
                Stroke::default()
                    .with_width(self.hover_border_width)
                    .with_color(self.hover_color),
            );

            let text_size = self.empty_text_size(radius);

            frame.fill_text(Text {
                content: EMPTY_TEXT.to_string(),
                position: center,
                color: self.hover_color,
                size: text_size.into(),
                font: MONO_FONT,
                align_x: TextAlignment::Center,
                align_y: Vertical::Center,
                ..Text::default()
            });

            return vec![frame.into_geometry()];
        }

        let half_gap = (self.gap / 2.0).max(0.0);
        // The two straight edges of a slice are parallel offsets of the true
        // radii at `start`/`end`, each pushed inward by `half_gap`. Where an
        // offset edge crosses the outer radius, it lands `asin(half_gap /
        // radius)` past the true angle (not a linear `half_gap / radius`
        // approximation), which keeps the gap's width exactly `self.gap`
        // along its whole length instead of only at the rim.
        let half_gap_angle = if radius > 0.0 {
            (half_gap / radius).min(1.0).asin()
        } else {
            0.0
        };

        struct Slice {
            index: usize,
            start: f32,
            end: f32,
            bisector: f32,
        }

        let mut slices = Vec::new();
        let mut start = -FRAC_PI_2;
        for (index, value) in self.values.iter().enumerate() {
            let share = (self.amount)(value) / total;
            if share <= 0.0 {
                continue;
            }
            let end = start + share * TAU;
            slices.push(Slice {
                index,
                start,
                end,
                bisector: start + (end - start) / 2.0,
            });
            start = end;
        }

        for slice in &slices {
            let value = &self.values[slice.index];
            let hovered = state.hovered == Some(slice.index);

            let inset_start = slice.start + half_gap_angle;
            let inset_end = slice.end - half_gap_angle;
            if inset_end <= inset_start {
                continue;
            }

            // The slice's two edges meet not at `center` but at the point
            // where both offset edges intersect: by symmetry that's
            // `half_gap / sin(half the slice's angle)` out along the
            // bisector, which keeps the gap's width constant all the way to
            // the inner tip instead of pinching to zero at center.
            let half_theta = (slice.end - slice.start) / 2.0;
            let inner_radius = if half_theta.sin() > 1e-4 {
                (half_gap / half_theta.sin()).min(radius)
            } else {
                0.0
            };
            let inner_point = Point::new(
                center.x + inner_radius * slice.bisector.cos(),
                center.y + inner_radius * slice.bisector.sin(),
            );

            let path = Path::new(|builder| {
                // `arc` starts its own sub-path at the arc's start point, so
                // the inner point has to be connected explicitly before
                // closing back to it.
                builder.arc(Arc {
                    center,
                    radius,
                    start_angle: Radians(inset_start),
                    end_angle: Radians(inset_end),
                });
                builder.line_to(inner_point);
                builder.close();
            });
            let base_color = (self.color)(value);
            frame.fill(&path, base_color);
            if hovered {
                // Each band is the wedge's own boundary eroded inward by a
                // growing margin on *every* edge — the two straight sides as
                // well as the arc — so the shadow wraps the whole slice
                // instead of just fading away from the curved rim. `erode`
                // mirrors the gap-inset math above, treating `extra` as a
                // further perpendicular offset from the already gap-inset
                // boundary, converging toward the same tip by symmetry.
                let half_width = (inset_end - inset_start) / 2.0;
                let erode = |extra: f32| -> (f32, f32, f32, Point) {
                    let extra_angle = if radius > 0.0 {
                        (extra / radius).min(1.0).asin()
                    } else {
                        0.0
                    };
                    let extra_inner = if half_width.sin() > 1e-4 {
                        extra / half_width.sin()
                    } else {
                        0.0
                    };
                    let eroded_radius = (radius - extra).max(0.0);
                    let eroded_inner_radius = (inner_radius + extra_inner).min(eroded_radius);
                    let eroded_inner_point = Point::new(
                        center.x + eroded_inner_radius * slice.bisector.cos(),
                        center.y + eroded_inner_radius * slice.bisector.sin(),
                    );
                    (
                        inset_start + extra_angle,
                        inset_end - extra_angle,
                        eroded_radius,
                        eroded_inner_point,
                    )
                };

                let shadow_depth = (self.hover_border_width * SHADOW_DEPTH_SCALE).min(radius);
                for band in 0..SHADOW_BANDS {
                    let t0 = band as f32 / SHADOW_BANDS as f32;
                    let t1 = (band + 1) as f32 / SHADOW_BANDS as f32;
                    let (outer_start, outer_end, outer_arc_radius, outer_tip) =
                        erode(shadow_depth * t0);
                    let (inner_start, inner_end, inner_arc_radius, inner_tip) =
                        erode(shadow_depth * t1);
                    let color = lerp_color(self.hover_color, base_color, (t0 + t1) / 2.0);

                    if outer_start >= outer_end || inner_start >= inner_end {
                        continue;
                    }

                    // The outer boundary is traced one way and the inner
                    // boundary the other, so an even-odd fill rule carves
                    // the inner wedge back out, leaving just the ring
                    // between them (the two don't share the same angular
                    // width, so this can't be a simple arc-to-arc band).
                    let band_path = Path::new(|builder| {
                        builder.arc(Arc {
                            center,
                            radius: outer_arc_radius,
                            start_angle: Radians(outer_start),
                            end_angle: Radians(outer_end),
                        });
                        builder.line_to(outer_tip);
                        builder.close();

                        builder.arc(Arc {
                            center,
                            radius: inner_arc_radius,
                            start_angle: Radians(inner_end),
                            end_angle: Radians(inner_start),
                        });
                        builder.line_to(inner_tip);
                        builder.close();
                    });
                    frame.fill(
                        &band_path,
                        Fill {
                            style: Style::Solid(color),
                            rule: Rule::EvenOdd,
                        },
                    );
                }
            }

            // A slice too thin for the gap to leave anything visible has
            // nothing on the chart for its label to point at, so it gets no
            // leader line either.
            let (color, line_width) = if hovered {
                (self.hover_color, self.hover_border_width)
            } else {
                (base_color, 1.0)
            };
            let side_sign = if slice.bisector.cos() < 0.0 {
                -1.0_f32
            } else {
                1.0_f32
            };
            let rim_point = Point::new(
                center.x + radius * slice.bisector.cos(),
                center.y + radius * slice.bisector.sin(),
            );
            // The first segment exits the middle of the slice's arc along
            // the circle's normal (its bisector's radial direction); the
            // bend after it is a plain horizontal run out to the shared
            // vertical line every label on that side lines up on.
            let leader_out = self.leader_out();
            let elbow_point = Point::new(
                center.x + (radius + leader_out) * slice.bisector.cos(),
                center.y + (radius + leader_out) * slice.bisector.sin(),
            );
            let spine_x = center.x + side_sign * (radius + leader_out);
            let spine_point = Point::new(spine_x, elbow_point.y);

            let leader = Path::new(|builder| {
                builder.move_to(rim_point);
                builder.line_to(elbow_point);
                builder.line_to(spine_point);
            });
            frame.stroke(
                &leader,
                Stroke::default().with_width(line_width).with_color(color),
            );

            // Two literal spaces of padding so the gap scales with the
            // label's own font size instead of a fixed pixel amount.
            let (align_x, content) = if side_sign > 0.0 {
                (TextAlignment::Left, format!(" {}", (self.name)(value)))
            } else {
                (TextAlignment::Right, format!("{} ", (self.name)(value)))
            };
            let font = if hovered {
                Font {
                    weight: font::Weight::Bold,
                    ..MONO_FONT
                }
            } else {
                MONO_FONT
            };
            frame.fill_text(Text {
                content,
                position: Point::new(spine_x, elbow_point.y),
                color,
                size: self.text_size.into(),
                font,
                align_x,
                align_y: Vertical::Center,
                ..Text::default()
            });
        }

        vec![frame.into_geometry()]
    }
}

impl<'a, T: 'a, Message: 'a> From<PieChart<T, Message>> for Element<'a, Message> {
    fn from(chart: PieChart<T, Message>) -> Self {
        let height = chart.resolved_height();
        Canvas::new(chart)
            .width(Length::Fill)
            .height(height)
            .boxed()
    }
}
