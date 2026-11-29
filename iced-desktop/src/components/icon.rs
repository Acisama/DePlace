use iced::{
    Color, Element, Length, Size, Widget as _,
    advanced::{
        Widget, layout,
        svg::{self, Renderer as SvgRenderer},
        widget::Meta,
    },
};

pub struct PhosphorIcon {
    handle: svg::Handle,
    size: Length,
    color: Option<Color>, // explicit override; None = inherit
}

impl PhosphorIcon {
    pub fn new(svg_content: &'static str, size: impl Into<Length>) -> Self {
        Self {
            handle: svg::Handle::from_memory(svg_content.as_bytes()),
            size: size.into(),
            color: None,
        }
    }

    pub fn color(mut self, color: impl Into<Color>) -> Self {
        self.color = Some(color.into());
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
        tree.size = limits.resolve(self.size, self.size, Size::ZERO);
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
        renderer.draw_svg(
            iced::advanced::svg::Svg::new(self.handle.clone())
                .color(self.color.unwrap_or(style.text_color)),
            layout.bounds(),
            *viewport,
        );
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

pub fn phosphor_icon(svg_content: &'static str, size: impl Into<Length>) -> PhosphorIcon {
    PhosphorIcon::new(svg_content, size)
}
