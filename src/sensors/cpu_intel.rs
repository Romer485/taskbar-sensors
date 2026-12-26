//! Temperatura del paquete en CPU Intel. `IntelMSR.bin` limita los registros accesibles y aquí solo se leen dos.

use super::pawnio::Module;

const TEMPERATURE_TARGET: u64 = 0x1A2;
const PACKAGE_THERM_STATUS: u64 = 0x1B1;

pub struct IntelCpu {
    module: Module,
    tj_max: u32,
}

impl IntelCpu {
    pub fn open() -> Result<Self, String> {
        let module = Module::open("IntelMSR.bin")?;
        let tj_max = tj_max(module.read(c"ioctl_read_msr", TEMPERATURE_TARGET)?);
        Ok(Self { module, tj_max })
    }

    pub fn temperature(&self) -> Result<u32, String> {
        package_temperature(self.module.read(c"ioctl_read_msr", PACKAGE_THERM_STATUS)?, self.tj_max)
            .ok_or_else(|| "La CPU no informó una temperatura válida".into())
    }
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
