use std::time::{Duration, Instant};

use iced::Length::Shrink;
use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{
    Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, Widget as _, window,
};

use crate::common::DePlaceWidget;
use crate::helpers::{default_animation_scale, scaled_duration, smoothstep};

/// Which edge [`Slide`] anchors `content` to, and which way it grows from
/// (and shrinks back through) that edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Anchored to its top edge, growing downward; off through the top
    /// edge when hidden.
    Top,
    /// Anchored to its bottom edge, growing upward; off through the
    /// bottom edge when hidden.
    Bottom,
    /// Anchored to its left edge, growing rightward; off through the
    /// left edge when hidden.
    Left,
    /// Anchored to its right edge, growing leftward; off through the
    /// right edge when hidden.
    Right,
}

/// Wraps `content` so that it reports zero size in normal layout and
/// instead renders as an overlay, flush against the point it would
/// otherwise have occupied - physically sliding into place from [`Side`]
/// as it goes from `None` to `Some`, and back out as it goes `Some` to
/// `None`.
///
/// Because it's an overlay, it paints on top of whatever else is on
/// screen (including unrelated sibling subtrees, like a message timeline
/// above an input bar) instead of pushing them around or being clipped to
/// its own parent's bounds - which is the whole point: a typing indicator
/// that pops up from under a message input needs to float over the
/// timeline, not reserve a reflowing gap next to it.
///
/// While easing shut, the last `content` seen while `Some` keeps being
/// shown instead of whatever is passed for this (now `None`) frame.
/// Callers commonly swap to `None` the moment there's nothing to show
/// (e.g. a typing indicator once nobody is typing); without this, the box
/// would be left sliding shut around nothing instead of the content it
/// was actually showing, which flickers. Once the close finishes easing,
/// that last content is dropped, ready for the next `Some`.
pub struct Slide<Message, Content: DePlaceWidget<Message>> {
    content: Option<Content>,
    // Mirrors `content.is_some()`, captured up front: `diff()` takes
    // `content` out of `self` before `update()` (on this same instance)
    // would otherwise need to know whether it was `Some`.
    active: bool,
    side: Side,
    duration: Duration,
    animation_scale: f32,
    width: Length,
    height: Length,
    _marker: std::marker::PhantomData<Message>,
}

pub fn slide<Message, Content: DePlaceWidget<Message>>(
    content: Option<Content>,
) -> Slide<Message, Content> {
    Slide {
        width: Shrink,
        height: Shrink,
        active: content.is_some(),
        content,
        side: Side::Bottom,
        duration: Duration::from_millis(150),
        animation_scale: default_animation_scale(),
        _marker: std::marker::PhantomData,
    }
}

impl<Message, Content: DePlaceWidget<Message>> Slide<Message, Content> {
    /// Which edge to anchor to and grow from/shrink through. Defaults to
    /// [`Side::Bottom`].
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    /// How long the slide-in/slide-out transition takes.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Multiplier for [`duration`](Self::duration), `0.0` disables the
    /// transition entirely. Defaults to `Structure::animation_scale`.
    pub fn animation_scale(mut self, scale: f32) -> Self {
        self.animation_scale = scale;
        self
    }

    fn effective_duration(&self) -> Option<Duration> {
        scaled_duration(self.duration, self.animation_scale)
    }

    /// Sets the width, overriding the one inherited from `content`.
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Sets the height, overriding the one inherited from `content`.
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }
}

struct State<Content> {
    // Whether we've ever laid out - the first frame snaps to `active`
    // instead of animating in from zero.
    initialized: bool,
    // The `active` value the current/last transition headed towards.
    active: bool,
    // Current eased progress: `0.0` fully hidden, `1.0` fully in place.
    progress: f32,
    // The progress we're easing away from, and when that leg started.
    transition: Option<(f32, Instant)>,
    // The last timestamp seen on a `RedrawRequested` event. Used as a
    // stand-in "now" so the active flip can be noticed (and a transition
    // started) on *any* event, not just a redraw - nothing else is
    // guaranteed to request one right after a view rebuild, and without
    // this the animation could never bootstrap itself.
    now: Option<Instant>,
    // The last content shown while open (or still easing shut), kept
    // mounted through a close transition so the caller is free to swap in
    // different (often empty) content the moment `active` goes `false`
    // without it flickering into view mid-animation.
    frozen: Option<Content>,
}

impl<Content> Default for State<Content> {
    fn default() -> Self {
        Self {
            initialized: false,
            active: false,
            progress: 0.0,
            transition: None,
            now: None,
            frozen: None,
        }
    }
}

/// How far `content` has slid out of `bounds` towards `side`, at `progress`.
fn offset(bounds: Rectangle, progress: f32, side: Side) -> Vector {
    let hidden = 1.0 - progress;

    match side {
        Side::Top => Vector::new(0.0, -bounds.height * hidden),
        Side::Bottom => Vector::new(0.0, bounds.height * hidden),
        Side::Left => Vector::new(-bounds.width * hidden, 0.0),
        Side::Right => Vector::new(bounds.width * hidden, 0.0),
    }
}

/// The portion of `bounds` where the slid content is still visible,
/// clipping away whatever has moved past `bounds`'s own edge.
fn visible_bounds(bounds: Rectangle, offset: Vector) -> Rectangle {
    let shifted = Rectangle {
        x: bounds.x + offset.x,
        y: bounds.y + offset.y,
        ..bounds
    };

    shifted
        .intersection(&bounds)
        .unwrap_or(Rectangle::new(bounds.position(), Size::ZERO))
}

/// The bounds `content` would have while fully in place (`progress == 1.0`),
/// anchored to `side` at `anchor` - e.g. for [`Side::Bottom`], `anchor` is
/// the bottom-left corner content eases up from and back down through.
fn full_bounds(anchor: Point, size: Size, side: Side) -> Rectangle {
    match side {
        Side::Top => Rectangle::new(anchor, size),
        Side::Bottom => Rectangle::new(Point::new(anchor.x, anchor.y - size.height), size),
        Side::Left => Rectangle::new(anchor, size),
        Side::Right => Rectangle::new(Point::new(anchor.x - size.width, anchor.y), size),
    }
}

impl<Message, Content: DePlaceWidget<Message>> Meta for Slide<Message, Content> {}

impl<Message, Content> Widget<Message, Theme, Renderer> for Slide<Message, Content>
where
    Content: DePlaceWidget<Message> + 'static,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Content>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Content>::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<State<Content>>();

        if !state.initialized || self.effective_duration().is_none() {
            // First frame (or animations disabled): snap straight to `active`.
            state.initialized = true;
            state.active = self.active;
            state.progress = if self.active { 1.0 } else { 0.0 };
            state.transition = None;
        }

        // While easing shut, keep the last open content mounted and ignore
        // whatever replacement this frame supplies, so it doesn't flicker
        // away before the close animation finishes.
        let closing = !self.active && state.progress > 0.0;

        if !closing || state.frozen.is_none() {
            state.frozen = self.content.take();
        }

        let Some(content) = state.frozen.as_mut() else {
            return;
        };

        tree::diff_children(&mut tree.children, std::slice::from_mut(content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Shrink, Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, _limits: &layout::Limits) {
        // Zero footprint in normal flow - `content` is measured and drawn
        // lazily in `overlay()` instead, positioned off of this point.
        tree.size = Size::ZERO;
    }

    fn operate(
        &mut self,
        _tree: &mut Tree,
        _layout: Layout,
        _viewport: &Rectangle,
        _renderer: &Renderer,
        _operation: &mut dyn Operation,
    ) {
        // The frozen content isn't part of the normal tree position
        // anymore - `overlay()`'s own `operate()` reaches it instead.
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _layout: Layout,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        // Interaction with the content itself happens through the
        // overlay's own `update()`; this only advances the animation.
        // With animations disabled `diff` already snapped to the end state.
        let Some(duration) = self.effective_duration() else {
            return;
        };

        let state = tree.state.downcast_mut::<State<Content>>();

        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            state.now = Some(*now);
        }

        // Notice the active flip on *any* event, not just a redraw -
        // nothing guarantees one is already in flight right after a view
        // rebuild, and waiting specifically for one can deadlock the
        // animation before it ever starts. Once at least one redraw has
        // happened (seeding `now`), any later event can kick the
        // transition off, using that last known timestamp as a stand-in
        // "now" until a fresh redraw arrives to actually advance it.
        //
        // Only mark it noticed once a transition is actually recorded -
        // if `now` isn't seeded yet, leave `state.active` stale so this
        // keeps retrying on every later event instead of silently giving
        // up its one chance and getting stuck.
        if self.active != state.active
            && let Some(now) = state.now
        {
            state.transition = Some((state.progress, now));
            state.active = self.active;
        }

        let Some((from, start)) = state.transition else {
            return;
        };
        let Some(now) = state.now else {
            return;
        };

        let t = (now.duration_since(start).as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
        let to = if state.active { 1.0 } else { 0.0 };
        state.progress = from + (to - from) * smoothstep(t);

        if t >= 1.0 {
            state.transition = None;

            // The close finished easing - drop the content it was
            // showing, now that nothing's left to reveal.
            if !state.active {
                state.frozen = None;
            }
        } else {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        _renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        // Nothing to draw in normal flow - see `overlay()`.
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        _layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        mouse::Interaction::None
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        _window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        let anchor = layout.position() + translation;

        let state = tree.state.downcast_mut::<State<Content>>();
        let Some(content) = state.frozen.as_mut() else {
            return Vec::new();
        };

        let child_tree = &mut tree.children[0];

        let limits = layout::Limits::new(Size::ZERO, Size::INFINITE)
            .width(self.width)
            .height(self.height);
        content.layout(child_tree, renderer, &limits);
        let content_size = child_tree.size;

        let bounds = full_bounds(anchor, content_size, self.side);
        let shift = offset(bounds, state.progress, self.side);
        let visible = visible_bounds(bounds, shift);

        let Some(clip) = visible.intersection(viewport) else {
            return Vec::new();
        };

        let content_layout =
            Layout::new(content_size).move_to(Point::new(bounds.x + shift.x, bounds.y + shift.y));

        vec![overlay::Element::new(Box::new(SlideOverlay {
            content,
            tree: child_tree,
            layout: content_layout,
            clip,
            viewport: *viewport,
            _marker: std::marker::PhantomData,
        }))]
    }
}

struct SlideOverlay<'b, Content, Message, Theme, Renderer> {
    content: &'b mut Content,
    tree: &'b mut Tree,
    layout: Layout,
    clip: Rectangle,
    viewport: Rectangle,
    _marker: std::marker::PhantomData<(Message, Theme, Renderer)>,
}

impl<Content, Message, Theme, Renderer> overlay::Overlay<Message, Theme, Renderer>
    for SlideOverlay<'_, Content, Message, Theme, Renderer>
where
    Content: Widget<Message, Theme, Renderer>,
    Renderer: iced::advanced::Renderer,
{
    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        let masked_cursor = match cursor.position_over(self.clip) {
            Some(position) => mouse::Cursor::Available(position),
            None => cursor.obstruct(),
        };

        renderer.with_layer(self.clip, |renderer| {
            self.content.draw(
                self.tree,
                renderer,
                theme,
                style,
                self.layout,
                masked_cursor,
                &self.clip,
            );
        });
    }

    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        let masked_cursor = match cursor.position_over(self.clip) {
            Some(position) => mouse::Cursor::Available(position),
            None => cursor.obstruct(),
        };

        self.content.update(
            self.tree,
            event,
            self.layout,
            masked_cursor,
            renderer,
            shell,
            &self.viewport,
        );
    }

    fn mouse_interaction(&self, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        let masked_cursor = match cursor.position_over(self.clip) {
            Some(position) => mouse::Cursor::Available(position),
            None => cursor.obstruct(),
        };

        self.content.mouse_interaction(
            self.tree,
            self.layout,
            masked_cursor,
            &self.viewport,
            renderer,
        )
    }

    fn operate(&mut self, renderer: &Renderer, operation: &mut dyn Operation) {
        self.content
            .operate(self.tree, self.layout, &self.viewport, renderer, operation);
    }
}

impl<'a, Message, Content> From<Slide<Message, Content>>
    for Element<'a, Message, iced::Theme, iced::Renderer>
where
    Message: 'a,
    Content: DePlaceWidget<Message> + 'static,
{
    fn from(widget: Slide<Message, Content>) -> Self {
        widget.boxed()
    }
}
