//! Temperatura de CPU AMD Ryzen (familias 17h a 1Ah), con el mismo cálculo que el controlador k10temp de Linux.

use std::arch::x86_64::__cpuid;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::core::w;

use super::pawnio::Module;

/// Registro SMN con la temperatura de control.
const REPORTED_TEMPERATURE: u64 = 0x0005_9800;

pub struct AmdCpu {
    module: Module,
    bus: PciLock,
    offset: u32,
}

impl AmdCpu {
    pub fn open() -> Result<Self, String> {
        if !matches!(family(__cpuid(1).eax), 0x17..=0x1A) {
            return Err("De AMD solo se lee la temperatura de los Ryzen y posteriores".into());
        }
        Ok(Self { module: Module::open("AMDFamily17.bin")?, bus: PciLock::open()?, offset: offset(&brand()) })
    }

    pub fn temperature(&self) -> Result<u32, String> {
        let register = self.bus.hold(|| self.module.read(c"ioctl_read_smn", REPORTED_TEMPERATURE))??;
        temperature(register as u32, self.offset).ok_or_else(|| "La CPU no informó una temperatura válida".into())
    }
}

/// Turno compartido con otros monitores (HWiNFO, LibreHardwareMonitor…): la lectura usa dos pasos en el bus PCI
/// y no debe mezclarse con la de otro programa.
struct PciLock(HANDLE);

impl PciLock {
    fn open() -> Result<Self, String> {
        unsafe { CreateMutexW(None, false, w!(r"Global\Access_PCI")) }
            .map(Self)
            .map_err(|e| format!("No se pudo coordinar la lectura con otros programas: {}", e.message()))
    }

    fn hold<R>(&self, action: impl FnOnce() -> R) -> Result<R, String> {
        match unsafe { WaitForSingleObject(self.0, 500) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => {
                let result = action();
                let _ = unsafe { ReleaseMutex(self.0) };
                Ok(result)
            }
            _ => Err("Otro programa está leyendo la CPU".into()),
        }
    }
}

impl Drop for PciLock {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn family(signature: u32) -> u32 {
    match signature >> 8 & 0xF {
        0xF => 0xF + (signature >> 20 & 0xFF),
        base => base,
    }
}

/// Nombre comercial, por ejemplo «AMD Ryzen 5 5600X 6-Core Processor».
fn brand() -> String {
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return String::new();
    }
    let bytes: Vec<u8> = (0x8000_0002..=0x8000_0004)
        .map(__cpuid)
        .flat_map(|part| [part.eax, part.ebx, part.ecx, part.edx])
        .flat_map(u32::to_le_bytes)
        .take_while(|&byte| byte != 0)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_string()
}

/// Grados que algunos modelos antiguos suman a la temperatura real para adelantar los ventiladores.
fn offset(brand: &str) -> u32 {
    const OFFSETS: [(&str, u32); 6] = [
        ("Ryzen 5 1600X", 20),
        ("Ryzen 7 1700X", 20),
        ("Ryzen 7 1800X", 20),
        ("Ryzen 7 2700X", 10),
        ("Ryzen Threadripper 19", 27),
        ("Ryzen Threadripper 29", 27),
    ];
    OFFSETS.iter().find(|(name, _)| brand.contains(name)).map_or(0, |(_, offset)| *offset)
}

/// Los 11 bits altos van en pasos de 0,125 °C. Dos indicadores avisan de que la escala empieza en −49 °C.
fn temperature(register: u32, offset: u32) -> Option<u32> {
    const RANGE: u32 = 1 << 19;
    const TJ_SELECT: u32 = 0b11 << 16;
    let raw = register >> 21;
    if raw == 0 {
        return None;
    }
    let shifted = register & RANGE != 0 || register & TJ_SELECT == TJ_SELECT;
    let degrees = f64::from(raw) / 8.0 - if shifted { 49.0 } else { 0.0 } - f64::from(offset);
    (0.0..=125.0).contains(&degrees).then(|| degrees.round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_both_scales() {
        assert_eq!(temperature((45 * 8) << 21, 0), Some(45));
        assert_eq!(temperature(((45 + 49) * 8) << 21 | 1 << 19, 0), Some(45));
        assert_eq!(temperature(((45 + 49) * 8) << 21 | 0b11 << 16, 0), Some(45));
        assert_eq!(temperature((45 * 8) << 21 | 0b01 << 16, 0), Some(45));
    }

    #[test]
    fn rejects_impossible_readings() {
        assert_eq!(temperature(0, 0), None);
        assert_eq!(temperature(u32::MAX, 0), None);
        assert_eq!(temperature((20 * 8) << 21 | 1 << 19, 0), None);
    }

    #[test]
    fn removes_the_offset_of_old_models() {
        assert_eq!(offset("AMD Ryzen 7 2700X Eight-Core Processor"), 10);
        assert_eq!(offset("AMD Ryzen 7 2700 Eight-Core Processor"), 0);
        assert_eq!(offset("AMD Ryzen 5 5600X 6-Core Processor"), 0);
        assert_eq!(temperature((55 * 8) << 21, 10), Some(45));
    }

    #[test]
    fn recognises_ryzen_families() {
        assert_eq!(family(0x0080_0F11), 0x17); // Ryzen 1000
        assert_eq!(family(0x00A2_0F12), 0x19); // Ryzen 5000
        assert_eq!(family(0x00B4_0F40), 0x1A); // Ryzen 9000
        assert_eq!(family(0x0060_0F20), 0x15); // FX
    }

    #[test]
    fn reads_the_brand_and_takes_turns() {
        assert!(!brand().is_empty());
        assert_eq!(PciLock::open().unwrap().hold(|| 7), Ok(7));
    }
}
