#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod config;
mod overlay;
mod palette;
mod sensors;
mod settings;
mod system;
mod update;

use std::{thread, time::Duration};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, w};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match arguments.first().map(String::as_str) {
        Some("--settings") => settings::run(),
        Some("--autostart-on") => return exit_with(autostart::enable()),
        Some("--autostart-off") => return exit_with(autostart::disable()),
        Some("--quit") => {
            return exit_with(if overlay::close_running(Duration::from_secs(8)) {
                Ok(())
            } else {
                Err("Taskbar Sensors sigue abierto".into())
            });
        }
        Some("--probe") => return probe(arguments.get(1)),
        Some("--replace") => {
            overlay::close_running(Duration::from_secs(8));
            show_overlay()
        }
        Some("--from-task") => show_overlay(),
        _ => open(),
    };
    if let Err(error) = result {
        let text = HSTRING::from(error);
        unsafe { MessageBoxW(None, &text, w!("Taskbar Sensors"), MB_OK | MB_ICONERROR) };
        std::process::exit(1);
    }
}

/// Abrir el programa a mano: si la franja ya está, lleva a la configuración.
fn open() -> Result<(), String> {
    if claim("Local\\TaskbarSensors2.Overlay").is_none() {
        return if overlay::ask_for_settings() { Ok(()) } else { settings::run() };
    }
    // El nombre queda reservado por este proceso, así que se delega en otro antes de salir.
    if !system::is_elevated() && autostart::is_enabled() && autostart::start_now() {
        return Ok(());
    }
    run_overlay()
}

fn show_overlay() -> Result<(), String> {
    // Quien lanzó la tarea puede tardar un momento en soltar el nombre.
    for _ in 0..20 {
        if claim("Local\\TaskbarSensors2.Overlay").is_some() {
            return run_overlay();
        }
        thread::sleep(Duration::from_millis(150));
    }
    Ok(())
}

fn run_overlay() -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    overlay::run().map_err(|e| format!("No se pudo mostrar la franja: {}", e.message()))
}

/// Reserva un nombre hasta que termine el proceso. `None` si ya lo tiene otro.
pub fn claim(name: &str) -> Option<HANDLE> {
    unsafe {
        let handle = CreateMutexW(None, false, &HSTRING::from(name)).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
            return None;
        }
        Some(handle)
    }
}

fn exit_with(result: Result<(), String>) {
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

/// Diagnóstico: escribe una lectura en la consola o en un archivo.
fn probe(path: Option<&String>) {
    let reading = format!("{:#?}\n", sensors::Sensors::new().read());
    exit_with(match path {
        Some(path) => std::fs::write(path, reading).map_err(|e| e.to_string()),
        None => {
            print!("{reading}");
            Ok(())
        }
    });
}
