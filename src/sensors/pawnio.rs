//! Acceso a los módulos firmados de PawnIO, el controlador que permite leer la CPU.

use std::{
    ffi::{CStr, c_char},
    fs,
    path::PathBuf,
    ptr::null_mut,
};

use windows::Win32::Foundation::HANDLE;
use windows::core::HRESULT;

use crate::system::{self, Library};

type Open = unsafe extern "system" fn(*mut HANDLE) -> HRESULT;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> HRESULT;
type Execute =
    unsafe extern "system" fn(HANDLE, *const c_char, *const u64, usize, *mut u64, usize, *mut usize) -> HRESULT;
type Close = unsafe extern "system" fn(HANDLE) -> HRESULT;

pub struct Module {
    handle: HANDLE,
    execute: Execute,
    close: Close,
    _library: Library,
}

impl Module {
    /// Carga un módulo de los que acompañan al programa.
    pub fn open(name: &str) -> Result<Self, String> {
        if !system::is_elevated() {
            return Err("Hacen falta permisos de administrador".into());
        }
        let library = system::program_files()
            .ok_or_else(|| "No se encontró Archivos de programa".to_string())
            .and_then(|dir| {
                Library::absolute(&dir.join(r"PawnIO\PawnIOLib.dll"))
                    .map_err(|_| "Falta el controlador PawnIO (pawnio.eu)".to_string())
            })?;
        let blob = fs::read(path(name)).map_err(|e| format!("Falta {name}: {e}"))?;
        // SAFETY: firmas tomadas de PawnIOLib.h; la biblioteca vive tanto como los punteros.
        unsafe {
            let open: Open = library.function(c"pawnio_open")?;
            let load: Load = library.function(c"pawnio_load")?;
            let execute: Execute = library.function(c"pawnio_execute")?;
            let close: Close = library.function(c"pawnio_close")?;
            let mut handle = HANDLE(null_mut());
            open(&mut handle).ok().map_err(|e| format!("PawnIO no se abrió: {}", e.message()))?;
            // A partir de aquí Drop se encarga de cerrarlo.
            let module = Self { handle, execute, close, _library: library };
            load(module.handle, blob.as_ptr(), blob.len())
                .ok()
                .map_err(|e| format!("PawnIO rechazó el módulo: {}", e.message()))?;
            Ok(module)
        }
    }

    /// Lee un registro con la función indicada del módulo.
    pub fn read(&self, function: &CStr, register: u64) -> Result<u64, String> {
        let (mut value, mut returned) = (0u64, 0usize);
        unsafe { (self.execute)(self.handle, function.as_ptr(), &register, 1, &mut value, 1, &mut returned) }
            .ok()
            .map_err(|e| format!("No se pudo leer la CPU: {}", e.message()))?;
        if returned == 1 { Ok(value) } else { Err("La CPU devolvió una lectura vacía".into()) }
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        let _ = unsafe { (self.close)(self.handle) };
    }
}

fn path(name: &str) -> PathBuf {
    if cfg!(debug_assertions) {
        return PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), r"\assets")).join(name);
    }
    std::env::current_exe().unwrap_or_default().with_file_name(name)
}
