use std::hash::Hash;

use csscolorparser::Color as CssColor;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct DePlaceColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Hash for DePlaceColor {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.r.to_bits().hash(state);
        self.g.to_bits().hash(state);
        self.b.to_bits().hash(state);
        self.a.to_bits().hash(state);
    }
}

impl DePlaceColor {
    pub const TRANSPARENT: DePlaceColor = DePlaceColor {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    pub fn set_lightness(&self, lightness: f32) -> DePlaceColor {
        let [h, s, _, a] = self.to_hsla();
        CssColor::from_hsla(h, s, lightness, a).into()
    }

    pub fn blend(&self, color: DePlaceColor, factor: f32) -> DePlaceColor {
        DePlaceColor {
            r: self.r * (1.0 - factor) + color.r * factor,
            g: self.g * (1.0 - factor) + color.g * factor,
            b: self.b * (1.0 - factor) + color.b * factor,
            a: self.a * (1.0 - factor) + color.a * factor,
        }
    }

    pub fn set_alpha(&self, alpha: f32) -> DePlaceColor {
        let [h, s, l, _] = self.to_hsla();
        CssColor::from_hsla(h, s, l, alpha).into()
    }

    pub fn to_hsla(&self) -> [f32; 4] {
        CssColor::new(self.r, self.g, self.b, self.a).to_hsla()
    }

    pub fn to_rgb_hex_string(&self) -> String {
        format!(
            "#{:02x}{:02x}{:02x}",
            (self.r * 255.0) as u8,
            (self.g * 255.0) as u8,
            (self.b * 255.0) as u8
        )
    }

    pub fn from_rgb_hex_string(hex: &str) -> Option<DePlaceColor> {
        let hex = hex.trim_start_matches('#');
        let bytes = hex.as_bytes();
        if bytes.len() != 6 {
            return None;
        }
        let digit_pair = |hi: u8, lo: u8| -> Option<u8> {
            let hi = (hi as char).to_digit(16)?;
            let lo = (lo as char).to_digit(16)?;
            Some((hi * 16 + lo) as u8)
        };
        let r = digit_pair(bytes[0], bytes[1])? as f32 / 255.0;
        let g = digit_pair(bytes[2], bytes[3])? as f32 / 255.0;
        let b = digit_pair(bytes[4], bytes[5])? as f32 / 255.0;
        Some(DePlaceColor { r, g, b, a: 1.0 })
    }

    #[cfg(feature = "iced_desktop")]
    pub fn to_iced(self) -> iced::Color {
        self.into()
    }

    pub fn darken(&self, amount: f32) -> DePlaceColor {
        let amount = amount.clamp(0.0, 1.0);
        DePlaceColor::from_rgba(
            self.r * (1.0 - amount),
            self.g * (1.0 - amount),
            self.b * (1.0 - amount),
            self.a,
        )
    }

    pub fn from_rgba(r: f32, g: f32, b: f32, a: f32) -> DePlaceColor {
        DePlaceColor { r, g, b, a }
    }

    pub fn from_rgb8(r: u8, g: u8, b: u8) -> DePlaceColor {
        CssColor::from_rgba8(r, g, b, 255).into()
    }

    pub fn from_hsla(h: f32, s: f32, l: f32, a: f32) -> DePlaceColor {
        CssColor::from_hsla(h, s, l, a).into()
    }

    pub fn scale_alpha(&self, amount: f32) -> DePlaceColor {
        DePlaceColor::from_rgba(self.r, self.g, self.b, self.a * amount)
    }
}

impl From<&str> for DePlaceColor {
    fn from(string: &str) -> Self {
        let hash = Sha256::digest(string.as_bytes());
        let h = hash[0] as f32 / 255.0 * 360.0;
        CssColor::from_hsla(h, 0.9, 0.7, 1.0).into()
    }
}

impl From<CssColor> for DePlaceColor {
    fn from(color: CssColor) -> Self {
        DePlaceColor {
            r: color.r,
            g: color.g,
            b: color.b,
            a: color.a,
        }
    }
}

#[cfg(feature = "iced_desktop")]
impl From<DePlaceColor> for iced::Color {
    fn from(val: DePlaceColor) -> Self {
        iced::Color::from_rgba(val.r, val.g, val.b, val.a)
    }
}

#[cfg(feature = "iced_desktop")]
impl From<DePlaceColor> for iced::Background {
    fn from(val: DePlaceColor) -> Self {
        iced::Background::Color(iced::Color::from_rgba(val.r, val.g, val.b, val.a))
    }
}
