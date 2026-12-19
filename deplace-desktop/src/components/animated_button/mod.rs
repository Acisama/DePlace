use std::time::{Duration, Instant};

use iced::advanced::widget::{Meta, Operation, Tree, tree};
use iced::advanced::{Layout, Renderer as _, Shell, Widget, layout, mouse, overlay, renderer};
use iced::alignment::{self, Alignment};
use iced::widget::button::{Catalog, Status, Style, StyleFn};
use iced::{
    Background, Color, Element, Event, Length, Padding, Rectangle, Renderer, Size, Vector,
    Widget as _, touch, window,
};
use style::ButtonStyle;

use crate::common::DePlaceWidget;
use crate::helpers::{
    blend_background, blend_border, blend_color, default_animation_scale, scaled_duration,
    smoothstep,
};

use super::StatusExt;

pub mod style;

/// A [`button`](iced::widget::button) that eases its background and text
/// color across [`Status`] changes instead of snapping to them.
///
/// Accepts the same `style` closures as a regular button (`Fn(&Theme,
/// Status) -> Style`); the widget just samples that function at both the
/// status it's transitioning *from* and the one it's transitioning *to* and
/// lerps between the two results every frame.
pub struct AnimatedButton<Message, Content>
where
    Content: DePlaceWidget<Message>,
{
    content: Content,
    on_press: Option<Message>,
    on_enter: Option<Message>,
    on_exit: Option<Message>,
    width: Length,
    height: Length,
    padding: Padding,
    horizontal_alignment: alignment::Horizontal,
    vertical_alignment: alignment::Vertical,
    duration: Duration,
    animation_scale: f32,
    class: StyleFn<'static, iced::Theme>,
    disabled_style: Option<ButtonStyle>,
    always_hoverable: bool,
}

impl<Message, Content> AnimatedButton<Message, Content>
where
    Content: DePlaceWidget<Message>,
{
    pub fn new(content: Content) -> Self {
        Self {
            content,
            on_press: None,
            on_enter: None,
            on_exit: None,
            width: Length::Fit,
            height: Length::Fit,
            padding: 0.0.into(),
            horizontal_alignment: alignment::Horizontal::Left,
            vertical_alignment: alignment::Vertical::Top,
            duration: Duration::from_millis(100),
            animation_scale: default_animation_scale(),
            class: Box::new(iced::widget::button::text),
            disabled_style: None,
            always_hoverable: false,
        }
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn always_hoverable(mut self, always_hoverable: bool) -> Self {
        self.always_hoverable = always_hoverable;
        self
    }

    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }

    pub fn on_enter(mut self, message: Message) -> Self {
        self.on_enter = Some(message);
        self
    }

    pub fn on_exit(mut self, message: Message) -> Self {
        self.on_exit = Some(message);
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    pub fn align_x(mut self, alignment: impl Into<alignment::Horizontal>) -> Self {
        self.horizontal_alignment = alignment.into();
        self
    }

    pub fn align_y(mut self, alignment: impl Into<alignment::Vertical>) -> Self {
        self.vertical_alignment = alignment.into();
        self
    }

    /// Sets the width of the [`AnimatedButton`] and centers its contents horizontally.
    pub fn center_x(self, width: impl Into<Length>) -> Self {
        self.width(width).align_x(alignment::Horizontal::Center)
    }

    /// Sets the height of the [`AnimatedButton`] and centers its contents vertically.
    pub fn center_y(self, height: impl Into<Length>) -> Self {
        self.height(height).align_y(alignment::Vertical::Center)
    }

    /// Sets the width and height of the [`AnimatedButton`] and centers its contents in
    /// both the horizontal and vertical axes.
    pub fn center(self, length: impl Into<Length>) -> Self {
        let length = length.into();
        self.center_x(length).center_y(length)
    }

    /// How long a transition between two [`Status`]es takes.
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration;
        self
    }

    pub fn animation_scale(mut self, scale: f32) -> Self {
        self.animation_scale = scale;
        self
    }

    fn effective_duration(&self) -> Option<Duration> {
        scaled_duration(self.duration, self.animation_scale)
    }

    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.class = Box::new(move |_: &iced::Theme, status: Status| style.resolve(status.active()))
            as StyleFn<'static, iced::Theme>;
        self
    }

    pub fn disabled_style(mut self, style: ButtonStyle) -> Self {
        self.disabled_style = Some(style);
        self
    }

    pub fn disabled_style_maybe(mut self, style: Option<ButtonStyle>) -> Self {
        self.disabled_style = style;
        self
    }

    fn resolve_style(&self, theme: &iced::Theme, status: Status) -> Style {
        match (status, &self.disabled_style) {
            (Status::Disabled, Some(disabled)) => disabled.resolve(false),
            _ => theme.style(&self.class, status),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct State {
    is_pressed: bool,
    // Raw cursor-over-bounds, independent of `status`: unlike `status`, this
    // isn't forced to `Disabled` when the button has no `on_press` and isn't
    // `always_hoverable`, so `on_enter`/`on_exit` still fire for a plain
    // hover target with no press behavior at all.
    is_hovered: bool,
    // The status we last committed to (and are drawing towards).
    status: Status,
    // The status we're easing away from, and when that transition started.
    transition: Option<(Status, Instant)>,
}

impl<Message, Content> Meta for AnimatedButton<Message, Content> where
    Content: DePlaceWidget<Message>
{
}

impl<Message, Content> Widget<Message, iced::Theme, Renderer> for AnimatedButton<Message, Content>
where
    Message: Clone,
    Content: DePlaceWidget<Message>,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            is_pressed: false,
            is_hovered: false,
            status: Status::Active,
            transition: None,
        })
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
        layout::positioned(
            tree,
            limits,
            self.width,
            self.height,
            self.padding,
            |tree, limits| {
                self.content.layout(tree, renderer, limits);

                tree.size
            },
            |content, container| {
                content.align(
                    container,
                    Alignment::from(self.horizontal_alignment),
                    Alignment::from(self.vertical_alignment),
                )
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

        let is_hovered = cursor.is_over(bounds);
        if is_hovered != state.is_hovered {
            state.is_hovered = is_hovered;

            if is_hovered {
                if let Some(message) = self.on_enter.clone() {
                    shell.publish(message);
                }
            } else if let Some(message) = self.on_exit.clone() {
                shell.publish(message);
            }
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if self.on_press.is_some() && cursor.is_over(bounds) =>
            {
                state.is_pressed = true;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                if state.is_pressed {
                    state.is_pressed = false;

                    if cursor.is_over(bounds)
                        && let Some(message) = self.on_press.clone()
                    {
                        shell.publish(message);
                    }

                    shell.capture_event();
                }
            }
            Event::Touch(touch::Event::FingerLost { .. }) => {
                state.is_pressed = false;
            }
            _ => {}
        }

        let target = if self.on_press.is_none() && !self.always_hoverable {
            Status::Disabled
        } else if cursor.is_over(bounds) {
            if state.is_pressed {
                Status::Pressed
            } else {
                Status::Hovered
            }
        } else {
            Status::Active
        };

        let Some(duration) = self.effective_duration() else {
            if target != state.status {
                state.status = target;
                state.transition = None;
                shell.request_redraw();
            }
            return;
        };

        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            if target != state.status {
                state.transition = Some((state.status, Instant::now()));
                state.status = target;
            }

            if state
                .transition
                .is_some_and(|(_, started)| started.elapsed() < duration)
            {
                shell.request_redraw();
            }
        } else if target != state.status {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let state = tree.state.downcast_ref::<State>();

        let target_style = self.resolve_style(theme, state.status);
        let style = match (state.transition, self.effective_duration()) {
            (Some((from_status, started)), Some(duration)) if started.elapsed() < duration => {
                let t = started.elapsed().as_secs_f32() / duration.as_secs_f32();
                let t = smoothstep(t.clamp(0.0, 1.0));
                let from_style = self.resolve_style(theme, from_status);

                Style {
                    background: blend_background(from_style.background, target_style.background, t),
                    text_color: blend_color(from_style.text_color, target_style.text_color, t),
                    border: blend_border(from_style.border, target_style.border, t),
                    ..target_style
                }
            }
            _ => target_style,
        };

        if style.background.is_some() || style.border.width > 0.0 || style.shadow.color.a > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: style.border,
                    shadow: style.shadow,
                    snap: style.snap,
                },
                style
                    .background
                    .unwrap_or(Background::Color(Color::TRANSPARENT)),
            );
        }

        let Some((content_layout, content_tree)) = layout.iter(&tree.children).next() else {
            return;
        };

        self.content.draw(
            content_tree,
            renderer,
            theme,
            &renderer::Style {
                text_color: style.text_color,
            },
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
        if self.on_press.is_some() && cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Pointer;
        }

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

impl<'a, Message, Content> From<AnimatedButton<Message, Content>> for Element<'a, Message>
where
    Message: Clone + 'a,
    Content: DePlaceWidget<Message> + 'a,
{
    fn from(button: AnimatedButton<Message, Content>) -> Self {
        button.boxed()
    }
}

pub fn animated_button<Message, Content>(content: Content) -> AnimatedButton<Message, Content>
where
    Content: DePlaceWidget<Message>,
{
    AnimatedButton::new(content)
}
