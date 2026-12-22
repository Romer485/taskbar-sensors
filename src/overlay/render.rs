//! Dibujo de la franja con Direct2D sobre un mapa de bits con transparencia.

use std::{ffi::c_void, ptr::null_mut};

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{Result, w};
use windows_numerics::Vector2;

use crate::config::{Config, Limits, Theme};
use crate::palette::{Level, Palette, Rgb};
use crate::sensors::Reading;

/// Un dato listo para dibujar.
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    pub name: &'static str,
    pub text: String,
    pub unit: &'static str,
    /// Uso, junto a la temperatura.
    pub usage: Option<String>,
    /// De 0 a 1, para las barras.
    pub fraction: f32,
    pub level: Level,
}

pub fn metrics(reading: &Reading, config: &Config) -> Vec<Metric> {
    // El uso no avisa: que la CPU o el disco lleguen al 100 % un momento es normal.
    const QUIET: Limits = Limits { warn: u32::MAX, hot: u32::MAX };
    let show = |value: Option<u32>, unit: &str| value.map_or_else(|| "—".to_string(), |v| format!("{v}{unit}"));
    let metric = |name, value: Option<u32>, unit: &'static str, limits: Limits| Metric {
        name,
        text: show(value, unit),
        unit,
        usage: None,
        fraction: value.unwrap_or(0).min(100) as f32 / 100.0,
        level: Level::of(value, limits),
    };
    let chip = |name, temperature: Option<Option<u32>>, usage: Option<Option<u32>>, limits| match (temperature, usage) {
        (Some(temperature), usage) => {
            Some(Metric { usage: usage.map(|v| show(v, "%")), ..metric(name, temperature, "°", limits) })
        }
        (None, Some(usage)) => Some(metric(name, usage, "%", QUIET)),
        (None, None) => None,
    };
    [
        chip(
            "CPU",
            config.show_cpu.then_some(reading.cpu),
            config.show_cpu_usage.then_some(reading.cpu_usage),
            config.cpu,
        ),
        chip(
            "GPU",
            config.show_gpu.then_some(reading.gpu),
            config.show_gpu_usage.then_some(reading.gpu_usage),
            config.gpu,
        ),
        config.show_ram.then(|| metric("RAM", reading.ram, "%", config.ram)),
        config.show_disk.then(|| metric("DISCO", reading.disk, "%", QUIET)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// En una barra vertical no caben dos números juntos: el uso pasa a su propia celda.
fn stacked(metrics: &[Metric]) -> Vec<Metric> {
    let mut list = Vec::with_capacity(metrics.len() * 2);
    for metric in metrics {
        list.push(Metric { usage: None, ..metric.clone() });
        if let Some(usage) = &metric.usage {
            list.push(Metric { text: usage.clone(), unit: "%", usage: None, level: Level::Normal, ..metric.clone() });
        }
    }
    list
}

/// Todo lo que decide el aspecto. Si no cambia, no hace falta volver a dibujar.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub metrics: Vec<Metric>,
    pub theme: Theme,
    pub palette: Palette,
    pub scale: f32,
    /// Grosor de la barra: alto si es horizontal, ancho si es vertical.
    pub thickness: i32,
    pub vertical: bool,
    pub update_dot: bool,
}

struct Text {
    layout: IDWriteTextLayout,
    width: f32,
    height: f32,
}

struct Cell {
    name: Text,
    value: Text,
    usage: Option<Text>,
    /// Desde el inicio de la temperatura hasta el inicio del uso.
    usage_offset: f32,
    /// Ancho reservado para los números.
    values: f32,
    width: f32,
    height: f32,
}

pub struct Renderer {
    target: ID2D1DCRenderTarget,
    write: IDWriteFactory,
    surface: Option<Surface>,
}

impl Renderer {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            })?;
            let write = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            Ok(Self { target, write, surface: None })
        }
    }

    /// Dibuja la escena y devuelve el tamaño que necesita la ventana.
    pub fn draw(&mut self, scene: &Scene) -> Result<(i32, i32)> {
        let k = scene.scale;
        let theme = if scene.vertical { Theme::Compact } else { scene.theme };
        let split = if scene.vertical { stacked(&scene.metrics) } else { Vec::new() };
        let metrics = if scene.vertical { &split } else { &scene.metrics };
        let cells = metrics.iter().map(|m| self.cell(m, theme, k)).collect::<Result<Vec<_>>>()?;

        let gap = k * if theme == Theme::Pills { 6.0 } else { 10.0 };
        let margin = 6.0 * k;
        let along = |c: &Cell| if scene.vertical { c.height } else { c.width };
        let length = cells.iter().map(along).sum::<f32>() + gap * cells.len().saturating_sub(1) as f32 + margin * 2.0;
        let size = if scene.vertical {
            (scene.thickness.max(1), length.ceil() as i32)
        } else {
            (length.ceil() as i32, scene.thickness.max(1))
        };

        if self.surface.as_ref().is_none_or(|s| s.size != size) {
            self.surface = None;
            self.surface = Some(Surface::new(size)?);
        }
        let dc = self.surface.as_ref().unwrap().dc;
        let result = unsafe {
            self.target.BindDC(dc, &RECT { left: 0, top: 0, right: size.0, bottom: size.1 })?;
            self.target.BeginDraw();
            // Casi invisible, pero basta para que la franja reciba los clics.
            self.target.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 / 255.0 }));
            self.target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let painted = self.paint(scene, metrics, theme, &cells, size, margin, gap);
            self.target.EndDraw(None, None).and(painted)
        };
        result.map(|()| size)
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        scene: &Scene,
        metrics: &[Metric],
        theme: Theme,
        cells: &[Cell],
        size: (i32, i32),
        margin: f32,
        gap: f32,
    ) -> Result<()> {
        let k = scene.scale;
        let p = &scene.palette;
        let mut cursor = margin;
        for (cell, metric) in cells.iter().zip(metrics) {
            let (x, y) = if scene.vertical {
                ((size.0 as f32 - cell.width) / 2.0, cursor)
            } else {
                (cursor, (size.1 as f32 - cell.height) / 2.0)
            };
            cursor += gap + if scene.vertical { cell.height } else { cell.width };

            let level = p.level(metric.level);
            // En los temas sobrios el número solo se tiñe cuando hay algo que avisar.
            let quiet = if metric.level == Level::Normal { p.text } else { level };
            // La temperatura es lo principal; el uso la acompaña en el color del texto.
            let values = |right_aligned: bool, x: f32, y: f32, color: Rgb| -> Result<()> {
                let Some(usage) = &cell.usage else {
                    let shift = if right_aligned { cell.values - cell.value.width } else { 0.0 };
                    return self.text(&cell.value, x + shift, y, color);
                };
                let shift = if right_aligned { cell.values - cell.usage_offset - usage.width } else { 0.0 };
                self.text(&cell.value, x + shift, y, color)?;
                self.text(usage, x + shift + cell.usage_offset, y, p.text)
            };
            match theme {
                Theme::Clean | Theme::Color => {
                    self.text(&cell.name, x, y, p.dim)?;
                    let color = if theme == Theme::Color { level } else { quiet };
                    values(false, x + cell.name.width + 4.0 * k, y, color)?;
                }
                Theme::Bars => {
                    self.text(&cell.name, x, y, p.dim)?;
                    values(true, x + cell.width - cell.values, y, quiet)?;
                    let (top, height) = (y + cell.name.height + 2.0 * k, 3.0 * k);
                    self.bar(x, top, cell.width, height, p.track)?;
                    if metric.fraction > 0.0 {
                        self.bar(x, top, (cell.width * metric.fraction).max(height), height, level)?;
                    }
                }
                Theme::Pills => {
                    self.outline(x, y, cell.width, cell.height, k, p.track)?;
                    let radius = 3.0 * k;
                    self.dot(x + 10.0 * k + radius, y + cell.height / 2.0, radius, level)?;
                    let (left, top) = (x + 21.0 * k, y + (cell.height - cell.name.height) / 2.0);
                    self.text(&cell.name, left, top, p.dim)?;
                    values(false, left + cell.name.width + 4.0 * k, top, quiet)?;
                }
                Theme::Compact => {
                    let used = cell.usage.as_ref().map_or(cell.value.width, |usage| cell.usage_offset + usage.width);
                    values(false, x + (cell.width - used) / 2.0, y, level)?;
                    let top = y + cell.height - cell.name.height;
                    self.text(&cell.name, x + (cell.width - cell.name.width) / 2.0, top, p.dim)?;
                }
            }
        }
        if scene.update_dot {
            self.dot(size.0 as f32 - 4.0 * k, 7.0 * k, 2.5 * k, p.warn)?;
        }
        Ok(())
    }

    fn cell(&self, metric: &Metric, theme: Theme, k: f32) -> Result<Cell> {
        let (name_size, value_size) = match theme {
            Theme::Compact => (10.5, 14.5),
            Theme::Bars => (11.5, 11.5),
            _ => (12.5, 12.5),
        };
        let name = self.measure(metric.name, name_size * k, DWRITE_FONT_WEIGHT_NORMAL)?;
        let number = |text: &str| self.measure(text, value_size * k, DWRITE_FONT_WEIGHT_SEMI_BOLD);
        let value = number(&metric.text)?;
        let usage = metric.usage.as_deref().map(number).transpose()?;
        // Ancho fijo para dos cifras, para que la franja no baile. El espacio antes del símbolo
        // depende de la última cifra, así que se reserva el mayor.
        let reserve = |unit: &str, width: f32| -> Result<f32> {
            (0..10).try_fold(width, |widest, digit| Ok(widest.max(number(&format!("8{digit}{unit}"))?.width)))
        };
        let mut value_width = reserve(metric.unit, value.width)?;
        let usage_offset = value_width + 4.0 * k;
        if let Some(usage) = &usage {
            value_width = usage_offset + reserve("%", usage.width)?;
        }
        let inline = name.width + 4.0 * k + value_width;
        let (width, height) = match theme {
            Theme::Clean | Theme::Color => (inline, name.height),
            Theme::Bars => ((name.width + 8.0 * k + value_width).max(54.0 * k), name.height + 5.0 * k),
            Theme::Pills => (inline + 31.0 * k, name.height + 7.0 * k),
            Theme::Compact => (name.width.max(value_width), name.height + value.height - 3.0 * k),
        };
        Ok(Cell { name, value, usage, usage_offset, values: value_width, width, height })
    }

    fn measure(&self, text: &str, size: f32, weight: DWRITE_FONT_WEIGHT) -> Result<Text> {
        unsafe {
            let format = self.write.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("es"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let wide: Vec<u16> = text.encode_utf16().collect();
            let layout = self.write.CreateTextLayout(&wide, &format, 1000.0, 200.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(Text { layout, width: metrics.widthIncludingTrailingWhitespace, height: metrics.height })
        }
    }

    fn brush(&self, Rgb(r, g, b): Rgb) -> Result<ID2D1SolidColorBrush> {
        let c = |v: u8| v as f32 / 255.0;
        unsafe { self.target.CreateSolidColorBrush(&D2D1_COLOR_F { r: c(r), g: c(g), b: c(b), a: 1.0 }, None) }
    }

    fn text(&self, text: &Text, x: f32, y: f32, color: Rgb) -> Result<()> {
        let origin = Vector2 { x: x.round(), y: y.round() };
        unsafe { self.target.DrawTextLayout(origin, &text.layout, &self.brush(color)?, D2D1_DRAW_TEXT_OPTIONS_NONE) };
        Ok(())
    }

    fn bar(&self, x: f32, y: f32, width: f32, height: f32, color: Rgb) -> Result<()> {
        let rounded = rounded(x, y, width, height);
        unsafe { self.target.FillRoundedRectangle(&rounded, &self.brush(color)?) };
        Ok(())
    }

    fn outline(&self, x: f32, y: f32, width: f32, height: f32, k: f32, color: Rgb) -> Result<()> {
        let rounded = rounded(x, y, width, height);
        unsafe { self.target.DrawRoundedRectangle(&rounded, &self.brush(color)?, k, None) };
        Ok(())
    }

    fn dot(&self, x: f32, y: f32, radius: f32, color: Rgb) -> Result<()> {
        let ellipse = D2D1_ELLIPSE { point: Vector2 { x, y }, radiusX: radius, radiusY: radius };
        unsafe { self.target.FillEllipse(&ellipse, &self.brush(color)?) };
        Ok(())
    }

    /// Muestra en la ventana lo último dibujado.
    pub fn present(&self, window: HWND, position: (i32, i32)) -> Result<()> {
        let Some(surface) = &self.surface else { return Ok(()) };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                window,
                None,
                Some(&POINT { x: position.0, y: position.1 }),
                Some(&SIZE { cx: surface.size.0, cy: surface.size.1 }),
                Some(surface.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}

fn rounded(x: f32, y: f32, width: f32, height: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: x, top: y, right: x + width, bottom: y + height },
        radiusX: height / 2.0,
        radiusY: height / 2.0,
    }
}

/// Mapa de bits de 32 bits con su contexto de dibujo.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    size: (i32, i32),
}

impl Surface {
    fn new(size: (i32, i32)) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.0,
                biHeight: -size.1,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits: *mut c_void = null_mut();
            match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) => Ok(Self { dc, bitmap, previous: SelectObject(dc, bitmap.into()), size }),
                Err(error) => {
                    let _ = DeleteDC(dc);
                    Err(error)
                }
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Color típico de la pantalla justo a los lados de la franja, sin incluirla a ella.
pub fn sample_background(area: super::layout::Area) -> Option<Rgb> {
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let mut pixels = Vec::new();
        for x in [area.left - 2, area.right + 1] {
            for step in 1..8 {
                let color = GetPixel(screen, x, area.top + area.height() * step / 8);
                if color.0 != CLR_INVALID {
                    pixels.push(Rgb(color.0 as u8, (color.0 >> 8) as u8, (color.0 >> 16) as u8));
                }
            }
        }
        ReleaseDC(None, screen);
        // La mediana ignora un icono o un borde suelto.
        pixels.sort_by_key(|c| c.0 as u32 * 3 + c.1 as u32 * 6 + c.2 as u32);
        pixels.get(pixels.len() / 2).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Accent;

    fn full() -> Reading {
        Reading {
            cpu: Some(44),
            gpu: Some(43),
            ram: Some(51),
            cpu_usage: Some(12),
            gpu_usage: Some(5),
            disk: Some(3),
            ..Default::default()
        }
    }

    fn everything() -> Config {
        Config { show_cpu_usage: true, show_gpu_usage: true, show_disk: true, ..Config::default() }
    }

    fn shown(config: Config) -> Vec<String> {
        metrics(&full(), &config)
            .into_iter()
            .map(|m| [m.name.to_string(), m.text].into_iter().chain(m.usage).collect::<Vec<_>>().join(" "))
            .collect()
    }

    fn scene(theme: Theme, vertical: bool, cpu: Option<u32>) -> Scene {
        let config = Config { theme, ..everything() };
        let reading = Reading { cpu, ..full() };
        Scene {
            metrics: metrics(&reading, &config),
            theme,
            palette: Palette::new(true, Accent::Green),
            scale: 1.0,
            thickness: 48,
            vertical,
            update_dot: false,
        }
    }

    #[test]
    fn starts_exactly_as_it_was_approved() {
        assert_eq!(shown(Config::default()), ["CPU 44°", "GPU 43°", "RAM 51%"]);
    }

    #[test]
    fn usage_goes_next_to_its_temperature() {
        assert_eq!(shown(everything()), ["CPU 44° 12%", "GPU 43° 5%", "RAM 51%", "DISCO 3%"]);
    }

    #[test]
    fn usage_can_be_shown_without_temperature() {
        let config = Config { show_cpu: false, show_gpu: false, show_gpu_usage: false, ..everything() };
        assert_eq!(shown(config), ["CPU 12%", "RAM 51%", "DISCO 3%"]);
    }

    #[test]
    fn full_usage_is_not_a_warning() {
        let reading = Reading { cpu_usage: Some(100), disk: Some(100), ..full() };
        let config = Config { show_cpu: false, ..everything() };
        assert!(metrics(&reading, &config).iter().all(|m| m.level == Level::Normal));
    }

    #[test]
    fn vertical_bar_gives_usage_its_own_cell() {
        let list = stacked(&metrics(&full(), &everything()));
        let texts: Vec<_> = list.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["44°", "12%", "43°", "5%", "51%", "3%"]);
        assert!(list.iter().all(|m| m.usage.is_none()));
    }

    #[test]
    fn missing_sensor_is_a_dash() {
        assert_eq!(metrics(&Reading::default(), &Config::default())[0].text, "—");
    }

    #[test]
    fn hidden_metrics_are_left_out() {
        let config = Config { show_gpu: false, show_gpu_usage: false, ..everything() };
        assert_eq!(metrics(&Reading::default(), &config).len(), 3);
    }

    #[test]
    fn every_theme_draws_and_keeps_its_width() {
        let mut renderer = Renderer::new().unwrap();
        for theme in Theme::ALL {
            let two_digits = renderer.draw(&scene(theme, false, Some(44))).unwrap();
            assert_eq!(two_digits.1, 48);
            assert!((60..480).contains(&two_digits.0), "{theme:?} mide {two_digits:?}");
            for other in [7, 11, 77, 88] {
                assert_eq!(renderer.draw(&scene(theme, false, Some(other))).unwrap(), two_digits, "{theme:?} {other}");
            }
            assert_eq!(renderer.draw(&scene(theme, true, Some(44))).unwrap().0, 48);
        }
    }
}
