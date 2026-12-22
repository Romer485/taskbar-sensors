//! Utilidades de Windows compartidas.

use std::{
    ffi::{CStr, OsString},
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
};

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_FLAGS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, IsUserAnAdmin, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCSTR, PCWSTR};

/// Biblioteca cargada desde una ruta fija. Nunca se busca en la carpeta actual ni en PATH.
pub struct Library(HMODULE);

impl Library {
    pub fn system32(name: &str) -> windows::core::Result<Self> {
        Self::load(&HSTRING::from(name), LOAD_LIBRARY_SEARCH_SYSTEM32)
    }

    pub fn absolute(path: &Path) -> windows::core::Result<Self> {
        Self::load(&HSTRING::from(path), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
    }

    fn load(path: &HSTRING, flags: LOAD_LIBRARY_FLAGS) -> windows::core::Result<Self> {
        unsafe { LoadLibraryExW(path, None, flags) }.map(Self)
    }

    /// # Safety
    /// `F` debe ser el tipo de puntero a función exacto del símbolo, y no usarse tras soltar la biblioteca.
    pub unsafe fn function<F: Copy>(&self, name: &CStr) -> Result<F, String> {
        assert_eq!(size_of::<F>(), size_of::<usize>());
        let address = unsafe { GetProcAddress(self.0, PCSTR(name.as_ptr().cast())) }
            .ok_or_else(|| format!("Falta la función {}", name.to_string_lossy()))?;
        Ok(unsafe { std::mem::transmute_copy(&address) })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

pub fn is_elevated() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}

pub fn program_files() -> Option<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let path = PathBuf::from(OsString::from_wide(text.as_wide()));
        CoTaskMemFree(Some(text.0.cast()));
        Some(path)
    }
}

/// Herramienta de System32 por ruta completa y sin mostrar una consola.
pub fn system_command(name: &str) -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut buffer = [0u16; 260];
    let length = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    let mut command = Command::new(PathBuf::from(OsString::from_wide(&buffer[..length])).join(name));
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Abre este mismo programa con otros argumentos.
pub fn relaunch(argument: &str) -> std::io::Result<()> {
    Command::new(std::env::current_exe()?).arg(argument).spawn().map(drop)
}

/// Pide elevación. Devuelve falso si el usuario la cancela.
pub fn relaunch_elevated(argument: &str) -> bool {
    let Ok(path) = std::env::current_exe() else { return false };
    let (verb, path, argument) = (HSTRING::from("runas"), HSTRING::from(path.as_path()), HSTRING::from(argument));
    let result = unsafe { ShellExecuteW(None, &verb, &path, &argument, PCWSTR::null(), SW_SHOWNORMAL) };
    result.0 as usize > 32
}

/// Abre una página con los permisos normales del usuario: Explorer la entrega al navegador.
pub fn open_web(url: &str) {
    let _ = Command::new(r"C:\Windows\explorer.exe").arg(url).spawn();
}
