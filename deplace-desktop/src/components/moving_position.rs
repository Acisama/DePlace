use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::Renderer as _;
use iced::{
    Event, Length, Rectangle, Renderer, Size, Theme, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Meta, Operation, Tree, tree},
    },
    window,
};

use crate::common::DePlaceWidget;
use crate::helpers::{default_animation_scale, scaled_duration, smoothstep};

const DEFAULT_DURATION: Duration = Duration::from_millis(220);

thread_local! {
    // Absolute (window-coordinate) bounds whichever instance last carried a
    // given `id` was drawn at. iced's own tree diffing has no continuity for
    // an id that jumps to a completely different spot in the tree (e.g. a
    // read receipt moving from one message's row to another's) -- it only
    // matches by tree position -- so a freshly mounted instance consults this
    // instead to find out where to animate in from.
    static LAST_SEEN: RefCell<HashMap<Arc<String>, Rectangle>> = RefCell::new(HashMap::new());
}

/// Wraps `content` under a stable `id`. Whenever a fresh instance of this
/// widget mounts somewhere new in the tree under an `id` that was last drawn
/// at a different position, it slides in from that old position instead of
/// popping into place -- meant for things like a read-receipt avatar that
/// moves between entirely different rows as what it represents changes.
pub struct MovingPosition<Message, Content: DePlaceWidget<Message>> {
    content: Content,
    id: Arc<String>,
    duration: Duration,
    animation_scale: f32,
    _marker: std::marker::PhantomData<Message>,
}

pub fn moving_position<Message, Content: DePlaceWidget<Message>>(
    content: Content,
    id: Arc<String>,
) -> MovingPosition<Message, Content> {
    MovingPosition {
        content,
        id,
        duration: DEFAULT_DURATION,
        animation_scale: default_animation_scale(),
        _marker: std::marker::PhantomData,
    }
}

impl<Message, Content: DePlaceWidget<Message>> MovingPosition<Message, Content> {
    /// How long the slide into place takes.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    /// Multiplier for [`duration`](Self::duration), `0.0` disables the
    /// animation entirely. Defaults to `Structure::animation_scale`.
    pub fn animation_scale(mut self, scale: f32) -> Self {
        self.animation_scale = scale;
        self
    }

    fn effective_duration(&self) -> Option<Duration> {
        scaled_duration(self.duration, self.animation_scale)
    }
}

#[derive(Default)]
struct State {
    // Whether the one-time check against `LAST_SEEN` (see `update`) has
    // already run for this instance -- it only makes sense once, right after
    // mounting, not on every tick: the tree position otherwise keeps the
    // same state across frames, so re-checking later would just be comparing
    // this instance's own last-written bounds against itself.
    checked: bool,
    // Offset (old position minus current) being animated away from, if any.
    from: Option<Vector>,
    started: Option<Instant>,
}

impl<Message, Content: DePlaceWidget<Message>> Meta for MovingPosition<Message, Content> {}

impl<Message, Content: DePlaceWidget<Message>> Widget<Message, Theme, Renderer>
    for MovingPosition<Message, Content>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State::default())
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

        let Event::Window(window::Event::RedrawRequested(now)) = event else {
            return;
        };

        // Position tracking only exists to animate from, nothing to do with
        // animations disabled.
        let Some(duration) = self.effective_duration() else {
            return;
        };

        let state: &mut State = tree.state.downcast_mut();
        let bounds = layout.bounds(); // absolute window coordinates, same as TrackBounds uses

        if !state.checked {
            state.checked = true;

            if let Some(previous) = LAST_SEEN.with(|m| m.borrow().get(&self.id).copied())
                && previous != bounds
            {
                state.from = Some(Vector::new(previous.x - bounds.x, previous.y - bounds.y));
                state.started = Some(*now);
            }
        }

        LAST_SEEN.with(|m| {
            m.borrow_mut().insert(self.id.clone(), bounds);
        });

        if state
            .started
            .is_some_and(|started| now.duration_since(started) < duration)
        {
            shell.request_redraw();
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
        let state: &State = tree.state.downcast_ref();

        let duration = self.effective_duration();
        let offset =
            state
                .started
                .zip(state.from)
                .zip(duration)
                .and_then(|((started, from), duration)| {
                    let t =
                        (started.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
                    (t < 1.0).then(|| from * (1.0 - smoothstep(t)))
                });

        let Some(offset) = offset else {
            self.content.draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
            return;
        };

        renderer.with_translation(offset, |renderer| {
            self.content.draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        });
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
        self.content
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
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

impl<'a, Message: 'a, Content> From<MovingPosition<Message, Content>> for iced::Element<'a, Message>
where
    Content: DePlaceWidget<Message> + 'a,
{
    fn from(value: MovingPosition<Message, Content>) -> Self {
        value._boxed()
    }
}
