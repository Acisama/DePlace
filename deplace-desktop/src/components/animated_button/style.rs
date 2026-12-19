use deplace_core::{colors::DePlaceColor, structure::Structure, theme::Theme};
use iced::{Background, Border, Color, border};

use crate::components::HoveredProperty;

#[derive(Debug, Clone, Copy, Default)]
pub struct ButtonStyle {
    pub background: HoveredProperty<Option<Background>>,
    pub text_color: HoveredProperty<Color>,
    pub border: HoveredProperty<Border>,
}

impl ButtonStyle {
    pub fn resolve(&self, hovered: bool) -> iced::widget::button::Style {
        iced::widget::button::Style {
            background: self.background.get(hovered),
            text_color: self.text_color.get(hovered),
            border: self.border.get(hovered),
            shadow: iced::Shadow::default(),
            snap: iced::advanced::renderer::CRISP,
        }
    }

    pub fn from_color(
        color: DePlaceColor,
        radius: f32,
        theme: Theme,
        structure: Structure,
    ) -> Self {
        ButtonStyle {
            background: HoveredProperty::new(
                Some(theme.color_bg_blended(color).into()),
                Some(color.into()),
            ),
            text_color: HoveredProperty::new(color, theme.solid_bg),
            border: HoveredProperty::both(
                border::width(structure.border_thickness)
                    .rounded(radius)
                    .color(color),
            ),
        }
    }

    pub fn normal_background(self, bg: Option<impl Into<Background>>) -> Self {
        Self {
            background: self.background.normal(bg.map(|b| b.into())),
            ..self
        }
    }

    pub fn with_normal_background(self, bg: impl Into<Background>) -> Self {
        Self {
            background: self.background.normal(Some(bg.into())),
            ..self
        }
    }

    pub fn hovered_background(self, bg: Option<impl Into<Background>>) -> Self {
        Self {
            background: self.background.hovered(bg.map(|b| b.into())),
            ..self
        }
    }

    pub fn both_backgrounds(self, bg: Option<impl Into<Background>>) -> Self {
        Self {
            background: HoveredProperty::both(bg.map(|b| b.into())),
            ..self
        }
    }

    pub fn with_hovered_background(self, bg: impl Into<Background>) -> Self {
        Self {
            background: self.background.hovered(Some(bg.into())),
            ..self
        }
    }

    pub fn backgrounds(
        self,
        normal: Option<impl Into<Background>>,
        hovered: Option<impl Into<Background>>,
    ) -> Self {
        Self {
            background: HoveredProperty::new(normal.map(|b| b.into()), hovered.map(|b| b.into())),
            ..self
        }
    }

    pub fn normal_text_color(self, color: impl Into<Color>) -> Self {
        Self {
            text_color: self.text_color.normal(color.into()),
            ..self
        }
    }

    pub fn hovered_text_color(self, color: impl Into<Color>) -> Self {
        Self {
            text_color: self.text_color.hovered(color.into()),
            ..self
        }
    }

    pub fn standard_text_color(self, theme: Theme) -> Self {
        Self {
            text_color: HoveredProperty::new(theme.text.dim, theme.text.normal),
            ..self
        }
    }

    pub fn text_colors(self, normal: impl Into<Color>, hovered: impl Into<Color>) -> Self {
        Self {
            text_color: HoveredProperty::new(normal.into(), hovered.into()),
            ..self
        }
    }

    pub fn both_text_colors(self, both: impl Into<Color>) -> Self {
        Self {
            text_color: HoveredProperty::both(both.into()),
            ..self
        }
    }

    pub fn normal_border(self, border: Border) -> Self {
        Self {
            border: self.border.normal(border),
            ..self
        }
    }

    pub fn hovered_border(self, border: Border) -> Self {
        Self {
            border: self.border.hovered(border),
            ..self
        }
    }

    pub fn both_borders(self, border: Border) -> Self {
        Self {
            border: HoveredProperty::both(border),
            ..self
        }
    }

    pub fn normal_border_on_hover(
        self,
        normal: Border,
        on_hover: impl FnOnce(Border) -> Border,
    ) -> Self {
        Self {
            border: HoveredProperty::normal_with_on_hover(normal, on_hover),
            ..self
        }
    }
}
