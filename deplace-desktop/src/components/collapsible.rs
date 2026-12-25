use std::time::{Duration, Instant};

use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, Widget as _, window};

use crate::common::DePlaceWidget;
use crate::helpers::{default_animation_scale, lerp_size, scaled_duration, smoothstep};

/// Which dimension(s) [`Collapsible`] eases towards nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
    Both,
}

/// Wraps `content` so that it eases between fully shown and fully hidden as
/// `active` flips.
///
/// The *layout* size always stays at `content`'s full, uncollapsed size,
/// only the drawn portion shrinks towards its center down to nothing. For
/// a version that physically slides the content towards an edge instead
/// of shrinking it in place, see [`slide`](super::slide).
///
/// While easing shut, the last `content` seen while open keeps being shown
/// instead of whatever is passed in for this (now inactive) frame. Callers
/// commonly swap in empty/placeholder content the moment `active` goes
/// `false` (e.g. a typing indicator once nobody is typing); without this,
/// the box would be left animating closed around blank content instead of
/// the content it was actually showing, which flickers.
pub struct Collapsible<Message, Content: DePlaceWidget<Message>> {
    content: Option<Content>,
    active: bool,
    axis: Axis,
    duration: Duration,
    animation_scale: f32,
    size_hint: Size<Length>,
    _marker: std::marker::PhantomData<Message>,
}

pub fn collapsible<Message, Content: DePlaceWidget<Message>>(
    content: Content,
    active: bool,
) -> Collapsible<Message, Content> {
    Collapsible {
        size_hint: content.size(),
        content: Some(content),
        active,
        axis: Axis::Both,
        duration: Duration::from_millis(150),
        animation_scale: default_animation_scale(),
        _marker: std::marker::PhantomData,
    }
}

impl<Message, Content: DePlaceWidget<Message>> Collapsible<Message, Content> {
    /// Which dimension(s) to ease towards nothing. Defaults to [`Axis::Both`].
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    /// How long the grow/shrink transition takes.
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
}

struct State<Content> {
    // Whether we've ever laid out - the first frame snaps to `active`
    // instead of animating in from zero.
    initialized: bool,
    // The `active` value the current/last transition headed towards.
    active: bool,
    // Current eased progress: `0.0` fully collapsed, `1.0` full size.
    progress: f32,
    // The progress we're easing away from, and when that leg started.
    transition: Option<(f32, Instant)>,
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
            frozen: None,
        }
    }
}

/// The portion of `bounds` currently shown, centered within it and shrunk
/// towards nothing (along `axis`) as `progress` drops to `0.0`.
fn visible_bounds(bounds: Rectangle, progress: f32, axis: Axis) -> Rectangle {
    let full = Size::new(bounds.width, bounds.height);
    let collapsed = match axis {
        Axis::Horizontal => Size::new(0.0, full.height),
        Axis::Vertical => Size::new(full.width, 0.0),
        Axis::Both => Size::ZERO,
    };

    let size = lerp_size(collapsed, full, progress);

    Rectangle {
        x: bounds.x + (bounds.width - size.width) / 2.0,
        y: bounds.y + (bounds.height - size.height) / 2.0,
        width: size.width,
        height: size.height,
    }
}

impl<Message, Content: DePlaceWidget<Message>> Meta for Collapsible<Message, Content> {}

impl<Message, Content> Widget<Message, Theme, Renderer> for Collapsible<Message, Content>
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

        tracing::info!(
            self_active = self.active,
            state_active = state.active,
            state_initialized = state.initialized,
            state_progress = state.progress,
            effective_duration = ?self.effective_duration(),
            "collapsible diff"
        );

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
        self.size_hint
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let Some(content) = tree.state.downcast_mut::<State<Content>>().frozen.as_mut() else {
            return;
        };

        let child = &mut tree.children[0];
        content.layout(child, renderer, limits);
        tree.size = child.size;
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let Some(content) = tree.state.downcast_mut::<State<Content>>().frozen.as_mut() else {
            return;
        };

        let Some((layout, child_tree)) = layout.iter_mut(&mut tree.children).next() else {
            return;
        };

        content.operate(child_tree, layout, viewport, renderer, operation);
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
        let bounds = layout.bounds();

        // Only the portion of the content currently revealed should react
        // to the cursor - a partially collapsed widget shouldn't respond to
        // clicks/hovers over its hidden part.
        let progress = tree.state.downcast_ref::<State<Content>>().progress;
        let visible = visible_bounds(bounds, progress, self.axis);

        let masked_cursor = match cursor.position_over(visible) {
            Some(position) => mouse::Cursor::Available(position),
            None => cursor.obstruct(),
        };

        let Some(content) = tree.state.downcast_mut::<State<Content>>().frozen.as_mut() else {
            return;
        };

        let Some((content_layout, content_tree)) = layout.iter_mut(&mut tree.children).next()
        else {
            return;
        };

        content.update(
            content_tree,
            event,
            content_layout,
            masked_cursor,
            renderer,
            shell,
            viewport,
        );

        if shell.is_event_captured() {
            return;
        }

        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };

        // With animations disabled `diff` already snapped to the end state.
        let Some(duration) = self.effective_duration() else {
            return;
        };

        let state = tree.state.downcast_mut::<State<Content>>();

        tracing::info!(
            self_active = self.active,
            state_active = state.active,
            state_progress = state.progress,
            "collapsible update redraw"
        );

        if self.active != state.active {
            state.transition = Some((state.progress, *now));
            state.active = self.active;
        }

        if let Some((from, start)) = state.transition {
            let t =
                (now.duration_since(start).as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
            let to = if state.active { 1.0 } else { 0.0 };
            state.progress = from + (to - from) * smoothstep(t);

            if t >= 1.0 {
                state.transition = None;
            } else {
                shell.request_redraw();
            }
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
        let state = tree.state.downcast_ref::<State<Content>>();
        let visible = visible_bounds(layout.bounds(), state.progress, self.axis);

        let Some(clip) = visible.intersection(viewport) else {
            return;
        };
        let Some(content) = state.frozen.as_ref() else {
            return;
        };
        let Some((content_layout, content_tree)) = layout.iter(&tree.children).next() else {
            return;
        };

        let masked_cursor = match cursor.position_over(visible) {
            Some(position) => mouse::Cursor::Available(position),
            None => cursor.obstruct(),
        };

        renderer.with_layer(clip, |renderer| {
            content.draw(
                content_tree,
                renderer,
                theme,
                style,
                content_layout,
                masked_cursor,
                &clip,
            );
        });
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State<Content>>();

        let Some(content) = state.frozen.as_ref() else {
            return mouse::Interaction::default();
        };
        let Some((content_layout, content_tree)) = layout.iter(&tree.children).next() else {
            return mouse::Interaction::default();
        };

        let visible = visible_bounds(layout.bounds(), state.progress, self.axis);

        let masked_cursor = match cursor.position_over(visible) {
            Some(position) => mouse::Cursor::Available(position),
            None => cursor.obstruct(),
        };

        content.mouse_interaction(
            content_tree,
            content_layout,
            masked_cursor,
            viewport,
            renderer,
        )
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
        let bounds = layout.bounds();

        let Some(content) = tree.state.downcast_mut::<State<Content>>().frozen.as_mut() else {
            return Vec::new();
        };

        let Some((layout, child_tree)) = layout.iter_mut(&mut tree.children).next() else {
            return Vec::new();
        };
        let viewport = viewport.intersection(&bounds).unwrap_or(*viewport);

        content.overlay(child_tree, layout, renderer, &viewport, translation, window)
    }
}

impl<'a, Message, Content> From<Collapsible<Message, Content>>
    for Element<'a, Message, iced::Theme, iced::Renderer>
where
    Message: 'a,
    Content: DePlaceWidget<Message> + 'static,
{
    fn from(widget: Collapsible<Message, Content>) -> Self {
        widget.boxed()
    }
}
