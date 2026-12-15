use deplace_core::structure::Structure;
use deplace_core::theme::Theme;
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Padding, Renderer, Size, Vector, Widget as _, widget as w};

use crate::common::DePlaceWidget;

use super::ColoredRounded;
use super::blur_background::{Blur, blur};

/// A card-like surface used throughout the app (chat, sidebars, settings, auth
/// screens), returned by [`floating_tile`].
///
/// The tile blurs whatever sits behind it and tints it with `theme.background`,
/// so a tile over a video picks that up instead of the animated background.
pub struct FloatingTile<'a, Message, Content: DePlaceWidget<Message>> {
    tile: Blur<Message, w::Container<'a, Content>>,
}

impl<'a, Message, Content: DePlaceWidget<Message>> FloatingTile<'a, Message, Content> {
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.tile = self.tile.map_content(|content| content.padding(padding));
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.tile = self.tile.map_content(|content| content.width(width));
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.tile = self.tile.map_content(|content| content.height(height));
        self
    }
}

impl<'a, Message, Content: DePlaceWidget<Message>> Meta for FloatingTile<'a, Message, Content> {}

impl<'a, Message, Content: DePlaceWidget<Message>> Widget<Message, iced::Theme, Renderer>
    for FloatingTile<'a, Message, Content>
{
    fn tag(&self) -> tree::Tag {
        self.tile.tag()
    }

    fn state(&self) -> tree::State {
        self.tile.state()
    }

    fn size(&self) -> Size<Length> {
        self.tile.size()
    }

    fn diff(&mut self, tree: &mut Tree) {
        self.tile.diff(tree);
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.tile.layout(tree, renderer, limits);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        self.tile
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &iced::Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.tile
            .operate(tree, layout, viewport, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &iced::Rectangle,
    ) {
        self.tile
            .update(tree, event, layout, cursor, renderer, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.tile
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &iced::Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, iced::Theme, Renderer>> {
        self.tile.overlay(
            tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

impl<'a, Message, Content: DePlaceWidget<Message>> From<FloatingTile<'a, Message, Content>>
    for Element<'a, Message>
where
    Message: 'a,
    Content: 'a + DePlaceWidget<Message>,
{
    fn from(tile: FloatingTile<'a, Message, Content>) -> Self {
        tile.boxed()
    }
}

/// Builds a tile around `content`. The tile blurs what is behind it, so it can
/// sit over anything without the app having to know what that is.
pub fn floating_tile<'a, Message, Content: DePlaceWidget<Message> + 'a>(
    theme: Theme,
    structure: Structure,
    content: Content,
) -> FloatingTile<'a, Message, Content> {
    let surface = w::container(content).colored_rounded_with_border(
        theme.background,
        structure.outer_border_radius,
        structure.border_thickness,
        theme.border,
    );

    FloatingTile {
        tile: blur(surface)
            .strength(theme.blur)
            .radius(structure.outer_border_radius),
    }
}
