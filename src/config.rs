//! Ajustes del usuario, guardados como JSON.

use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf, time::SystemTime};

use crate::palette::Accent;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Clean,
    Color,
    Bars,
    Pills,
    Compact,
}

impl Theme {
    pub const ALL: [Theme; 5] = [Theme::Clean, Theme::Color, Theme::Bars, Theme::Pills, Theme::Compact];

    pub fn name(self) -> &'static str {
        match self {
            Theme::Clean => "Limpio",
            Theme::Color => "Color",
            Theme::Bars => "Barras",
            Theme::Pills => "Cápsulas",
            Theme::Compact => "Compacto",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextTone {
    /// Se elige según lo que haya detrás de la franja.
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub warn: u32,
    pub hot: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    pub accent: Accent,
    pub text_tone: TextTone,
    pub scale: f32,
    /// Temperaturas. El uso va aparte.
    pub show_cpu: bool,
    pub show_gpu: bool,
    pub show_ram: bool,
    pub show_cpu_usage: bool,
    pub show_gpu_usage: bool,
    pub show_disk: bool,
    pub cpu: Limits,
    pub gpu: Limits,
    pub ram: Limits,
    /// Pegada a la bandeja. Si es falso se usa `offset`.
    pub near_tray: bool,
    /// Distancia al inicio de la barra, en píxeles a 96 ppp.
    pub offset: i32,
    pub locked: bool,
    pub check_updates: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: Theme::Color,
            accent: Accent::Green,
            text_tone: TextTone::Auto,
            scale: 1.0,
            show_cpu: true,
            show_gpu: true,
            show_ram: true,
            show_cpu_usage: false,
            show_gpu_usage: false,
            show_disk: false,
            cpu: Limits { warn: 70, hot: 85 },
            gpu: Limits { warn: 70, hot: 83 },
            ram: Limits { warn: 75, hot: 90 },
            near_tray: true,
            offset: 180,
            locked: true,
            check_updates: true,
        }
    }
}

impl Config {
    pub fn directory() -> PathBuf {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("taskbar-sensors")
    }

    pub fn path() -> PathBuf {
        Self::directory().join("config.json")
    }

    pub fn modified() -> Option<SystemTime> {
        fs::metadata(Self::path()).and_then(|m| m.modified()).ok()
    }

    /// Un archivo ausente o dañado equivale a los valores iniciales.
    pub fn load() -> Self {
        fs::read_to_string(Self::path()).map(|text| Self::parse(&text)).unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        serde_json::from_str::<Self>(text).unwrap_or_default().sanitized()
    }

    fn sanitized(mut self) -> Self {
        self.scale = if self.scale.is_finite() { self.scale.clamp(0.8, 1.5) } else { 1.0 };
        self.offset = self.offset.clamp(0, 20_000);
        for limits in [&mut self.cpu, &mut self.gpu, &mut self.ram] {
            limits.warn = limits.warn.clamp(1, 109);
            limits.hot = limits.hot.clamp(limits.warn + 1, 110);
        }
        // Sin datos visibles no habría dónde hacer clic para volver a configurarla.
        if self.visible() == 0 {
            self.show_cpu = true;
        }
        self
    }

    /// Cuántos datos se muestran en la franja.
    pub fn visible(&self) -> usize {
        [self.show_cpu, self.show_cpu_usage, self.show_gpu, self.show_gpu_usage, self.show_ram, self.show_disk]
            .into_iter()
            .filter(|shown| *shown)
            .count()
    }

    /// Escribe a un temporal y lo renombra para no dejar nunca un archivo a medias.
    pub fn save(&self) -> io::Result<()> {
        fs::create_dir_all(Self::directory())?;
        let temporary = Self::directory().join(format!("config.{}.tmp", std::process::id()));
        fs::write(&temporary, serde_json::to_string_pretty(self)?)?;
        fs::rename(&temporary, Self::path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damaged_file_falls_back_to_defaults() {
        assert_eq!(Config::parse("{no es json"), Config::default());
    }

    #[test]
    fn missing_fields_keep_defaults() {
        let config = Config::parse(r#"{"theme":"compact"}"#);
        assert_eq!(config, Config { theme: Theme::Compact, ..Config::default() });
    }

    #[test]
    fn usage_alone_is_enough() {
        let config = Config::parse(r#"{"show_cpu":false,"show_gpu":false,"show_ram":false,"show_cpu_usage":true}"#);
        assert!(!config.show_cpu);
        assert_eq!(config.visible(), 1);
    }

    #[test]
    fn round_trip() {
        let config = Config { theme: Theme::Pills, near_tray: false, offset: 321, ..Config::default() };
        assert_eq!(Config::parse(&serde_json::to_string(&config).unwrap()), config);
    }

    #[test]
    fn unusable_values_are_corrected() {
        let config = Config::parse(
            r#"{"scale":99,"show_cpu":false,"show_gpu":false,"show_ram":false,"show_cpu_usage":false,
                "show_gpu_usage":false,"show_disk":false,"cpu":{"warn":95,"hot":40}}"#,
        );
        assert_eq!(config.scale, 1.5);
        assert!(config.show_cpu);
        assert!(config.cpu.hot > config.cpu.warn);
    }
}
