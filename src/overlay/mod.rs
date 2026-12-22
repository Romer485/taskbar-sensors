//! Ventana de la franja: vive sobre la barra de tareas, sin inyectarse en Explorer.

mod layout;
mod render;

pub use render::{Metric, metrics};

use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::config::{Config, Theme};
use crate::palette::{Palette, luminance, use_light_text};
use crate::sensors::{Reading, Sensors};
use crate::{system, update};
use layout::{Anchor, Area};
use render::{Renderer, Scene};

pub const CLASS: PCWSTR = w!("TaskbarSensorsOverlay");

const TICK: usize = 1;
const MSG_READING: u32 = WM_APP + 1;
const MSG_REPOSITION: u32 = WM_APP + 2;
const MSG_UPDATE: u32 = WM_APP + 3;
const MSG_OPEN_SETTINGS: u32 = WM_APP + 4;

const CMD_SETTINGS: usize = 1;
const CMD_LOCK: usize = 2;
const CMD_NEAR_TRAY: usize = 3;
const CMD_UPDATE: usize = 4;
const CMD_ELEVATE: usize = 5;
const CMD_EXIT: usize = 6;
const CMD_THEME: usize = 100;

static WINDOW: OnceLock<isize> = OnceLock::new();

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

struct Drag {
    /// Distancia del cursor al inicio de la franja.
    grab: i32,
}

struct App {
    window: HWND,
    config: Config,
    config_stamp: Option<SystemTime>,
    renderer: Renderer,
    reading: Reading,
    shared: Arc<Mutex<Reading>>,
    drawn: Option<(Scene, (i32, i32))>,
    area: Area,
    bar: Area,
    dpi_scale: f32,
    light_text: bool,
    visible: bool,
    drag: Option<Drag>,
    update: Arc<Mutex<Option<update::Release>>>,
}

/// Muestra la franja hasta que se cierre.
pub fn run() -> Result<()> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        if RegisterClassExW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            CLASS,
            w!("Taskbar Sensors"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        let _ = WINDOW.set(window.0 as isize);
        // La franja suele estar elevada y el menú Inicio no. Solo se deja pasar este mensaje, que es inofensivo.
        ChangeWindowMessageFilterEx(window, MSG_OPEN_SETTINGS, MSGFLT_ALLOW, None)?;

        let shared = Arc::new(Mutex::new(Reading::default()));
        let update = Arc::new(Mutex::new(None));
        let app = App {
            window,
            config: Config::load(),
            config_stamp: Config::modified(),
            renderer: Renderer::new()?,
            reading: Reading::default(),
            shared: shared.clone(),
            drawn: None,
            area: Area::default(),
            bar: Area::default(),
            dpi_scale: 1.0,
            light_text: true,
            visible: false,
            drag: None,
            update: update.clone(),
        };
        APP.with_borrow_mut(|slot| *slot = Some(app));

        let stop = Arc::new(AtomicBool::new(false));
        let sensors = spawn_sensors(shared, stop.clone());
        spawn_update_checks(update);

        // Avisos de Windows para reaccionar al instante, sin consultar sin parar.
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(shell_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        SetTimer(Some(window), TICK, 500, None);
        with_app(App::refresh);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
        stop.store(true, Ordering::Relaxed);
        sensors.thread().unpark();
        // Espera a que se cierren el controlador y NVML.
        let _ = sensors.join();
        APP.with_borrow_mut(|slot| *slot = None);
        Ok(())
    }
}

fn spawn_sensors(shared: Arc<Mutex<Reading>>, stop: Arc<AtomicBool>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut sensors = Sensors::new();
        while !stop.load(Ordering::Relaxed) {
            *shared.lock().unwrap() = sensors.read();
            post(MSG_READING);
            thread::park_timeout(Duration::from_secs(1));
        }
    })
}

fn spawn_update_checks(found: Arc<Mutex<Option<update::Release>>>) {
    thread::spawn(move || {
        // Deja terminar de arrancar a Windows y a la red.
        thread::sleep(Duration::from_secs(30));
        loop {
            if Config::load().check_updates
                && let Ok(release) = update::check()
            {
                *found.lock().unwrap() = release;
                post(MSG_UPDATE);
            }
            thread::sleep(Duration::from_secs(12 * 60 * 60));
        }
    });
}

fn post(message: u32) {
    if let Some(&window) = WINDOW.get() {
        let _ = unsafe { PostMessageW(Some(HWND(window as _)), message, WPARAM(0), LPARAM(0)) };
    }
}

unsafe extern "system" fn shell_changed(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    post(MSG_REPOSITION);
}

/// Ejecuta con la aplicación, salvo que ya esté en uso por una llamada anidada de Windows.
fn with_app<R>(action: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|slot| slot.try_borrow_mut().ok()?.as_mut().map(action))
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => {
            with_app(App::tick);
        }
        MSG_READING => {
            with_app(|app| {
                app.reading = app.shared.lock().unwrap().clone();
                app.refresh();
            });
        }
        MSG_REPOSITION | MSG_UPDATE | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            with_app(App::refresh);
        }
        WM_LBUTTONDOWN => {
            with_app(App::start_drag);
        }
        WM_MOUSEMOVE => {
            with_app(App::continue_drag);
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            // Soltar la captura vuelve a entrar aquí, así que se hace fuera del préstamo.
            if with_app(App::end_drag) == Some(true) {
                let _ = unsafe { ReleaseCapture() };
            }
        }
        WM_LBUTTONDBLCLK | MSG_OPEN_SETTINGS => open_settings(),
        WM_RBUTTONUP => show_menu(window),
        WM_SETCURSOR => {
            let movable = with_app(|app| !app.config.locked).unwrap_or(false);
            unsafe {
                if let Ok(cursor) = LoadCursorW(None, if movable { IDC_SIZEALL } else { IDC_ARROW }) {
                    SetCursor(Some(cursor));
                }
            }
            return LRESULT(1);
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

impl App {
    fn tick(&mut self) {
        let stamp = Config::modified();
        if stamp != self.config_stamp && self.drag.is_none() {
            self.config_stamp = stamp;
            self.config = Config::load();
        }
        self.refresh();
    }

    fn save(&mut self) {
        if self.config.save().is_ok() {
            self.config_stamp = Config::modified();
        }
        self.refresh();
    }

    fn refresh(&mut self) {
        let shown = self.try_refresh().unwrap_or_else(|error| {
            if cfg!(debug_assertions) {
                eprintln!("no se pudo mostrar la franja: {error}");
            }
            false
        });
        if !shown {
            self.hide();
        }
    }

    fn hide(&mut self) {
        if self.visible {
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            self.visible = false;
        }
    }

    /// Devuelve falso cuando la franja no debe verse.
    fn try_refresh(&mut self) -> Result<bool> {
        let Some(taskbar) = Taskbar::find() else { return Ok(false) };
        if taskbar.is_hidden() || taskbar.is_covered(self.window) {
            return Ok(false);
        }
        self.bar = taskbar.area;
        self.dpi_scale = taskbar.scale;

        if self.visible && self.drag.is_none() {
            let background = render::sample_background(self.area).map(luminance);
            self.light_text = use_light_text(self.config.text_tone, background, self.light_text);
        } else {
            self.light_text = use_light_text(self.config.text_tone, None, self.light_text);
        }

        let vertical = self.bar.is_vertical();
        let scene = Scene {
            metrics: render::metrics(&self.reading, &self.config),
            theme: self.config.theme,
            palette: Palette::new(self.light_text, self.config.accent),
            scale: self.dpi_scale * self.config.scale,
            thickness: if vertical { self.bar.width() } else { self.bar.height() },
            vertical,
            update_dot: self.update.lock().unwrap().is_some(),
        };
        let redraw = self.drawn.as_ref().is_none_or(|(previous, _)| *previous != scene);
        if redraw {
            let size = self.renderer.draw(&scene)?;
            self.drawn = Some((scene, size));
        }
        let size = self.drawn.as_ref().map_or((0, 0), |(_, size)| *size);
        let anchor = if self.config.near_tray {
            Anchor::NearTray
        } else {
            Anchor::Offset((self.config.offset as f32 * self.dpi_scale).round() as i32)
        };
        let (x, y) = layout::place(self.bar, taskbar.tray, size, anchor, self.dpi_scale);
        let area = Area { left: x, top: y, right: x + size.0, bottom: y + size.1 };
        if redraw || area != self.area || !self.visible {
            self.renderer.present(self.window, (x, y))?;
            self.area = area;
        }
        unsafe {
            // La barra se pone delante al usarla; esto devuelve la franja a su sitio sin robar el foco.
            SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            )?;
        }
        self.visible = true;
        Ok(true)
    }

    fn cursor_along_bar(&self) -> i32 {
        let mut point = POINT::default();
        let _ = unsafe { GetCursorPos(&mut point) };
        if self.bar.is_vertical() { point.y - self.bar.top } else { point.x - self.bar.left }
    }

    fn start_along_bar(&self) -> i32 {
        if self.bar.is_vertical() { self.area.top - self.bar.top } else { self.area.left - self.bar.left }
    }

    fn start_drag(&mut self) {
        if !self.config.locked {
            unsafe { SetCapture(self.window) };
            self.drag = Some(Drag { grab: self.cursor_along_bar() - self.start_along_bar() });
        }
    }

    fn continue_drag(&mut self) {
        let Some(drag) = &self.drag else { return };
        let start = self.cursor_along_bar() - drag.grab;
        let offset = (start as f32 / self.dpi_scale).round().max(0.0) as i32;
        // Un clic sin mover no debe soltarla de la bandeja.
        if (start - self.start_along_bar()).abs() > 2 || !self.config.near_tray {
            self.config.near_tray = false;
            self.config.offset = offset;
            self.refresh();
        }
    }

    fn end_drag(&mut self) -> bool {
        if self.drag.take().is_none() {
            return false;
        }
        if !self.config.near_tray {
            self.config.offset = (self.start_along_bar() as f32 / self.dpi_scale).round() as i32;
        }
        self.save();
        true
    }
}

struct Taskbar {
    window: HWND,
    area: Area,
    tray: Option<Area>,
    screen: Area,
    scale: f32,
}

impl Taskbar {
    fn find() -> Option<Self> {
        unsafe {
            let window = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
            let area = window_area(window)?;
            let tray = FindWindowExW(Some(window), None, w!("TrayNotifyWnd"), None)
                .ok()
                .filter(|tray| IsWindowVisible(*tray).as_bool())
                .and_then(window_area);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY), &mut info).as_bool() {
                return None;
            }
            let scale = GetDpiForWindow(window).max(96) as f32 / 96.0;
            Some(Self { window, area, tray, screen: info.rcMonitor.into(), scale })
        }
    }

    /// Ocultación automática: la barra sale de la pantalla y deja un borde de un par de píxeles.
    fn is_hidden(&self) -> bool {
        let (width, height) = self.area.visible_in(&self.screen);
        !unsafe { IsWindowVisible(self.window) }.as_bool()
            || width < self.area.width() / 2
            || height < self.area.height() / 2
    }

    /// Hay un juego o un video a pantalla completa.
    fn is_covered(&self, own: HWND) -> bool {
        let front = unsafe { GetForegroundWindow() };
        if front.is_invalid() || front == own || front == self.window {
            return false;
        }
        let mut buffer = [0u16; 64];
        let length = unsafe { GetClassNameW(front, &mut buffer) } as usize;
        let class = String::from_utf16_lossy(&buffer[..length]);
        // El escritorio y las vistas de Windows también ocupan toda la pantalla.
        let shell = [
            "Progman",
            "WorkerW",
            "MultitaskingViewFrame",
            "XamlExplorerHostIslandWindow",
            "Windows.UI.Core.CoreWindow",
        ];
        !shell.contains(&class.as_str()) && window_area(front).is_some_and(|area| area.contains(&self.screen))
    }
}

impl From<RECT> for Area {
    fn from(r: RECT) -> Self {
        Area { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    }
}

fn window_area(window: HWND) -> Option<Area> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some(rect.into())
}

fn open_settings() {
    let _ = system::relaunch("--settings");
}

fn show_menu(window: HWND) {
    let Some((config, release, bar_on_top)) = with_app(|app| {
        (app.config.clone(), app.update.lock().unwrap().clone(), app.bar.top <= 0 && !app.bar.is_vertical())
    }) else {
        return;
    };
    // El menú procesa mensajes mientras está abierto, así que no se retiene la aplicación.
    let Ok(command) = (unsafe { track_menu(window, &config, release.as_ref(), bar_on_top) }) else { return };
    match command {
        CMD_SETTINGS => open_settings(),
        CMD_UPDATE => drop(system::relaunch("--settings")),
        CMD_ELEVATE => {
            if system::relaunch_elevated("--replace") {
                let _ = unsafe { DestroyWindow(window) };
            }
        }
        CMD_EXIT => drop(unsafe { DestroyWindow(window) }),
        CMD_LOCK => drop(with_app(|app| {
            app.config.locked = !app.config.locked;
            app.save();
        })),
        CMD_NEAR_TRAY => drop(with_app(|app| {
            app.config.near_tray = true;
            app.config.locked = true;
            app.save();
        })),
        _ => {
            if let Some(&theme) = command.checked_sub(CMD_THEME).and_then(|index| Theme::ALL.get(index)) {
                with_app(|app| {
                    app.config.theme = theme;
                    app.save();
                });
            }
        }
    }
}

unsafe fn track_menu(
    window: HWND,
    config: &Config,
    release: Option<&update::Release>,
    bar_on_top: bool,
) -> Result<usize> {
    let checked = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    unsafe {
        let menu = CreatePopupMenu()?;
        let themes = CreatePopupMenu()?;
        for (index, theme) in Theme::ALL.into_iter().enumerate() {
            AppendMenuW(themes, checked(theme == config.theme), CMD_THEME + index, &HSTRING::from(theme.name()))?;
        }
        if let Some(release) = release {
            AppendMenuW(
                menu,
                MF_STRING,
                CMD_UPDATE,
                &HSTRING::from(format!("Actualizar a la versión {}", release.version)),
            )?;
            AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        }
        AppendMenuW(menu, MF_STRING, CMD_SETTINGS, w!("Configuración"))?;
        AppendMenuW(menu, MF_POPUP, themes.0 as usize, w!("Tema"))?;
        AppendMenuW(menu, checked(config.locked), CMD_LOCK, w!("Fijar posición"))?;
        AppendMenuW(menu, MF_STRING, CMD_NEAR_TRAY, w!("Colocar junto a la bandeja"))?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
        if !system::is_elevated() {
            AppendMenuW(menu, MF_STRING, CMD_ELEVATE, w!("Reiniciar como administrador"))?;
        }
        AppendMenuW(menu, MF_STRING, CMD_EXIT, w!("Salir"))?;
        SetMenuDefaultItem(menu, CMD_SETTINGS as u32, 0)?;

        let mut point = POINT::default();
        GetCursorPos(&mut point)?;
        // Sin esto el menú no se cierra al hacer clic fuera.
        let _ = SetForegroundWindow(window);
        let align = if bar_on_top { TPM_TOPALIGN } else { TPM_BOTTOMALIGN };
        let command = TrackPopupMenu(menu, align | TPM_RETURNCMD | TPM_NONOTIFY, point.x, point.y, None, window, None);
        // Destruye también el submenú.
        DestroyMenu(menu)?;
        Ok(command.0 as usize)
    }
}

/// Pide a la franja abierta que muestre la configuración, con sus mismos permisos.
pub fn ask_for_settings() -> bool {
    unsafe {
        let Ok(window) = FindWindowW(CLASS, None) else { return false };
        // Permite que la ventana nueva aparezca delante.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(Some(window), MSG_OPEN_SETTINGS, WPARAM(0), LPARAM(0)).is_ok()
    }
}

/// Pide a la franja y a la configuración abiertas que se cierren, y espera a que lo hagan.
pub fn close_running(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let open: Vec<HWND> =
            unsafe { [FindWindowW(CLASS, None), FindWindowW(None, &HSTRING::from(crate::settings::TITLE))] }
                .into_iter()
                .flatten()
                .collect();
        if open.is_empty() {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        for window in open {
            let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        thread::sleep(Duration::from_millis(150));
    }
}
