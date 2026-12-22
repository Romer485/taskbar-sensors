//! Inicio con Windows mediante una tarea programada, que arranca elevada sin pedir permiso cada vez.

use std::{env, fs, path::Path};

use crate::system;

const TASK: &str = "Taskbar Sensors";

pub fn is_enabled() -> bool {
    schtasks(&["/Query", "/TN", TASK]).is_ok()
}

/// Lanza la tarea, es decir, la franja elevada y sin aviso de UAC.
pub fn start_now() -> bool {
    schtasks(&["/Run", "/TN", TASK]).is_ok()
}

/// Una tarea elevada solo es segura si nadie sin permisos puede cambiar el programa que ejecuta.
pub fn is_available() -> bool {
    let installed = || Some(env::current_exe().ok()?.starts_with(system::program_files()?));
    installed().unwrap_or(false)
}

/// Necesita elevación.
pub fn enable() -> Result<(), String> {
    if !is_available() {
        return Err("El inicio con Windows solo está disponible en la versión instalada".into());
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let user = format!(
        "{}\\{}",
        env::var("USERDOMAIN").map_err(|e| e.to_string())?,
        env::var("USERNAME").map_err(|e| e.to_string())?
    );
    // Se escribe junto al programa: esa carpeta solo la modifican administradores.
    let file = exe.with_file_name("autostart.xml");
    let utf16: Vec<u8> =
        "\u{feff}".encode_utf16().chain(task_xml(&exe, &user).encode_utf16()).flat_map(u16::to_le_bytes).collect();
    fs::write(&file, utf16).map_err(|e| e.to_string())?;
    let result = schtasks(&["/Create", "/F", "/TN", TASK, "/XML", &file.to_string_lossy()]);
    let _ = fs::remove_file(&file);
    result
}

/// Necesita elevación.
pub fn disable() -> Result<(), String> {
    if is_enabled() { schtasks(&["/Delete", "/F", "/TN", TASK]) } else { Ok(()) }
}

fn schtasks(arguments: &[&str]) -> Result<(), String> {
    let output = system::system_command("schtasks.exe").args(arguments).output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("Windows no aceptó la tarea de inicio (código {})", output.status.code().unwrap_or(-1)))
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn task_xml(exe: &Path, user: &str) -> String {
    let (exe, user) = (escape(&exe.to_string_lossy()), escape(user));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Muestra la temperatura y la memoria en la barra de tareas.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--from-task</Arguments></Exec></Actions>
</Task>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_runs_elevated_and_on_battery() {
        let xml = task_xml(Path::new(r"C:\Program Files\R&D\app.exe"), r"PC\Ana");
        assert!(xml.contains("HighestAvailable"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false<"));
        assert!(xml.contains(r"C:\Program Files\R&amp;D\app.exe"));
    }

    #[test]
    fn refuses_to_elevate_a_replaceable_program() {
        assert!(!is_available());
        assert!(enable().is_err());
    }
}
