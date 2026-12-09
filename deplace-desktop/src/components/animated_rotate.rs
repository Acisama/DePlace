use std::f32::consts::FRAC_PI_2;
use std::time::{Duration, Instant};

use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{
    Element, Event, Length, Padding, Radians, Rectangle, Renderer, Size, Vector, Widget as _,
    window,
};

use crate::common::DePlaceWidget;
use crate::helpers::{default_animation_scale, scaled_duration, smoothstep};

const DURATION: Duration = Duration::from_millis(100);

const TARGET_ROTATION: f32 = FRAC_PI_2;

pub trait Rotatable: Sized {
    fn with_rotation(self, radians: Radians) -> Self;
}

/// Wraps `content`, hover-rotating it on its own -- no configuration, no
/// per-frame input from the caller. Eases a quarter turn in while hovered
/// and back out once the cursor leaves, exactly like `IcedPolyIcon`.
pub struct AnimatedRotate<Message, Content>
where
    Content: DePlaceWidget<Message> + Rotatable + Clone,
{
    content: Content,
    width: Length,
    height: Length,
    animation_scale: f32,
    _message: std::marker::PhantomData<Message>,
}

impl<Message, Content> AnimatedRotate<Message, Content>
where
    Content: DePlaceWidget<Message> + Rotatable + Clone,
{
    pub fn new(content: Content) -> Self {
        Self {
            content,
            width: Length::Fit,
            height: Length::Fit,
            animation_scale: default_animation_scale(),
            _message: std::marker::PhantomData,
        }
    }

    /// Multiplier for the rotation's duration, `0.0` disables the animation
    /// entirely. Defaults to `Structure::animation_scale`.
    pub fn animation_scale(mut self, scale: f32) -> Self {
        self.animation_scale = scale;
        self
    }

    fn effective_duration(&self) -> Option<Duration> {
        scaled_duration(DURATION, self.animation_scale)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct State {
    hovered: bool,
    hover_changed: Option<Instant>,
}

impl State {
    /// `0.0` at rest, `1.0` fully hovered, smoothstep-eased in between --
    /// mirrors `IcedPolyIcon`'s `p` exactly.
    /// `duration` is `None` while animations are disabled, which always
    /// yields the end state.
    fn progress(&self, duration: Option<Duration>) -> f32 {
        let t = match (self.hover_changed, duration) {
            (Some(at), Some(duration)) => {
                (at.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 1.0,
        };
        let t = smoothstep(t);

        if self.hovered { t } else { 1.0 - t }
    }
}

impl<Message, Content> Meta for AnimatedRotate<Message, Content> where
    Content: DePlaceWidget<Message> + Rotatable + Clone
{
}

impl<Message, Content> Widget<Message, iced::Theme, Renderer> for AnimatedRotate<Message, Content>
where
    Content: DePlaceWidget<Message> + Rotatable + Clone,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));

        let size = self.content.size();
        self.width = self.width.stack(size.width);
        self.height = self.height.stack(size.height);
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        layout::padded(
            tree,
            limits,
            self.width,
            self.height,
            Padding::ZERO,
            |tree, limits| {
                self.content.layout(tree, renderer, limits);

                tree.size
            },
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
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            let Some((layout, tree)) = layout.iter_mut(&mut tree.children).next() else {
                return;
            };

            self.content
                .operate(tree, layout, viewport, renderer, operation);
        });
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
        let Some((content_layout, content_tree)) = layout.iter_mut(&mut tree.children).next()
        else {
            return;
        };

        self.content.update(
            content_tree,
            event,
            content_layout,
            cursor,
            renderer,
            shell,
            viewport,
        );

        if shell.is_event_captured() {
            return;
        }

        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<State>();
        let duration = self.effective_duration();

        if let Event::Mouse(mouse::Event::CursorMoved { .. }) = event {
            let hovered = cursor.is_over(bounds);
            if hovered != state.hovered {
                state.hovered = hovered;
                state.hover_changed = duration.map(|_| Instant::now());
                shell.request_redraw();
            }
        }

        if let Event::Window(window::Event::RedrawRequested(_)) = event
            && let Some(duration) = duration
            && state
                .hover_changed
                .is_some_and(|at| at.elapsed() < duration)
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let angle = Radians(state.progress(self.effective_duration()) * TARGET_ROTATION);
        let rotated = self.content.clone().with_rotation(angle);

        let Some((content_layout, content_tree)) = layout.iter(&tree.children).next() else {
            return;
        };

        rotated.draw(
            content_tree,
            renderer,
            theme,
            style,
            content_layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let Some((content_layout, content_tree)) = layout.iter(&tree.children).next() else {
            return mouse::Interaction::default();
        };

        self.content
            .mouse_interaction(content_tree, content_layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, iced::Theme, Renderer>> {
        let Some((layout, tree)) = layout.iter_mut(&mut tree.children).next() else {
            return vec![];
        };

        self.content
            .overlay(tree, layout, renderer, viewport, translation, window)
    }
}

impl<'a, Message, Content> From<AnimatedRotate<Message, Content>> for Element<'a, Message>
where
    Message: 'a,
    Content: DePlaceWidget<Message> + Rotatable + Clone + 'a,
{
    fn from(rotate: AnimatedRotate<Message, Content>) -> Self {
        rotate.boxed()
    }
}

pub fn animated_rotate<Message, Content>(content: Content) -> AnimatedRotate<Message, Content>
where
    Content: DePlaceWidget<Message> + Rotatable + Clone,
{
    AnimatedRotate::new(content)
}
