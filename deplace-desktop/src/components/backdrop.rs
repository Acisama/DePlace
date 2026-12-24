use iced::{
    Event, Length, Rectangle, Renderer, Size, Theme, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, tree},
    },
};

use crate::common::DePlaceWidget;

/// Wraps `content` and emits `on_press` on a left click that `content`
/// itself doesn't claim.
///
/// `iced`'s own `mouse_area` only calls `shell.capture_event()` for the
/// specific handlers it has wired up, and never for `CursorMoved` or button
/// releases. A modal built on bare `mouse_area` therefore still lets the app
/// behind it scroll, right/middle click and hover-highlight while it is open.
/// This wrapper takes every mouse event over its bounds after `content` has
/// had first refusal, so a modal blocks what is below it.
pub struct Backdrop<Message, Content: DePlaceWidget<Message>> {
    content: Content,
    on_press: Message,
    popup: bool,
}

pub fn backdrop<Message: Clone, Content: DePlaceWidget<Message>>(
    content: Content,
    on_press: Message,
) -> Backdrop<Message, Content> {
    Backdrop {
        content,
        on_press,
        popup: false,
    }
}

/// Same, but only the left click that lands on `content` belongs to it, every
/// other click closes it and still reaches the layer below.
///
/// A context menu needs this, otherwise it blocks what is below it and no
/// second menu could be opened while it is shown.
pub fn popup_backdrop<Message: Clone, Content: DePlaceWidget<Message>>(
    content: Content,
    on_press: Message,
) -> Backdrop<Message, Content> {
    Backdrop {
        content,
        on_press,
        popup: true,
    }
}

impl<Message, Content: DePlaceWidget<Message>> iced::advanced::widget::Meta
    for Backdrop<Message, Content>
{
}

impl<Message: Clone, Content: DePlaceWidget<Message>> Widget<Message, Theme, Renderer>
    for Backdrop<Message, Content>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::stateless()
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.layout(&mut tree.children[0], renderer, limits);

        tree.size = tree.children[0].size;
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
        self.content.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );

        if shell.is_event_captured() || !cursor.is_over(layout.bounds()) {
            return;
        }

        match event {
            // A click outside closes a popup, a click on it belongs to it.
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                shell.publish(self.on_press.clone());
                shell.capture_event();
            }
            Event::Mouse(_) if !self.popup => shell.capture_event(),
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .operate(&mut tree.children[0], layout, viewport, renderer, operation);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        // A popup must not claim the cursor either, otherwise the layer below
        // stops tracking it and a right click over the popup would do nothing.
        if self.popup {
            return mouse::Interaction::None;
        }

        let content_interaction =
            self.content
                .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer);

        // `Stack` only "levitates" the cursor away from layers underneath
        // (so they stop showing hover state) once a layer above reports a
        // non-`None` interaction for the cursor's position. Reporting
        // `Idle` instead of passing through `content`'s `None` here makes
        // sure the whole backdrop - not just whatever interactive widgets
        // `content` itself has - claims the cursor.
        if content_interaction == mouse::Interaction::None && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            content_interaction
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
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}
