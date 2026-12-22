//! Versiones nuevas publicadas en GitHub. Solo se instala lo que esté firmado para esa versión exacta.

use std::{fs, io::Write, os::windows::fs::OpenOptionsExt, process::Command, time::Duration};

use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub const REPOSITORY: &str = "https://github.com/Romer485/taskbar-sensors";
const LATEST: &str = "https://api.github.com/repos/Romer485/taskbar-sensors/releases/latest";
const DOWNLOADS: &str = "https://github.com/Romer485/taskbar-sensors/releases/download/";
const INSTALLER: &str = "TaskbarSensors-Setup-x64.exe";
const PUBLIC_KEY: &str = include_str!("../assets/update.pub");
const MAX_INSTALLER: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("la versión de Cargo.toml es válida")
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix('v').unwrap_or(text).split('.').map(|part| part.parse().ok());
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
}

/// Devuelve la última versión solo si es más nueva que esta.
pub fn check() -> Result<Option<Release>, String> {
    let latest: ApiRelease = match agent(15).get(LATEST).call() {
        Ok(mut response) => response.body_mut().read_json().map_err(offline)?,
        // Todavía no hay ninguna versión publicada.
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(error) => return Err(offline(error)),
    };
    let version = Version::parse(&latest.tag_name).ok_or("La versión publicada no se entiende")?;
    Ok((version > Version::current()).then_some(Release { version }))
}

/// Descarga, verifica y abre el instalador. Él mismo cierra y vuelve a abrir el programa.
pub fn install(release: &Release) -> Result<(), String> {
    let base = format!("{DOWNLOADS}v{}/{INSTALLER}", release.version);
    let agent = agent(300);
    let signature =
        agent.get(format!("{base}.minisig")).call().and_then(|mut r| r.body_mut().read_to_string()).map_err(offline)?;
    let installer = agent
        .get(&base)
        .call()
        .and_then(|mut r| r.body_mut().with_config().limit(MAX_INSTALLER).read_to_vec())
        .map_err(offline)?;
    verify(PUBLIC_KEY, &installer, &signature, release.version)?;

    let path = std::env::temp_dir().join(format!("TaskbarSensors-{}-{}.exe", release.version, std::process::id()));
    let failed = |e: std::io::Error| format!("No se pudo guardar el instalador: {e}");
    let mut file = fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(&path).map_err(failed)?;
    file.write_all(&installer).map_err(failed)?;
    drop(file);
    // Se bloquea la escritura y se comprueba lo que quedó en disco: nadie puede cambiarlo antes de ejecutarlo.
    const SHARE_READ: u32 = 1;
    let locked = fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&path).map_err(failed)?;
    if fs::read(&path).map_err(failed)? != installer {
        return Err("El instalador cambió en el disco y no se abrió".into());
    }
    let started = Command::new(&path).args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).spawn();
    drop(locked);
    match started {
        Ok(_) => Ok(()),
        // ERROR_ELEVATION_REQUIRED: esta ventana no está elevada.
        Err(e) if e.raw_os_error() == Some(740) => {
            Err("Abre la configuración desde la franja para poder actualizar".into())
        }
        Err(e) => Err(format!("No se pudo abrir el instalador: {e}")),
    }
}

fn verify(key: &str, data: &[u8], signature: &str, version: Version) -> Result<(), String> {
    const REJECTED: &str = "La firma de la actualización no es válida. No se instaló nada";
    let key = PublicKey::decode(key).map_err(|_| REJECTED)?;
    let signature = Signature::decode(signature).map_err(|_| REJECTED)?;
    key.verify(data, &signature, false).map_err(|_| REJECTED)?;
    // El comentario también va firmado: impide ofrecer un instalador antiguo como si fuera nuevo.
    if signature.trusted_comment() != format!("taskbar-sensors {version}") {
        return Err(REJECTED.into());
    }
    Ok(())
}

fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(seconds)))
        .https_only(true)
        .user_agent("taskbar-sensors")
        .tls_config(
            TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build(),
        )
        .build()
        .into()
}

fn offline(error: ureq::Error) -> String {
    format!("No se pudo consultar GitHub: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("v2.10.0") > v("2.9.9"));
        assert_eq!(v("v2.0.0").to_string(), "2.0.0");
        for bad in ["", "2.0", "2.0.0.1", "v2.0.0-beta"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    const KEY: &str = include_str!("../tests/data/test.pub");
    const DATA: &[u8] = include_bytes!("../tests/data/sample.txt");
    const SIGNATURE: &str = include_str!("../tests/data/sample.txt.minisig");

    #[test]
    fn accepts_only_the_signed_file_and_version() {
        assert_eq!(verify(KEY, DATA, SIGNATURE, Version(9, 8, 7)), Ok(()));
        assert!(verify(KEY, b"otro contenido", SIGNATURE, Version(9, 8, 7)).is_err());
        assert!(verify(KEY, DATA, SIGNATURE, Version(9, 8, 8)).is_err());
        assert!(verify(PUBLIC_KEY, DATA, SIGNATURE, Version(9, 8, 7)).is_err());
    }

    #[test]
    fn shipped_key_is_readable() {
        assert!(PublicKey::decode(PUBLIC_KEY).is_ok());
    }
}
