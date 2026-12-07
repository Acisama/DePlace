use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::colors::DePlaceColor;

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct Colors {
    pub red: DePlaceColor,
    pub green: DePlaceColor,
    pub yellow: DePlaceColor,
    pub success: DePlaceColor,
    pub warning: DePlaceColor,
    pub error: DePlaceColor,
    pub idle: DePlaceColor,
    pub online: DePlaceColor,
    pub offline: DePlaceColor,
    pub busy: DePlaceColor,
    pub muted: DePlaceColor,
    pub unknown: DePlaceColor,
    pub pins: DePlaceColor,
    pub compression: DePlaceColor,
    pub purple: DePlaceColor,
}

impl Colors {
    fn new(
        red: DePlaceColor,
        green: DePlaceColor,
        yellow: DePlaceColor,
        muted: DePlaceColor,
        unknown: DePlaceColor,
        purple: DePlaceColor,
    ) -> Self {
        Self {
            red,
            green,
            yellow,
            success: green,
            warning: yellow,
            error: red,
            idle: yellow,
            online: green,
            offline: muted,
            busy: red,
            muted,
            unknown,
            pins: yellow,
            compression: purple,
            purple,
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct Text {
    pub muted: DePlaceColor,
    pub dim: DePlaceColor,
    pub normal: DePlaceColor,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct InputTheme {
    pub background: DePlaceColor,
    pub focus_background: DePlaceColor,
    pub focused_border: DePlaceColor,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub struct Theme {
    pub accent: DePlaceColor,
    pub blur: f32,
    pub text: Text,
    pub border: DePlaceColor,
    pub background: DePlaceColor,
    pub backdrop: DePlaceColor,
    pub solid_hover_bg: DePlaceColor,
    pub solid_bg: DePlaceColor,

    pub input: InputTheme,
    pub colors: Colors,
}

impl Default for Theme {
    fn default() -> Self {
        let accent = DePlaceColor::from_hsla(0.53 * 360.0, 0.52, 0.52, 1.0);

        let muted_color = DePlaceColor::from_hsla(0.66 * 360.0, 0.15, 0.3, 1.0);

        let red = DePlaceColor::from_hsla(0.9462 * 360.0, 0.5569, 0.6725, 1.0);
        let green = DePlaceColor::from_hsla(0.3682 * 360.0, 0.5446, 0.6039, 1.0);
        let yellow = DePlaceColor::from_hsla(0.155 * 360.0, 0.786, 0.743, 1.0);

        let solid_bg = DePlaceColor::from_hsla(0.6667 * 360.0, 0.5000, 0.0314, 1.0);
        let solid_hover_bg = DePlaceColor::from_hsla(0.6667 * 360.0, 0.2105, 0.1490, 1.0);

        Self {
            blur: 50.0,
            solid_bg,
            solid_hover_bg,
            border: DePlaceColor::from_hsla(0.0, 0.0, 0.2, 1.0),
            background: DePlaceColor::from_hsla(0.6667 * 360.0, 0.5000, 0.0214, 0.5),
            backdrop: DePlaceColor::from_rgba(0.0, 0.0, 0.0, 0.6),
            text: Text {
                muted: muted_color,
                dim: DePlaceColor::from_hsla(0.66 * 360.0, 0.15, 0.4, 1.0),
                normal: DePlaceColor::from_hsla(0.66 * 360.0, 0.15, 0.7, 1.0),
            },
            input: InputTheme {
                background: DePlaceColor::from_hsla(0.0, 0.0, 0.0, 0.2),
                focus_background: DePlaceColor::from_hsla(0.0, 0.0, 0.0, 0.4),
                focused_border: accent.darken(0.4),
            },
            colors: Colors::new(
                red,
                green,
                yellow,
                muted_color,
                DePlaceColor::from_hsla(0.0, 1.0, 0.7, 1.0),
                DePlaceColor::from_hsla(0.7490, 0.4332, 0.6333, 1.0),
            ),
            accent,
        }
    }
}

impl Theme {
    /// Returns the theme if the file exists, otherwise inserts the default theme and returns None
    pub fn check_file(file_path: PathBuf) -> Option<Self> {
        if cfg!(debug_assertions) {
            return None;
        }

        if !file_path.exists() {
            let default = Self::default();

            match toml_edit::ser::to_string(&default) {
                Ok(content) => {
                    if let Err(e) = std::fs::write(&file_path, content) {
                        tracing::error!("Failed to write default structure: {}", e);
                    }
                }
                Err(e) => tracing::error!("Failed to serialize default structure: {}", e),
            };

            None
        } else {
            let content = match std::fs::read_to_string(&file_path) {
                Ok(s) => s,
                Err(e) => {
                    tracing::error!("Failed to read structure: {}", e);
                    return None;
                }
            };
            match toml_edit::de::from_str(&content) {
                Ok(structure) => Some(structure),
                Err(e) => {
                    tracing::error!("Failed to deserialize structure: {}", e);
                    None
                }
            }
        }
    }

    pub fn color_bg_blended(&self, color: DePlaceColor) -> DePlaceColor {
        self.solid_bg.blend(color, 0.1)
    }

    pub fn color_bg_half_blended(&self, color: DePlaceColor) -> DePlaceColor {
        self.solid_bg.blend(color, 0.5)
    }

    pub fn error_blended(&self) -> DePlaceColor {
        self.color_bg_blended(self.colors.error)
    }

    pub fn error_half_blended(&self) -> DePlaceColor {
        self.color_bg_half_blended(self.colors.error)
    }

    pub fn warning_blended(&self) -> DePlaceColor {
        self.color_bg_blended(self.colors.warning)
    }

    pub fn accent_blended(&self) -> DePlaceColor {
        self.color_bg_blended(self.accent)
    }

    pub fn pins_blended(&self) -> DePlaceColor {
        self.color_bg_blended(self.colors.pins)
    }

    pub fn success_blended(&self) -> DePlaceColor {
        self.solid_bg.blend(self.colors.success, 0.15)
    }
}
