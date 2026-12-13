//! Shows the live picture of somebody's shared screen in a call.
//!
//! The call thread decodes the pictures and leaves the newest one in a
//! [`ScreenShareSlot`], so this widget only hands it to the renderer while it
//! draws. [`pipeline`] explains why every share holds a texture of its own.

mod pipeline;

use std::sync::Arc;

use deplace_core::screen_share::ScreenShareSlot;
use iced::border::Radius;
use iced::mouse;
use iced::widget::shader::{Action, Program, Shader};
use iced::{Element, Event, Length, Rectangle, Widget as _};

use pipeline::ScreenSharePrimitive;

/// The shared screen of one person, filling the space it is given. Stays
/// empty as long as nobody shares anything.
pub fn screen_share<'a, Message: 'a>(
    slot: Arc<ScreenShareSlot>,
    radius: Radius,
) -> Element<'a, Message> {
    Shader::new(Share {
        slot,
        radius,
        seen: std::sync::atomic::AtomicU64::new(0),
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .boxed()
}

struct Share {
    slot: Arc<ScreenShareSlot>,
    /// The rounding of the card the picture sits in
    radius: Radius,
    /// The picture the ui was last asked to draw, so another one costs only
    /// one redraw
    seen: std::sync::atomic::AtomicU64,
}

impl<Message> Program<Message> for Share {
    type State = ();
    type Primitive = ScreenSharePrimitive;

    fn update(
        &self,
        _state: &mut (),
        _event: &Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        use std::sync::atomic::Ordering;

        let generation = self.slot.generation();

        // Nothing else makes the ui draw a picture that just arrived
        if generation == self.seen.load(Ordering::Relaxed) {
            return None;
        }

        self.seen.store(generation, Ordering::Relaxed);

        Some(Action::request_redraw())
    }

    fn draw(
        &self,
        _state: &(),
        _cursor: mouse::Cursor,
        _bounds: Rectangle,
    ) -> ScreenSharePrimitive {
        ScreenSharePrimitive {
            slot: Arc::clone(&self.slot),
            radius: self.radius.top_left,
        }
    }
}
