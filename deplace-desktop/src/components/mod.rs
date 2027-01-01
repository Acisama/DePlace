use std::{fmt::Debug, hash::Hash};

use animated_button::animated_button;
use deplace_core::{
    colors::DePlaceColor, formatting::format_bytes, helpers::DisplayString, settings::DataSizeUnit,
    structure::Structure, theme::Theme,
};
use iced::{
    Background, Border, Color, Element, Font, Pixels, Point, Renderer, Size, Widget as _,
    advanced::Widget,
    border::{self, Radius},
    font::Family,
    gradient::ColorStop,
    never, padding,
    widget::{
        self as w, Button, Column, Container, Row, Scrollable, Stack,
        canvas::{self, Frame, Path, Stroke},
        rich_text, span,
        text::{IntoFragment, Rich},
    },
};
use icon::phosphor_icon;

pub mod animated_background;
pub mod animated_button;
pub mod animated_number;
pub mod animated_rotate;
pub mod animation_clock;
pub mod backdrop;
pub mod background_image;
pub mod blur_background;
pub mod bounds_button;
pub mod call_grid;
pub mod collapsible;
pub mod copy_button;
pub mod corner_badge;
pub mod elapsed_time;
pub mod equal_width;
pub mod fills_parent;
pub mod floating_tile;
pub mod fps;
pub mod help_mode;
pub mod icon;
pub mod link;
pub mod moving_position;
pub mod on_appear;
pub mod pan;
pub mod pie_chart;
pub mod pie_progress;
pub mod polyicon;
pub mod profile;
pub mod render_media;
pub mod right_click;
pub mod screen_share;
pub mod shader;
pub mod skeleton;
pub mod slide;
pub mod static_checkbox;
pub mod tooltip;
pub mod track_bounds;
pub mod track_scroll;
pub mod typing_indicator;
pub mod video_controls;
pub mod volume_bar;

pub use animated_number::animated_number;
pub use animated_rotate::animated_rotate;
pub use call_grid::call_grid;
pub use collapsible::{Axis as CollapseAxis, collapsible};
pub use copy_button::copy_button;
pub use corner_badge::{CornerContent, corner_badge};
pub use elapsed_time::elapsed_time;
pub use fills_parent::fills_parent;
pub use on_appear::on_appear;
pub use pan::pan;
pub use screen_share::screen_share;
pub use skeleton::skeleton;
pub use slide::{Side as SlideSide, slide};
pub use video_controls::video_controls;
pub use volume_bar::volume_bar;

use crate::common::{ButtonStyle, DePlaceWidget, structure, theme};

pub enum GenericState<T: Clone> {
    Ready,
    Checking,
    Success(T),
    Error(String),
}

impl<T: Clone> Hash for GenericState<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            GenericState::Ready => 0.hash(state),
            GenericState::Checking => 1.hash(state),
            GenericState::Success(_) => 2.hash(state),
            GenericState::Error(e) => e.hash(state),
        }
    }
}

/// The UI font, bundled so regular text looks the same across platforms
/// instead of falling back to whatever system sans-serif font each OS ships.
pub const UI_FONT: Font = Font {
    family: Family::Name("Inter"),
    ..Font::DEFAULT
};

pub fn weighted_text<'a, T>(
    text: impl IntoFragment<'a>,
    weight: iced::font::Weight,
) -> Rich<'a, (), T> {
    rich_text([span(text).font(Font { weight, ..UI_FONT })])
}

impl<T: Clone> GenericState<T> {
    pub fn success(&self) -> Option<T> {
        match self {
            GenericState::Success(value) => Some(value.clone()),
            _ => None,
        }
    }

    pub fn ready(&self) -> bool {
        matches!(self, GenericState::Ready)
    }

    pub fn text<V>(&self, success: &str, ready: &str) -> Rich<'static, (), V> {
        let colors = theme().colors;

        let (text, color) = match self {
            GenericState::Ready => (ready.to_string(), colors.success),
            GenericState::Success(_) => (success.to_string(), colors.success),
            GenericState::Error(e) => (e.clone(), colors.error),
            GenericState::Checking => ("Checking...".to_string(), colors.offline),
        };

        weighted_text(text, iced::font::Weight::Semibold)
            .color(color)
            .size(structure().font_size)
    }
}

pub fn text_input<'a, T: 'a + Clone>(
    placeholder: impl IntoFragment<'a>,
    value: impl IntoFragment<'a>,
    theme: Theme,
    structure: Structure,
) -> w::text_input::TextInput<'a, T> {
    use w::text_input::{Status, Style};

    w::text_input(placeholder, value)
        .size(structure.font_size)
        .padding(structure.small_gap)
        .style(move |_theme, status| Style {
            background: theme.solid_bg.into(),
            border: Border {
                color: if matches!(status, Status::Focused { .. }) {
                    theme.accent.into()
                } else {
                    theme.border.into()
                },
                width: structure.border_thickness,
                radius: structure.inner_border_radius.into(),
            },
            placeholder: theme.text.muted.into(),
            selection: theme.text.muted.into(),
            value: theme.text.normal.into(),
        })
}

pub struct InsetShadow {
    radius: f32,
    color: Color,
    depth: f32,
    layers: usize,
}

impl InsetShadow {
    pub fn new(radius: f32, color: impl Into<Color>, depth: f32, layers: usize) -> Self {
        Self {
            radius,
            color: color.into(),
            depth,
            layers,
        }
    }
}

impl<Message> canvas::Program<Message> for InsetShadow {
    type State = ();

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &iced::Theme,
        bounds: iced::Rectangle,
        _: iced::advanced::mouse::Cursor,
    ) -> Vec<canvas::Geometry<Renderer>> {
        let mut frame = Frame::new(renderer, bounds.size());

        for i in 0..self.layers {
            let t = i as f32 / self.layers as f32; // 0.0 at the edge, 1.0 at `depth`
            // Start slightly inside the container's own clipped edge so the stroke
            // (which straddles its path) never bleeds past the boundary and hits the
            // degenerate radius == size/2 corner-arc case, which showed up as flattened
            // poles on the outermost ring.
            let inset = 1.0 + t * self.depth;
            let alpha = self.color.a * (1.0 - t).powf(2.0); // falls off quadratically inward

            let path = Path::rounded_rectangle(
                Point::new(inset, inset),
                Size::new(bounds.width - inset * 2.0, bounds.height - inset * 2.0),
                (self.radius - inset).max(0.0).into(), // shrink the radius as we inset, same as the outer shape
            );

            frame.stroke(
                &path,
                Stroke::default()
                    .with_color(Color {
                        a: alpha,
                        ..self.color
                    })
                    .with_width(self.depth / self.layers as f32 * 1.5),
            );
        }

        vec![frame.into_geometry()]
    }
}

pub trait MapElementExt<'a, Message, Theme, Renderer> {
    fn map_el<B>(self, f: impl Fn(Message) -> B + 'a) -> Element<'a, B, Theme, Renderer>
    where
        B: 'static;
}

impl<'a, Message, Theme, Renderer, W> MapElementExt<'a, Message, Theme, Renderer> for W
where
    Message: 'static,
    Theme: 'static,
    Renderer: iced::advanced::Renderer + 'static,
    W: Widget<Message, Theme, Renderer> + 'a,
{
    fn map_el<B>(self, f: impl Fn(Message) -> B + 'a) -> Element<'a, B, Theme, Renderer>
    where
        B: 'static,
    {
        self.map(f).boxed()
    }
}

pub trait IcedColorExt {
    fn scale_lightness(&self, factor: f32) -> Self;
}
impl IcedColorExt for iced::Color {
    fn scale_lightness(&self, factor: f32) -> Self {
        iced::Color::from_rgba(self.r * factor, self.g * factor, self.b * factor, self.a)
    }
}

pub trait IcedWidget<T, V> {
    fn update(&mut self, message: T) -> Option<V>;
    fn view(&self) -> iced::Element<'static, T>;
}

pub trait StatusExt {
    fn active(&self) -> bool;
}

impl StatusExt for w::button::Status {
    fn active(&self) -> bool {
        matches!(self, Self::Hovered | Self::Pressed)
    }
}

impl StatusExt for w::text_input::Status {
    fn active(&self) -> bool {
        matches!(self, Self::Focused { .. })
    }
}

impl StatusExt for w::text_editor::Status {
    fn active(&self) -> bool {
        matches!(self, Self::Focused { .. })
    }
}

impl StatusExt for w::scrollable::Status {
    fn active(&self) -> bool {
        matches!(self, Self::Dragged { .. })
    }
}

impl StatusExt for sweeten::widget::toggler::Status {
    fn active(&self) -> bool {
        matches!(self, Self::Active { .. })
    }
}

pub fn themed_scrollable<'a, T: 'a, W>(
    content: W,
    theme: Theme,
    structure: Structure,
) -> Scrollable<'a, T, W> {
    w::scrollable(content)
        .style(move |_, status| {
            let border = Border {
                color: Color::TRANSPARENT,
                width: structure.border_thickness,
                radius: structure.inner_border_radius.into(),
            };

            let rail = w::scrollable::Rail {
                background: None,
                border,
                scroller: w::scrollable::Scroller {
                    background: theme.solid_hover_bg.into(),
                    border: border.color(if status.active() {
                        theme.accent
                    } else {
                        theme.border
                    }),
                },
            };

            w::scrollable::Style {
                vertical_rail: rail,
                horizontal_rail: rail,
                gap: None,
                container: w::container::Style::default(),
                auto_scroll: w::scrollable::AutoScroll {
                    background: theme.solid_hover_bg.into(),
                    border: Border {
                        color: theme.border.into(),
                        width: structure.border_thickness,
                        radius: structure.inner_border_radius.into(),
                    },
                    shadow: Default::default(),
                    icon: theme.accent.into(),
                },
            }
        })
        .smooth_scroll(true)
        .auto_scroll(true)
}

pub trait CopyTextExt {
    fn copy_text(text: String) -> Self;
}

#[derive(Debug, Clone, Copy, Hash, PartialEq)]
pub enum MediaType {
    Image,
    Video,
}

impl DisplayString for MediaType {
    fn display_string(&self) -> String {
        match self {
            MediaType::Image => "Image".to_string(),
            MediaType::Video => "Video".to_string(),
        }
    }
}

pub trait Explainable<'a, Message, Entity, Theme, Renderer>
where
    Message: 'a,
    Renderer: iced::advanced::Renderer,
    Self: Widget<Message, Theme, Renderer>,
{
    fn explain_white(self) -> impl Widget<Message, Theme, Renderer>;
}

impl<'a, Message, Entity, Theme, Renderer> Explainable<'a, Message, Entity, Theme, Renderer>
    for Entity
where
    Message: 'a,
    Renderer: iced::advanced::Renderer,
    Entity: Widget<Message, Theme, Renderer>,
{
    fn explain_white(self) -> impl Widget<Message, Theme, Renderer> {
        self.explain(Color::WHITE)
    }
}

pub fn close_button<'a, T: Clone + 'a>(
    on_press: T,
    button_size: f32,
    container_size: f32,
) -> Element<'a, T> {
    let theme = theme();
    let structure = structure();

    // Both dimensions are known up front from the caller's own layout
    // constants, so there's no need to measure anything via `responsive`:
    // the margin here is derived the same way `Header::button_padding`
    // derives its own, just generalized to whatever row this is placed in.
    let side = container_size.min(button_size);
    let padding_amount = ((container_size - side) / 2.0).max(0.0);

    w::container(
        w::container(
            animated_button(
                phosphor_icon(phosphor_svgs::icon::x::BOLD).size(structure.chat.text_size),
            )
            .padding(structure.small_gap / 2.0)
            .style(ButtonStyle::from_color(
                theme.colors.error,
                structure.semi_large_border_radius(),
                theme,
                structure,
            ))
            .on_press(on_press.clone()),
        )
        .width(side)
        .height(side),
    )
    .width(side + padding_amount)
    .height(container_size)
    .padding(
        padding::top(padding_amount)
            .bottom(padding_amount)
            .right(padding_amount),
    )
    .boxed()
}

pub trait ColoredRounded<'a, T: 'a>
where
    Self: Sized,
{
    fn colored_rounded(self, color: impl Into<Background>, rounded: impl Into<Radius>) -> Self;
    fn maybe_colored_rounded<C: Into<Background>>(
        self,
        color: Option<C>,
        rounded: impl Into<Radius>,
    ) -> Self;
    fn colored_rounded_with_border(
        self,
        color: impl Into<Background>,
        radius: impl Into<Radius>,
        thickness: f32,
        border_color: impl Into<Color>,
    ) -> Self;
}

impl<'a, T: 'a> ColoredRounded<'a, T> for Container<'a, T> {
    fn colored_rounded(self, color: impl Into<Background>, rounded: impl Into<Radius>) -> Self {
        let background = color.into();
        let rounded = rounded.into();
        self.style(move |_| w::container::Style {
            background: Some(background),
            border: border::rounded(rounded),
            ..Default::default()
        })
    }

    fn maybe_colored_rounded<C: Into<Background>>(
        self,
        color: Option<C>,
        rounded: impl Into<Radius>,
    ) -> Self {
        let rounded = rounded.into();
        let color = color.map(|c| c.into());
        self.style(move |_| w::container::Style {
            background: color,
            border: border::rounded(rounded),
            ..Default::default()
        })
    }

    fn colored_rounded_with_border(
        self,
        color: impl Into<Background>,
        radius: impl Into<Radius>,
        thickness: f32,
        border_color: impl Into<Color>,
    ) -> Self {
        let radius = radius.into();
        let color = color.into();
        let border_color = border_color.into();

        self.style(move |_| w::container::Style {
            background: Some(color),
            border: Border {
                color: border_color,
                width: thickness,
                radius,
            },
            ..Default::default()
        })
    }
}

pub trait ButtonTheme {
    #[allow(clippy::too_many_arguments)]
    fn deplace_style(
        self,
        bg: Option<Background>,
        hover_bg: Option<Background>,
        text_color: impl Into<Color>,
        hover_text_color: impl Into<Color>,
        border_radius: impl Into<Radius>,
        border_thickness: f32,
        border_color: impl Into<Color>,
        hovered_border_color: impl Into<Color>,
    ) -> Self;
}

impl<'a, Message: 'a, W> ButtonTheme for Button<'a, Message, W> {
    fn deplace_style(
        self,
        bg: Option<Background>,
        hover_bg: Option<Background>,
        text_color: impl Into<Color>,
        hover_text_color: impl Into<Color>,
        border_radius: impl Into<Radius>,
        border_thickness: f32,
        border_color: impl Into<Color>,
        hovered_border_color: impl Into<Color>,
    ) -> Self {
        let text_color = text_color.into();
        let hover_text_color = hover_text_color.into();
        let border_color = border_color.into();
        let hovered_border_color = hovered_border_color.into();
        let border_radius = border_radius.into();

        self.style(move |_, status| w::button::Style {
            background: if status.active() { bg } else { hover_bg },
            text_color: if status.active() {
                text_color
            } else {
                hover_text_color
            },
            border: Border {
                color: if status.active() {
                    border_color
                } else {
                    hovered_border_color
                },
                width: border_thickness,
                radius: border_radius,
            },
            ..Default::default()
        })
    }
}

pub trait PushElement<'a, Message: 'a, Content: DePlaceWidget<Message> + 'a> {
    fn push_element(self, element: Content) -> Self;
}

impl<'a, Message: 'a, Content: DePlaceWidget<Message> + 'a> PushElement<'a, Message, Content>
    for Column<Element<'a, Message>>
{
    fn push_element(self, element: Content) -> Self {
        self.push(element.boxed())
    }
}

impl<'a, Message: 'a, Content: DePlaceWidget<Message> + 'a> PushElement<'a, Message, Content>
    for Row<Element<'a, Message>>
{
    fn push_element(self, element: Content) -> Self {
        self.push(element.boxed())
    }
}

impl<'a, Message: 'a, Content: DePlaceWidget<Message> + 'a> PushElement<'a, Message, Content>
    for Stack<Element<'a, Message>>
{
    fn push_element(self, element: Content) -> Self {
        self.push(element.boxed())
    }
}

pub fn color_stops<C: Into<Color>>(
    colors: impl IntoIterator<Item = (f32, C)>,
) -> impl IntoIterator<Item = ColorStop> {
    colors.into_iter().map(|(offset, color)| ColorStop {
        offset,
        color: color.into(),
    })
}

/// Approximates a gradient that travels along the hue channel of HSL (rather than
/// cutting straight through RGB space, which washes out the midpoint) by baking 8
/// stops along the shortest arc between the two hues.
pub fn hue_gradient_stops(start: Color, end: Color) -> [ColorStop; 8] {
    let [start_h, start_s, start_l, start_a] = DePlaceColor {
        r: start.r,
        g: start.g,
        b: start.b,
        a: start.a,
    }
    .to_hsla();
    let [end_h, end_s, end_l, end_a] = DePlaceColor {
        r: end.r,
        g: end.g,
        b: end.b,
        a: end.a,
    }
    .to_hsla();

    let mut delta_h = (end_h - start_h) % 360.0;
    if delta_h > 180.0 {
        delta_h -= 360.0;
    } else if delta_h < -180.0 {
        delta_h += 360.0;
    }

    std::array::from_fn(|index| {
        let offset = index as f32 / 7.0;
        let color = DePlaceColor::from_hsla(
            (start_h + delta_h * offset).rem_euclid(360.0),
            start_s + (end_s - start_s) * offset,
            start_l + (end_l - start_l) * offset,
            start_a + (end_a - start_a) * offset,
        );

        ColorStop {
            offset,
            color: color.to_iced(),
        }
    })
}

/// An iced button with no padding and no background
pub fn default_button<'a, Message, Content: DePlaceWidget<Message>>(
    content: Content,
) -> Button<'a, Message, Content> {
    w::button(content)
        .style(move |_, _| w::button::Style {
            background: None,
            ..Default::default()
        })
        .padding(0.0)
}

/// Renders a media label with a caption and optional size.
pub fn render_media_label<'a, T: 'a>(
    name: String,
    size: Option<u64>,
    size_unit: DataSizeUnit,
    text_size: impl Into<Pixels>,
) -> Element<'a, T> {
    let theme = theme();
    let text_size = text_size.into();
    let mut spans = vec![span(name).color(theme.text.normal).size(text_size)];

    if let Some(size) = size {
        spans.push(
            span(format!("  ({})", format_bytes(size, size_unit)))
                .color(theme.text.dim)
                .size(text_size),
        );
    }

    w::rich_text(spans)
        .on_link_click(never)
        .wrapping(w::text::Wrapping::WordOrGlyph)
        .boxed()
}

#[derive(Debug, Clone, Copy)]
pub struct HoveredProperty<T: Clone + Debug + Copy> {
    normal: T,
    hovered: T,
}

impl<T: Clone + Debug + Copy> HoveredProperty<T> {
    pub fn new(normal: impl Into<T>, hovered: impl Into<T>) -> Self {
        Self {
            normal: normal.into(),
            hovered: hovered.into(),
        }
    }

    pub fn both(both: impl Into<T>) -> Self {
        let normal = both.into();
        Self::new(normal, normal)
    }

    pub fn get(self, hovered: bool) -> T {
        if hovered { self.hovered } else { self.normal }
    }

    pub fn hovered(self, hovered: impl Into<T>) -> Self {
        Self::new(self.normal, hovered.into())
    }

    pub fn normal(self, normal: impl Into<T>) -> Self {
        Self::new(normal.into(), self.hovered)
    }

    pub fn normal_with_on_hover(normal: impl Into<T>, on_hover: impl FnOnce(T) -> T) -> Self {
        let normal = normal.into();
        Self::new(normal, on_hover(normal))
    }
}

impl<T: Default + Clone + Debug + Copy> Default for HoveredProperty<T> {
    fn default() -> Self {
        Self::new(T::default(), T::default())
    }
}
