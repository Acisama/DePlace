//! A wrapper widget that pans its content back and forth horizontally,
//! instead of letting it overflow, whenever it doesn't fit the width it's
//! given.
use std::cell::RefCell;

use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, Widget as _, window};

use crate::common::DePlaceWidget;
use crate::components::animation_clock::elapsed_seconds;

/// How long content pauses at each end of the pan before reversing.
const PAUSE_SECONDS: f32 = 1.0;

pub struct Pan<Message, Content: DePlaceWidget<Message>> {
    content: Content,
    width: Length,
    height: Length,
    speed: f32,
    // The content laid out at its full natural width - this is what's
    // actually drawn/updated/hit-tested from. Kept apart from
    // `tree.children[0]` (the tree the outer widget-tree machinery persists
    // and reuses across frames, e.g. as a list row's cached tree): giving
    // *that* tree's child an oversized width corrupts its text rendering
    // from then on, even once later calls give it a normal width again.
    // `self` (Pan) gets rebuilt fresh on every `view()` call anyway, so
    // rebuilding this fresh in every `layout` call has no such problem.
    wide: RefCell<Tree>,
    _marker: std::marker::PhantomData<Message>,
}

impl<Message, Content: DePlaceWidget<Message>> Pan<Message, Content> {
    pub fn new(content: Content) -> Self {
        Self {
            content,
            width: Length::Shrink,
            height: Length::Shrink,
            speed: 40.0,
            wide: RefCell::new(Tree::empty()),
            _marker: std::marker::PhantomData,
        }
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    /// Pixels per second the content pans at, once it overflows its bounds.
    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }
}

/// Wraps `content` so that, whenever it doesn't fit the width it's given, it
/// pans back and forth horizontally instead of overflowing.
pub fn pan<Message, Content: DePlaceWidget<Message>>(content: Content) -> Pan<Message, Content> {
    Pan::new(content)
}

/// How far the content should currently be shifted left, in `[0, overflow]`:
/// pauses at the left edge, pans to the right edge, pauses there, pans back.
///
/// Driven entirely by the shared [`elapsed_seconds`] clock rather than any
/// state of our own, so the widget stays stateless.
fn shift(overflow: f32, speed: f32) -> f32 {
    if overflow <= 0.0 || speed <= 0.0 {
        return 0.0;
    }

    let travel = overflow / speed;
    let cycle = 2.0 * PAUSE_SECONDS + 2.0 * travel;
    let t = elapsed_seconds() % cycle;

    if t < PAUSE_SECONDS {
        0.0
    } else if t < PAUSE_SECONDS + travel {
        (t - PAUSE_SECONDS) * speed
    } else if t < 2.0 * PAUSE_SECONDS + travel {
        overflow
    } else {
        overflow - (t - 2.0 * PAUSE_SECONDS - travel) * speed
    }
}

impl<Message, Content: DePlaceWidget<Message>> Meta for Pan<Message, Content> {}

impl<Message, Content: DePlaceWidget<Message>> Widget<Message, Theme, Renderer>
    for Pan<Message, Content>
{
    fn tag(&self) -> tree::Tag {
        self.content.tag()
    }

    fn state(&self) -> tree::State {
        self.content.state()
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let limits = limits.width(self.width).height(self.height);

        // Lay the content out at its full natural width into `self.wide`,
        // never into `tree.children[0]` - see the comment on `wide` above.
        // Only the width axis is unbounded here; height keeps every flag
        // (`min`, `compression`, `infinite`) exactly as the bounded pass
        // below gets it, so `wide` and `tree.children[0]` always agree on
        // height. Diverging on any of them bit us before: forcing
        // `infinite.height = false` turned an unbounded scrollable's
        // meaningless `max.height` hint (sometimes literally `0.0`) into a
        // hard cap that floored every row's measured height to zero;
        // forcing `compression.height = false` let a `Fill`-height child
        // actually expand to fill height here while the bounded pass (used
        // for the drawn/clipped bounds) kept it compressed to its
        // intrinsic size, via `resolve()`'s `Length::Fill` branch only
        // firing `if !compression`.
        let unbounded = layout::Limits::with_flags(
            Size::new(0.0, limits.min.height),
            limits.max,
            Size::new(false, limits.compression.height),
            Size::new(true, limits.infinite.height),
        );
        let mut wide = Tree::new(&self.content);
        self.content.diff(&mut wide);
        self.content.layout(&mut wide, renderer, &unbounded);
        *self.wide.get_mut() = wide;

        // `tree.children[0]` only has to be sized correctly so `tree.size`
        // below comes out right - it's never drawn from, so an ordinary
        // bounded layout is fine (and, per the comment above, necessary).
        let child = &mut tree.children[0];
        self.content.layout(child, renderer, &limits);

        tree.size = limits.resolve(self.width, self.height, child.size);
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let content_layout = Layout::new(self.wide.get_mut().size).move_to(layout.position());

        self.content.operate(
            self.wide.get_mut(),
            content_layout,
            viewport,
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let content_layout = Layout::new(self.wide.get_mut().size).move_to(bounds.position());
        let overflow = (content_layout.size().width - bounds.width).max(0.0);

        if overflow > 0.0 && matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            // Keep the animation alive: schedule the next frame ourselves,
            // rather than depending on something else in the tree already
            // redrawing continuously.
            shell.request_redraw();
        }

        let translation = Vector::new(shift(overflow, self.speed), 0.0);

        let cursor = match cursor.position_over(bounds) {
            Some(position) => mouse::Cursor::Available(position + translation),
            None => cursor.obstruct() + translation,
        };

        self.content.update(
            self.wide.get_mut(),
            event,
            content_layout,
            cursor,
            renderer,
            shell,
            &(*viewport + translation),
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        let wide = self.wide.borrow();
        let content_layout = Layout::new(wide.size).move_to(bounds.position());
        let overflow = (content_layout.size().width - bounds.width).max(0.0);
        let translation = Vector::new(shift(overflow, self.speed), 0.0);

        let cursor = match cursor.position_over(bounds) {
            Some(position) => mouse::Cursor::Available(position + translation),
            None => cursor.obstruct() + translation,
        };

        self.content.mouse_interaction(
            &wide,
            content_layout,
            cursor,
            &(*viewport + translation),
            renderer,
        )
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clipped_viewport) = bounds.intersection(viewport) else {
            return;
        };

        let wide = self.wide.borrow();
        let content_layout = Layout::new(wide.size).move_to(bounds.position());
        let overflow = (content_layout.size().width - bounds.width).max(0.0);
        let translation = Vector::new(shift(overflow, self.speed), 0.0);

        let cursor = match cursor.position_over(bounds) {
            Some(position) => mouse::Cursor::Available(position + translation),
            None => cursor.obstruct() + translation,
        };

        renderer.with_translation(
            (-translation).hint(renderer.hint_factor().unwrap_or(1.0)),
            |renderer| {
                self.content.draw(
                    &wide,
                    renderer,
                    theme,
                    style,
                    content_layout,
                    cursor,
                    &(clipped_viewport + translation),
                );
            },
        );
    }

    fn overlay<'b>(
        &'b mut self,
        _tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        let bounds = layout.bounds();
        let content_layout = Layout::new(self.wide.get_mut().size).move_to(bounds.position());
        let overflow = (content_layout.size().width - bounds.width).max(0.0);
        let my_translation = Vector::new(shift(overflow, self.speed), 0.0);
        let viewport = viewport.intersection(&bounds).unwrap_or(*viewport);

        self.content.overlay(
            self.wide.get_mut(),
            content_layout,
            renderer,
            &(viewport + my_translation),
            translation - my_translation,
            window,
        )
    }
}

impl<'a, Message, Content> From<Pan<Message, Content>>
    for Element<'a, Message, iced::Theme, iced::Renderer>
where
    Message: 'a,
    Content: DePlaceWidget<Message> + 'a,
{
    fn from(widget: Pan<Message, Content>) -> Self {
        widget.boxed()
    }
}
