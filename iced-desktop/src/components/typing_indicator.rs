use std::f32::consts::TAU;
use std::time::Duration;

use iced::advanced::widget::{Meta, Tree, tree};
use iced::advanced::{Layout, Renderer as _, Shell, Widget, layout, mouse, renderer};
use iced::{Background, Border, Color, Element, Length, Point, Rectangle, Size, window};

use crate::common::*;

const DOT_COUNT: usize = 3;
/// Gap between dots at full size, expressed as a fraction of `dot_size`.
const DOT_GAP_RATIO: f32 = 0.35;
/// Phase offset between adjacent dots (in cycles) for the left-to-right wave.
const DOT_PHASE_STEP: f32 = 0.16;

/// A Discord-style typing indicator with three dots that shrink and grow up to
/// `dot_size` while pulsing between `base_color` and `active_color`.
pub struct TypingIndicator {
    base_color: Color,
    active_color: Color,
    size_multiplier: f32,
    dot_size: f32,
    period: Duration,
}

impl TypingIndicator {
    /// - `dot_size`: Diameter of a single dot at its peak (grown) size.
    /// - `size_multiplier`: Scale factor for the shrunk state (accepts either a
    ///   fraction `< 1.0` like `0.65`, or a ratio `> 1.0` like `1.4` where the
    ///   shrunk size is `dot_size / size_multiplier`).
    pub fn new(
        base_color: Color,
        active_color: Color,
        size_multiplier: f32,
        dot_size: f32,
    ) -> Self {
        Self {
            base_color,
            active_color,
            size_multiplier,
            dot_size,
            period: Duration::from_millis(1200),
        }
    }

    /// How long one full animation wave cycle takes.
    pub fn period(mut self, period: Duration) -> Self {
        self.period = period;
        self
    }

    /// Constant outer bounding box for all three dots at peak size so layout
    /// never shifts during animation.
    fn total_size(&self) -> Size {
        let max_diameter = self.dot_size.max(0.0);
        let width = max_diameter * (DOT_COUNT as f32 + (DOT_COUNT - 1) as f32 * DOT_GAP_RATIO);
        Size::new(width, max_diameter)
    }
}

impl Meta for TypingIndicator {}

impl<Message> Widget<Message, IcedTheme, Renderer> for TypingIndicator {
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn state(&self) -> tree::State {
        tree::State::None
    }

    fn diff(&mut self, _tree: &mut Tree) {}

    fn size(&self) -> Size<Length> {
        let total = self.total_size();
        Size {
            width: Length::Fixed(total.width),
            height: Length::Fixed(total.height),
        }
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) {
        let total = self.total_size();
        tree.size = limits.resolve(
            Length::Fixed(total.width),
            Length::Fixed(total.height),
            Size::ZERO,
        );
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        event: &iced::Event,
        _layout: Layout,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        if let iced::Event::Window(window::Event::RedrawRequested(_)) = event {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &IcedTheme,
        _renderer_style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let max_diameter = self.dot_size.max(0.0);
        if bounds.width <= 0.0 || bounds.height <= 0.0 || max_diameter <= 0.0 {
            return;
        }

        let multiplier = self.size_multiplier.max(0.01);
        let min_diameter = if multiplier <= 1.0 {
            max_diameter * multiplier
        } else {
            max_diameter / multiplier
        };

        let step_x = max_diameter * (1.0 + DOT_GAP_RATIO);
        let first_center_x = bounds.center_x() - step_x;
        let center_y = bounds.center_y();

        for i in 0..DOT_COUNT {
            let t = dot_pulse(self.period, i);
            let diameter = min_diameter + (max_diameter - min_diameter) * t;
            let radius = diameter * 0.5;
            let color = lerp_color(self.base_color, self.active_color, t);

            let center = Point::new(first_center_x + step_x * i as f32, center_y);
            let dot_bounds = Rectangle::new(
                Point::new(center.x - radius, center.y - radius),
                Size::new(diameter, diameter),
            );

            renderer.fill_quad(
                renderer::Quad {
                    bounds: dot_bounds,
                    border: Border {
                        radius: radius.into(),
                        ..Border::default()
                    },
                    ..renderer::Quad::default()
                },
                Background::Color(color),
            );
        }
    }
}

/// Staggered wave pulse in `0.0..=1.0` for dot `index`, read from the shared
/// animation clock.
fn dot_pulse(period: Duration, index: usize) -> f32 {
    let period_secs = period.as_secs_f32();
    if period_secs <= 0.0 {
        return 0.0;
    }

    let cycles = super::animation_clock::elapsed_seconds() / period_secs;
    let phase = (cycles - index as f32 * DOT_PHASE_STEP) * TAU;
    let wave = phase.sin() * 0.5 + 0.5;
    wave * wave
}

fn lerp_color(from: Color, to: Color, t: f32) -> Color {
    Color {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

impl<'a, Message> From<TypingIndicator> for Element<'a, Message>
where
    Message: 'a,
{
    fn from(widget: TypingIndicator) -> Self {
        widget.boxed()
    }
}

pub fn typing_indicator(
    base_color: impl Into<Color>,
    active_color: impl Into<Color>,
    size_multiplier: f32,
    dot_size: f32,
) -> TypingIndicator {
    TypingIndicator::new(
        base_color.into(),
        active_color.into(),
        size_multiplier,
        dot_size,
    )
}
