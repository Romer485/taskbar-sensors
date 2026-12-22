//! Colores de la franja y reglas de contraste.

use serde::{Deserialize, Serialize};

use crate::config::{Limits, TextTone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    Green,
    Blue,
    Violet,
    Pink,
    Neutral,
}

impl Accent {
    pub const ALL: [Accent; 5] = [Accent::Green, Accent::Blue, Accent::Violet, Accent::Pink, Accent::Neutral];

    pub fn name(self) -> &'static str {
        match self {
            Accent::Green => "Verde",
            Accent::Blue => "Azul",
            Accent::Violet => "Violeta",
            Accent::Pink => "Rosa",
            Accent::Neutral => "Neutro",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Normal,
    Warn,
    Hot,
}

impl Level {
    pub fn of(value: Option<u32>, limits: Limits) -> Self {
        match value {
            Some(v) if v >= limits.hot => Level::Hot,
            Some(v) if v >= limits.warn => Level::Warn,
            _ => Level::Normal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub text: Rgb,
    pub dim: Rgb,
    pub track: Rgb,
    pub normal: Rgb,
    pub warn: Rgb,
    pub hot: Rgb,
}

impl Palette {
    pub fn new(light_text: bool, accent: Accent) -> Self {
        if light_text {
            let text = Rgb(255, 255, 255);
            Self {
                text,
                dim: Rgb(214, 217, 223),
                track: Rgb(112, 118, 128),
                normal: match accent {
                    Accent::Green => Rgb(111, 224, 181),
                    Accent::Blue => Rgb(134, 196, 255),
                    Accent::Violet => Rgb(200, 180, 255),
                    Accent::Pink => Rgb(255, 170, 208),
                    Accent::Neutral => text,
                },
                warn: Rgb(255, 197, 97),
                hot: Rgb(255, 150, 140),
            }
        } else {
            let text = Rgb(20, 20, 20);
            Self {
                text,
                dim: Rgb(66, 66, 66),
                track: Rgb(168, 168, 168),
                normal: match accent {
                    Accent::Green => Rgb(6, 92, 66),
                    Accent::Blue => Rgb(10, 78, 145),
                    Accent::Violet => Rgb(86, 48, 165),
                    Accent::Pink => Rgb(150, 24, 90),
                    Accent::Neutral => text,
                },
                warn: Rgb(122, 70, 0),
                hot: Rgb(165, 25, 20),
            }
        }
    }

    pub fn level(&self, level: Level) -> Rgb {
        match level {
            Level::Normal => self.normal,
            Level::Warn => self.warn,
            Level::Hot => self.hot,
        }
    }
}

/// Luminancia relativa según WCAG.
pub fn luminance(Rgb(r, g, b): Rgb) -> f32 {
    let channel = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

/// Decide si conviene texto claro. El margen evita parpadeos en fondos intermedios.
pub fn use_light_text(tone: TextTone, background: Option<f32>, current: bool) -> bool {
    match (tone, background) {
        (TextTone::Light, _) => true,
        (TextTone::Dark, _) => false,
        (TextTone::Auto, None) => current,
        (TextTone::Auto, Some(l)) => l < if current { 0.21 } else { 0.15 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Rgb, b: Rgb) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_color_is_readable_on_its_taskbar() {
        for (light_text, bar) in [(true, Rgb(32, 32, 36)), (false, Rgb(240, 240, 240))] {
            for accent in Accent::ALL {
                let p = Palette::new(light_text, accent);
                for color in [p.text, p.dim, p.normal, p.warn, p.hot] {
                    assert!(contrast(color, bar) >= 4.5, "{accent:?} {color:?} sobre {bar:?}");
                }
            }
        }
    }

    #[test]
    fn text_tone_follows_background() {
        assert!(!use_light_text(TextTone::Auto, Some(0.9), true));
        assert!(use_light_text(TextTone::Auto, Some(0.02), false));
        assert!(use_light_text(TextTone::Light, Some(0.9), false));
    }

    #[test]
    fn middle_background_does_not_flicker() {
        for current in [true, false] {
            assert_eq!(use_light_text(TextTone::Auto, Some(0.18), current), current);
        }
    }

    #[test]
    fn levels_change_exactly_at_the_limit() {
        let limits = Limits { warn: 70, hot: 85 };
        assert_eq!(Level::of(Some(69), limits), Level::Normal);
        assert_eq!(Level::of(Some(70), limits), Level::Warn);
        assert_eq!(Level::of(Some(85), limits), Level::Hot);
        assert_eq!(Level::of(None, limits), Level::Normal);
    }
}
