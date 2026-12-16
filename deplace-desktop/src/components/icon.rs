use iced::{
    Color, Element, Length, Radians, Size, Widget as _,
    advanced::{
        Widget, layout,
        svg::{self, Renderer as SvgRenderer},
        widget::Meta,
    },
};

#[derive(Clone)]
pub struct PhosphorIcon {
    handle: svg::Handle,
    size: Length,
    color: Option<Color>,
    rotation: Radians,
}

impl PhosphorIcon {
    pub fn new(svg_content: &'static str) -> Self {
        Self {
            handle: svg::Handle::from_memory(svg_content.as_bytes()),
            size: Length::Fill,
            color: None,
            rotation: Radians(0.0),
        }
    }

    pub fn size(mut self, size: impl Into<Length>) -> Self {
        self.size = size.into();
        self
    }

    pub fn color(mut self, color: impl Into<Color>) -> Self {
        self.color = Some(color.into());
        self
    }

    pub fn rotation(mut self, rotation: impl Into<Radians>) -> Self {
        self.rotation = rotation.into();
        self
    }
}

impl Meta for PhosphorIcon {}

impl<Message, Theme, R: SvgRenderer> Widget<Message, Theme, R> for PhosphorIcon {
    fn size(&self) -> Size<iced::Length> {
        Size::new(self.size, self.size)
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        _renderer: &R,
        limits: &iced::advanced::layout::Limits,
    ) {
        let resolved = limits.resolve(self.size, self.size, Size::ZERO);
        let side = resolved.width.min(resolved.height);
        tree.size = Size::new(side, side);
    }

    fn draw(
        &self,
        _tree: &iced::advanced::widget::Tree,
        renderer: &mut R,
        _theme: &Theme,
        style: &iced::advanced::renderer::Style,
        layout: layout::Layout,
        _cursor: iced::advanced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        let color = self.color.unwrap_or(style.text_color);

        renderer.draw_svg(
            iced::advanced::svg::Svg::new(self.handle.clone())
                .color(color)
                .opacity(color.a)
                .rotation(self.rotation),
            layout.bounds(),
            *viewport,
        );
    }
}

impl super::animated_rotate::Rotatable for PhosphorIcon {
    fn with_rotation(self, radians: Radians) -> Self {
        self.rotation(radians)
    }
}

impl<'a, Message, Theme, R> From<PhosphorIcon> for Element<'a, Message, Theme, R>
where
    Message: 'a,
    Theme: 'a,
    R: SvgRenderer + 'a,
{
    fn from(icon: PhosphorIcon) -> Self {
        icon.boxed()
    }
}

pub fn phosphor_icon(svg_content: &'static str) -> PhosphorIcon {
    PhosphorIcon::new(svg_content)
}
