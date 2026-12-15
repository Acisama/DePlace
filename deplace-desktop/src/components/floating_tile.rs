use deplace_core::structure::Structure;
use deplace_core::theme::Theme;
use iced::{Length, Padding, widget as w};

use crate::common::DePlaceWidget;

use super::ColoredRounded;
use super::blur_background::{Blur, blur};

impl<'a, Message, Content: DePlaceWidget<Message>> Blur<Message, w::Container<'a, Content>> {
    pub fn padding(self, padding: impl Into<Padding>) -> Self {
        self.map_content(|content| content.padding(padding))
    }

    pub fn width(self, width: impl Into<Length>) -> Self {
        self.map_content(|content| content.width(width))
    }

    pub fn height(self, height: impl Into<Length>) -> Self {
        self.map_content(|content| content.height(height))
    }
}

pub fn floating_tile<'a, Message, Content: DePlaceWidget<Message> + 'a>(
    theme: Theme,
    structure: Structure,
    content: Content,
) -> Blur<Message, w::Container<'a, Content>> {
    floating_tile_with_radius(theme, structure, content, structure.outer_border_radius)
}

pub fn floating_tile_with_radius<'a, Message, Content: DePlaceWidget<Message> + 'a>(
    theme: Theme,
    structure: Structure,
    content: Content,
    radius: f32,
) -> Blur<Message, w::Container<'a, Content>> {
    let surface = w::container(content).colored_rounded_with_border(
        theme.background,
        radius,
        structure.border_thickness,
        theme.border,
    );

    blur(surface).strength(theme.blur).radius(radius)
}
