//! Temperatura del paquete en CPU Intel, leyendo registros a través de PawnIO.
//!
//! PawnIO solo ejecuta módulos firmados. `IntelMSR.bin` limita los registros accesibles y aquí solo se leen dos.

use std::{ffi::c_char, fs, path::PathBuf, ptr::null_mut};

use windows::Win32::Foundation::HANDLE;
use windows::core::HRESULT;

use crate::system::{self, Library};

type Open = unsafe extern "system" fn(*mut HANDLE) -> HRESULT;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> HRESULT;
type Execute =
    unsafe extern "system" fn(HANDLE, *const c_char, *const u64, usize, *mut u64, usize, *mut usize) -> HRESULT;
type Close = unsafe extern "system" fn(HANDLE) -> HRESULT;

const TEMPERATURE_TARGET: u64 = 0x1A2;
const PACKAGE_THERM_STATUS: u64 = 0x1B1;

pub struct IntelCpu {
    handle: HANDLE,
    execute: Execute,
    close: Close,
    tj_max: u32,
    _library: Library,
}

impl IntelCpu {
    pub fn open() -> Result<Self, String> {
        if !is_intel() {
            return Err("Esta versión solo lee la temperatura de CPU Intel".into());
        }
        if !system::is_elevated() {
            return Err("Hacen falta permisos de administrador".into());
        }
        let library = system::program_files()
            .ok_or_else(|| "No se encontró Archivos de programa".to_string())
            .and_then(|dir| {
                Library::absolute(&dir.join(r"PawnIO\PawnIOLib.dll"))
                    .map_err(|_| "Falta el controlador PawnIO (pawnio.eu)".to_string())
            })?;
        let module = fs::read(module_path()).map_err(|e| format!("Falta IntelMSR.bin: {e}"))?;
        // SAFETY: firmas tomadas de PawnIOLib.h; la biblioteca vive tanto como los punteros.
        unsafe {
            let open: Open = library.function(c"pawnio_open")?;
            let load: Load = library.function(c"pawnio_load")?;
            let execute: Execute = library.function(c"pawnio_execute")?;
            let close: Close = library.function(c"pawnio_close")?;
            let mut handle = HANDLE(null_mut());
            open(&mut handle).ok().map_err(|e| format!("PawnIO no se abrió: {}", e.message()))?;
            let mut cpu = Self { handle, execute, close, tj_max: 100, _library: library };
            load(cpu.handle, module.as_ptr(), module.len())
                .ok()
                .map_err(|e| format!("PawnIO rechazó el módulo: {}", e.message()))?;
            cpu.tj_max = tj_max(cpu.read_msr(TEMPERATURE_TARGET)?);
            Ok(cpu)
        }
    }

    pub fn temperature(&self) -> Result<u32, String> {
        package_temperature(self.read_msr(PACKAGE_THERM_STATUS)?, self.tj_max)
            .ok_or_else(|| "La CPU no informó una temperatura válida".into())
    }

    fn read_msr(&self, register: u64) -> Result<u64, String> {
        let (mut value, mut returned) = (0u64, 0usize);
        unsafe { (self.execute)(self.handle, c"ioctl_read_msr".as_ptr(), &register, 1, &mut value, 1, &mut returned) }
            .ok()
            .map_err(|e| format!("No se pudo leer la CPU: {}", e.message()))?;
        if returned == 1 { Ok(value) } else { Err("La CPU devolvió una lectura vacía".into()) }
    }
}

impl Drop for IntelCpu {
    fn drop(&mut self) {
        let _ = unsafe { (self.close)(self.handle) };
    }
}

fn is_intel() -> bool {
    let id = std::arch::x86_64::__cpuid(0);
    (id.ebx, id.edx, id.ecx)
        == (u32::from_le_bytes(*b"Genu"), u32::from_le_bytes(*b"ineI"), u32::from_le_bytes(*b"ntel"))
}

fn module_path() -> PathBuf {
    if cfg!(debug_assertions) {
        return PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), r"\assets\IntelMSR.bin"));
    }
    std::env::current_exe().unwrap_or_default().with_file_name("IntelMSR.bin")
}

fn tj_max(target: u64) -> u32 {
    match (target >> 16) as u32 & 0xFF {
        value @ 60..=130 => value,
        _ => 100,
    }
}

/// El registro informa cuántos grados faltan para el máximo de la CPU.
fn package_temperature(status: u64, tj_max: u32) -> Option<u32> {
    const VALID: u64 = 1 << 31;
    if status & VALID == 0 {
        return None;
    }
    tj_max.checked_sub((status >> 16) as u32 & 0x7F)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_package_temperature() {
        assert_eq!(package_temperature(1 << 31 | 56 << 16, 100), Some(44));
    }

    #[test]
    fn rejects_invalid_reading() {
        assert_eq!(package_temperature(56 << 16, 100), None);
        assert_eq!(package_temperature(1 << 31 | 120 << 16, 100), None);
    }

    #[test]
    fn reads_tj_max_or_uses_common_value() {
        assert_eq!(tj_max(105 << 16), 105);
        assert_eq!(tj_max(0), 100);
    }
}
