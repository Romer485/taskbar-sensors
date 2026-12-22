//! Ventana de configuración. Es un proceso aparte: solo gasta memoria mientras está abierta.

use std::{
    fs,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Layout, Margin, Pos2,
    Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow};
use windows::core::HSTRING;

use crate::config::{Config, Limits, TextTone, Theme};
use crate::palette::{Accent, Level, Palette, Rgb};
use crate::sensors::{Reading, Sensors};
use crate::{autostart, system, update};

pub const TITLE: &str = "Configuración de Taskbar Sensors";
const SIZE: [f32; 2] = [640.0, 680.0];
const BAR: Color32 = Color32::from_rgb(32, 32, 36);
const LIGHT_BAR: Color32 = Color32::from_rgb(238, 238, 240);

pub fn run() -> Result<(), String> {
    if crate::claim("Local\\TaskbarSensors2.Settings").is_none() {
        unsafe {
            if let Ok(window) = FindWindowW(None, &HSTRING::from(TITLE)) {
                let _ = ShowWindow(window, SW_RESTORE);
                let _ = SetForegroundWindow(window);
            }
        }
        return Ok(());
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).map_err(|e| e.to_string())?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(SIZE)
            .with_min_inner_size([600.0, 420.0])
            .with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(TITLE, options, Box::new(|cc| Ok(Box::new(Settings::new(&cc.egui_ctx)))))
        .map_err(|e| format!("No se pudo abrir la configuración: {e}"))
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Look,
    Data,
    General,
}

enum Update {
    Idle,
    Checking,
    UpToDate,
    Available(update::Release),
    Installing(update::Release),
    Failed(String),
}

enum Event {
    Update(Update),
    Autostart(bool, Option<String>),
}

struct Settings {
    config: Config,
    saved: Config,
    save_error: Option<String>,
    tab: Tab,
    reading: Arc<Mutex<Reading>>,
    autostart: bool,
    autostart_busy: bool,
    autostart_error: Option<String>,
    update: Update,
    events: mpsc::Receiver<Event>,
    sender: mpsc::Sender<Event>,
}

impl Settings {
    fn new(ctx: &egui::Context) -> Self {
        install_fonts(ctx);
        install_style(ctx);
        let reading = Arc::new(Mutex::new(Reading::default()));
        let (shared, repaint) = (reading.clone(), ctx.clone());
        thread::spawn(move || {
            let mut sensors = Sensors::new();
            loop {
                *shared.lock().unwrap() = sensors.read();
                repaint.request_repaint();
                thread::sleep(Duration::from_secs(1));
            }
        });
        let (sender, events) = mpsc::channel();
        let config = Config::load();
        let mut settings = Self {
            saved: config.clone(),
            save_error: None,
            tab: Tab::Look,
            reading,
            autostart: autostart::is_enabled(),
            autostart_busy: false,
            autostart_error: None,
            update: Update::Idle,
            events,
            sender,
            config,
        };
        if settings.config.check_updates {
            settings.check_updates(ctx);
        }
        settings
    }

    fn background(&self, ctx: &egui::Context, work: impl FnOnce() -> Event + Send + 'static) {
        let (sender, ctx) = (self.sender.clone(), ctx.clone());
        thread::spawn(move || {
            let _ = sender.send(work());
            ctx.request_repaint();
        });
    }

    fn check_updates(&mut self, ctx: &egui::Context) {
        self.update = Update::Checking;
        self.background(ctx, || {
            Event::Update(match update::check() {
                Ok(Some(release)) => Update::Available(release),
                Ok(None) => Update::UpToDate,
                Err(error) => Update::Failed(error),
            })
        });
    }

    fn install_update(&mut self, ctx: &egui::Context, release: update::Release) {
        self.update = Update::Installing(release.clone());
        self.background(ctx, move || {
            Event::Update(match update::install(&release) {
                // El instalador cierra esta ventana.
                Ok(()) => Update::Installing(release),
                Err(error) => Update::Failed(error),
            })
        });
    }

    fn set_autostart(&mut self, ctx: &egui::Context, on: bool) {
        self.autostart_busy = true;
        self.autostart_error = None;
        self.background(ctx, move || {
            let result = if system::is_elevated() {
                if on { autostart::enable() } else { autostart::disable() }
            } else if !system::relaunch_elevated(if on { "--autostart-on" } else { "--autostart-off" }) {
                Err("No se dio permiso para cambiarlo".into())
            } else {
                // El otro proceso tarda un momento en registrar la tarea.
                let done = (0..20).any(|_| {
                    thread::sleep(Duration::from_millis(250));
                    autostart::is_enabled() == on
                });
                if done { Ok(()) } else { Err("Windows no aplicó el cambio".into()) }
            };
            Event::Autostart(autostart::is_enabled(), result.err())
        });
    }
}

impl eframe::App for Settings {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Update(state) => self.update = state,
                Event::Autostart(on, error) => {
                    self.autostart = on;
                    self.autostart_error = error;
                    self.autostart_busy = false;
                }
            }
        }
        // La franja también puede cambiar los ajustes, desde su menú o al arrastrarla.
        if self.config == self.saved && !ctx.input(|i| i.pointer.any_down()) {
            let current = Config::load();
            if current != self.saved {
                self.config = current.clone();
                self.saved = current;
            }
        }

        let reading = self.reading.lock().unwrap().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(ui.visuals().panel_fill).inner_margin(Margin::same(20)))
            .show(ui, |ui| {
                self.header(ui);
                ui.add_space(14.0);
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
                    Tab::Look => self.look(ui, &reading),
                    Tab::Data => self.data(ui, &reading),
                    Tab::General => self.general(ui, &ctx),
                });
            });

        // Al soltar un control, no en cada píxel del arrastre.
        if self.config != self.saved && !ctx.input(|i| i.pointer.any_down()) {
            self.save_error = self.config.save().err().map(|e| format!("No se pudo guardar: {e}"));
            self.saved = self.config.clone();
        }
    }
}

impl Settings {
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (tab, name) in [(Tab::Look, "Apariencia"), (Tab::Data, "Datos"), (Tab::General, "General")] {
                if tab_button(ui, name, self.tab == tab).clicked() {
                    self.tab = tab;
                }
            }
            if let Update::Available(release) = &self.update {
                let label = format!("Versión {} disponible", release.version);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(label).clicked() {
                        self.tab = Tab::General;
                    }
                });
            }
        });
        if let Some(error) = &self.save_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn look(&mut self, ui: &mut Ui, reading: &Reading) {
        heading(ui, "Tema");
        let metrics = crate::overlay::metrics(reading, &self.config);
        let light_text = self.config.text_tone != TextTone::Dark;
        let palette = Palette::new(light_text, self.config.accent);
        for theme in Theme::ALL {
            if theme_row(ui, theme, self.config.theme == theme, &palette, light_text, &metrics).clicked() {
                self.config.theme = theme;
            }
            ui.add_space(6.0);
        }

        ui.add_space(12.0);
        group(ui, |ui| {
            row(ui, "Color", "Cuando la temperatura es normal", |ui| {
                for accent in Accent::ALL.into_iter().rev() {
                    let color = color(Palette::new(ui.visuals().dark_mode, accent).normal);
                    if swatch(ui, color, self.config.accent == accent).on_hover_text(accent.name()).clicked() {
                        self.config.accent = accent;
                    }
                }
            });
            row(ui, "Texto", "Automático se adapta a lo que haya detrás", |ui| {
                // De derecha a izquierda.
                for (tone, name) in
                    [(TextTone::Dark, "Oscuro"), (TextTone::Light, "Claro"), (TextTone::Auto, "Automático")]
                {
                    ui.selectable_value(&mut self.config.text_tone, tone, name);
                }
            });
            row(ui, "Tamaño", "", |ui| {
                let mut percent = self.config.scale * 100.0;
                let slider = egui::Slider::new(&mut percent, 80.0..=150.0).step_by(5.0).fixed_decimals(0).suffix(" %");
                if ui.add(slider).changed() {
                    self.config.scale = percent / 100.0;
                }
            });
        });
    }

    fn data(&mut self, ui: &mut Ui, reading: &Reading) {
        let last = self.config.visible() == 1;
        let config = &mut self.config;
        let load_error = reading.load_error.as_deref();
        sensor(ui, "Procesador", |ui| {
            let status = status(reading.cpu, "°", reading.cpu_error.as_deref());
            show_row(ui, "Temperatura", &status, &mut config.show_cpu, last);
            limit_rows(ui, "°", config.show_cpu, &mut config.cpu);
            show_row(ui, "Uso", &status_usage(reading.cpu_usage, load_error), &mut config.show_cpu_usage, last);
        });
        sensor(ui, "Tarjeta gráfica", |ui| {
            let error = reading.gpu_error.as_deref();
            show_row(ui, "Temperatura", &status(reading.gpu, "°", error), &mut config.show_gpu, last);
            limit_rows(ui, "°", config.show_gpu, &mut config.gpu);
            show_row(ui, "Uso", &status_usage(reading.gpu_usage, error), &mut config.show_gpu_usage, last);
        });
        sensor(ui, "Memoria RAM", |ui| {
            show_row(ui, "Uso", &status(reading.ram, "%", None), &mut config.show_ram, last);
            limit_rows(ui, "%", config.show_ram, &mut config.ram);
        });
        sensor(ui, "Disco", |ui| {
            let status = match reading.disk {
                Some(value) => format!("Ahora: {value}%. Con varios discos, el más ocupado"),
                None => status_usage(None, load_error),
            };
            show_row(ui, "Uso", &status, &mut config.show_disk, last);
        });
        if !system::is_elevated() {
            ui.label(RichText::new("La temperatura del procesador necesita permisos de administrador.").weak());
            if ui.button("Reiniciar la franja como administrador").clicked() && system::relaunch_elevated("--replace") {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn general(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        heading(ui, "Posición");
        group(ui, |ui| {
            row(ui, "Junto a la bandeja", "Sigue a los iconos y al reloj", |ui| toggle(ui, &mut self.config.near_tray));
            row(ui, "Fijar posición", "Desactívalo para arrastrar la franja con el ratón", |ui| {
                toggle(ui, &mut self.config.locked)
            });
        });

        ui.add_space(16.0);
        heading(ui, "Windows");
        group(ui, |ui| {
            let available = autostart::is_available();
            let hint = if available {
                "Arranca con permisos de administrador, sin preguntar"
            } else {
                "Solo disponible en la versión instalada"
            };
            row(ui, "Iniciar con Windows", hint, |ui| {
                ui.add_enabled_ui(available && !self.autostart_busy, |ui| {
                    let mut on = self.autostart;
                    toggle(ui, &mut on);
                    if on != self.autostart {
                        self.set_autostart(ctx, on);
                    }
                });
            });
            if let Some(error) = &self.autostart_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });

        ui.add_space(16.0);
        heading(ui, "Actualizaciones");
        group(ui, |ui| {
            row(ui, "Buscar automáticamente", "Consulta GitHub dos veces al día", |ui| {
                toggle(ui, &mut self.config.check_updates)
            });
            let mut check = false;
            let mut install = None;
            let title = format!("Versión {}", update::Version::current());
            let status = match &self.update {
                Update::Idle => String::new(),
                Update::Checking => "Buscando…".into(),
                Update::UpToDate => "Tienes la última versión".into(),
                Update::Available(release) => format!("La versión {} está disponible", release.version),
                Update::Installing(release) => format!("Descargando la versión {}…", release.version),
                Update::Failed(error) => error.clone(),
            };
            row(ui, &title, &status, |ui| match &self.update {
                Update::Checking | Update::Installing(_) => {
                    ui.spinner();
                }
                Update::Available(release) => {
                    if ui.button("Actualizar ahora").clicked() {
                        install = Some(release.clone());
                    }
                }
                _ => check = ui.button("Buscar ahora").clicked(),
            });
            if check {
                self.check_updates(ctx);
            }
            if let Some(release) = install {
                self.install_update(ctx, release);
            }
        });
        ui.add_space(12.0);
        if ui.link("Ver el proyecto en GitHub").clicked() {
            system::open_web(update::REPOSITORY);
        }
    }
}

fn status(value: Option<u32>, unit: &str, error: Option<&str>) -> String {
    match (value, error) {
        (Some(value), _) => format!("Ahora: {value}{unit}"),
        (None, Some(error)) => error.to_string(),
        (None, None) => "Leyendo…".into(),
    }
}

fn status_usage(value: Option<u32>, error: Option<&str>) -> String {
    status(value, "%", error.or(Some("Este equipo no lo informa")))
}

fn sensor(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui)) {
    heading(ui, name);
    group(ui, content);
    ui.add_space(14.0);
}

/// Fila para mostrar u ocultar un dato. Siempre queda uno: sin franja no habría dónde hacer clic.
fn show_row(ui: &mut Ui, title: &str, status: &str, shown: &mut bool, last: bool) {
    let locked = *shown && last;
    row(ui, title, status, |ui| {
        ui.add_enabled_ui(!locked, |ui| toggle(ui, shown)).response.on_hover_text(if locked {
            "Debe quedar al menos un dato visible"
        } else {
            "Mostrar u ocultar"
        });
    });
}

fn limit_rows(ui: &mut Ui, unit: &str, enabled: bool, limits: &mut Limits) {
    ui.add_enabled_ui(enabled, |ui| {
        row(ui, "Avisar en ámbar desde", "", |ui| {
            ui.add(egui::Slider::new(&mut limits.warn, 30..=99).suffix(unit));
        });
        row(ui, "Avisar en rojo desde", "", |ui| {
            ui.add(egui::Slider::new(&mut limits.hot, 31..=100).suffix(unit));
        });
    });
    limits.hot = limits.hot.max(limits.warn + 1);
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(FontId::new(15.0, bold())));
    ui.add_space(6.0);
}

fn group(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(ui.visuals().faint_bg_color)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

/// Texto a la izquierda y control a la derecha. Los controles se añaden de derecha a izquierda.
fn row(ui: &mut Ui, title: &str, hint: &str, control: impl FnOnce(&mut Ui)) {
    let height = if hint.is_empty() { 34.0 } else { 46.0 };
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_height(height);
        control(ui);
        ui.with_layout(Layout::top_down(Align::Min).with_main_align(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add_space(if hint.is_empty() { 8.0 } else { 5.0 });
            ui.label(title);
            if !hint.is_empty() {
                ui.add(egui::Label::new(RichText::new(hint).size(12.0).weak()).truncate());
            }
        });
    });
}

fn tab_button(ui: &mut Ui, name: &str, selected: bool) -> Response {
    let font = FontId::new(15.0, if selected { bold() } else { FontFamily::Proportional });
    let visuals = ui.visuals();
    let text = if selected { visuals.strong_text_color() } else { visuals.weak_text_color() };
    let button = egui::Button::new(RichText::new(name).font(font).color(text)).frame(false);
    let response = ui.add(button);
    if selected {
        let line =
            Rect::from_min_size(response.rect.left_bottom() + vec2(4.0, 1.0), vec2(response.rect.width() - 8.0, 2.0));
        ui.painter().rect_filled(line, 1.0, ui.visuals().selection.bg_fill);
    }
    ui.add_space(8.0);
    response
}

fn toggle(ui: &mut Ui, on: &mut bool) {
    let (rect, mut response) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), *on, ""));
    let how = ui.ctx().animate_bool(response.id, *on);
    let visuals = ui.visuals();
    let track = if *on { visuals.selection.bg_fill } else { visuals.widgets.inactive.bg_fill };
    ui.painter().rect_filled(rect, 11.0, track);
    let knob = pos2(egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, how), rect.center().y);
    ui.painter().circle_filled(knob, 7.5, Color32::WHITE);
    focus_ring(ui, &response, rect, 11);
}

fn swatch(ui: &mut Ui, color: Color32, selected: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    ui.painter().circle_filled(rect.center(), 8.5, color);
    if selected {
        ui.painter().circle_stroke(rect.center(), 12.0, Stroke::new(2.0, ui.visuals().strong_text_color()));
    }
    focus_ring(ui, &response, rect, 6);
    response
}

fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: u8) {
    if response.has_focus() {
        let stroke = Stroke::new(2.0, ui.visuals().selection.bg_fill);
        ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(radius), stroke, StrokeKind::Outside);
    }
}

/// Fila seleccionable con el tema dibujado tal como se verá en la barra.
fn theme_row(
    ui: &mut Ui,
    theme: Theme,
    selected: bool,
    palette: &Palette,
    dark_bar: bool,
    metrics: &[crate::overlay::Metric],
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, theme.name()));
    let visuals = ui.visuals();
    let radius = CornerRadius::same(8);
    ui.painter().rect_filled(rect, radius, visuals.faint_bg_color);
    let bar = Rect::from_min_max(rect.min + vec2(110.0, 0.0), rect.max);
    let right = CornerRadius { nw: 0, sw: 0, ne: 8, se: 8 };
    ui.painter().rect_filled(bar, right, if dark_bar { BAR } else { LIGHT_BAR });
    if selected || response.hovered() {
        let stroke = if selected {
            Stroke::new(2.0, visuals.selection.bg_fill)
        } else {
            Stroke::new(1.0, visuals.widgets.hovered.bg_stroke.color)
        };
        ui.painter().rect_stroke(rect, radius, stroke, StrokeKind::Inside);
    }
    let font = FontId::new(14.0, if selected { bold() } else { FontFamily::Proportional });
    ui.painter().text(
        rect.left_center() + vec2(14.0, 0.0),
        Align2::LEFT_CENTER,
        theme.name(),
        font,
        visuals.strong_text_color(),
    );
    preview(ui, bar, theme, palette, metrics);
    focus_ring(ui, &response, rect, 8);
    response
}

fn preview(ui: &Ui, bar: Rect, theme: Theme, p: &Palette, metrics: &[crate::overlay::Metric]) {
    let painter = ui.painter();
    let font = |size: f32, strong: bool| FontId::new(size, if strong { bold() } else { FontFamily::Proportional });
    let width = |text: &str, font: FontId| painter.layout_no_wrap(text.into(), font, Color32::WHITE).size().x;
    let put = |at: Pos2, align: Align2, text: &str, font: FontId, c: Rgb| {
        painter.text(at, align, text, font, color(c));
    };
    let (name_size, value_size) = match theme {
        Theme::Compact => (10.5, 14.5),
        Theme::Bars => (11.5, 11.5),
        _ => (12.5, 12.5),
    };
    let cells: Vec<(f32, f32, f32)> = metrics
        .iter()
        .map(|m| {
            let (n, v) = (width(m.name, font(name_size, false)), width(&m.text, font(value_size, true)));
            let v = v + m.usage.as_ref().map_or(0.0, |usage| 4.0 + width(usage, font(value_size, true)));
            let total = match theme {
                Theme::Clean | Theme::Color => n + 4.0 + v,
                Theme::Bars => (n + 8.0 + v).max(54.0),
                Theme::Pills => n + v + 35.0,
                Theme::Compact => n.max(v),
            };
            (n, v, total)
        })
        .collect();
    let gap = if theme == Theme::Pills { 6.0 } else { 10.0 };
    let total = cells.iter().map(|c| c.2).sum::<f32>() + gap * cells.len().saturating_sub(1) as f32;
    let (mut x, y) = (bar.center().x - total / 2.0, bar.center().y);
    for (m, (name, value, width)) in metrics.iter().zip(cells) {
        // La temperatura y, si se muestra, el uso a su derecha.
        let values = |at: Pos2, c: Rgb| {
            put(at, Align2::LEFT_CENTER, &m.text, font(value_size, true), c);
            if let Some(usage) = &m.usage {
                put(at + vec2(value, 0.0), Align2::RIGHT_CENTER, usage, font(value_size, true), p.text);
            }
        };
        let level = p.level(m.level);
        let quiet = if m.level == Level::Normal { p.text } else { level };
        match theme {
            Theme::Clean | Theme::Color => {
                put(pos2(x, y), Align2::LEFT_CENTER, m.name, font(name_size, false), p.dim);
                let c = if theme == Theme::Color { level } else { quiet };
                values(pos2(x + name + 4.0, y), c);
            }
            Theme::Bars => {
                put(pos2(x, y - 3.0), Align2::LEFT_CENTER, m.name, font(name_size, false), p.dim);
                values(pos2(x + width - value, y - 3.0), quiet);
                let track = Rect::from_min_size(pos2(x, y + 7.0), vec2(width, 3.0));
                painter.rect_filled(track, 1.5, color(p.track));
                if m.fraction > 0.0 {
                    let fill = Rect::from_min_size(track.min, vec2((width * m.fraction).max(3.0), 3.0));
                    painter.rect_filled(fill, 1.5, color(level));
                }
            }
            Theme::Pills => {
                let pill = Rect::from_center_size(pos2(x + width / 2.0, y), vec2(width, 24.0));
                painter.rect_stroke(pill, CornerRadius::same(12), Stroke::new(1.0, color(p.track)), StrokeKind::Inside);
                painter.circle_filled(pos2(x + 13.0, y), 3.0, color(level));
                put(pos2(x + 21.0, y), Align2::LEFT_CENTER, m.name, font(name_size, false), p.dim);
                values(pos2(x + 25.0 + name, y), quiet);
            }
            Theme::Compact => {
                values(pos2(x + (width - value) / 2.0, y - 7.0), level);
                put(pos2(x + width / 2.0, y + 9.0), Align2::CENTER_CENTER, m.name, font(name_size, false), p.dim);
            }
        }
        x += width + gap;
    }
}

fn color(Rgb(r, g, b): Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let mut strong = fallback.clone();
    for (name, file, list) in [
        ("segoe", "segoeui.ttf", fonts.families.get_mut(&FontFamily::Proportional).unwrap()),
        ("segoe-bold", "seguisb.ttf", &mut strong),
    ] {
        // Si faltara Segoe UI, se usa la letra incluida en egui.
        if let Ok(data) = fs::read(format!(r"C:\Windows\Fonts\{file}")) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
            list.insert(0, name.into());
        }
    }
    fonts.families.insert(bold(), strong);
    ctx.set_fonts(fonts);
}

fn install_style(ctx: &egui::Context) {
    use egui::{TextStyle, Visuals};
    for (theme, mut visuals) in [(egui::Theme::Dark, Visuals::dark()), (egui::Theme::Light, Visuals::light())] {
        let dark = theme == egui::Theme::Dark;
        let pick = |d: [u8; 3], l: [u8; 3]| {
            let [r, g, b] = if dark { d } else { l };
            Color32::from_rgb(r, g, b)
        };
        visuals.panel_fill = pick([25, 26, 30], [246, 247, 249]);
        visuals.faint_bg_color = pick([36, 38, 44], [255, 255, 255]);
        visuals.selection.bg_fill = pick([20, 122, 92], [12, 122, 90]);
        visuals.selection.stroke.color = Color32::WHITE;
        visuals.hyperlink_color = pick([111, 224, 181], [6, 92, 66]);
        visuals.weak_text_color = Some(pick([164, 169, 180], [92, 97, 107]));
        visuals.error_fg_color = pick([255, 150, 140], [165, 25, 20]);
        let text = pick([228, 230, 235], [32, 34, 40]);
        let fills = [
            pick([58, 61, 70], [214, 217, 223]),
            pick([70, 74, 85], [200, 204, 212]),
            pick([80, 85, 97], [188, 193, 202]),
        ];
        visuals.widgets.noninteractive.fg_stroke.color = text;
        for (widget, fill) in [&mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active]
            .into_iter()
            .zip(fills)
        {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.fg_stroke.color = text;
            widget.corner_radius = CornerRadius::same(6);
        }
        ctx.set_visuals_of(theme, visuals);
        ctx.style_mut_of(theme, |style| {
            style.spacing.button_padding = vec2(12.0, 6.0);
            style.spacing.slider_width = 150.0;
            for (kind, size) in [(TextStyle::Body, 14.0), (TextStyle::Button, 14.0), (TextStyle::Small, 12.0)] {
                style.text_styles.insert(kind, FontId::proportional(size));
            }
        });
    }
}
