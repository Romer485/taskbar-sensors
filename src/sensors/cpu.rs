//! Elige cómo leer la temperatura según la marca de la CPU.

use std::arch::x86_64::__cpuid;

use super::{cpu_amd::AmdCpu, cpu_intel::IntelCpu};

pub enum Cpu {
    Intel(IntelCpu),
    Amd(AmdCpu),
}

impl Cpu {
    pub fn open() -> Result<Self, String> {
        match &vendor() {
            b"GenuineIntel" => IntelCpu::open().map(Self::Intel),
            b"AuthenticAMD" => AmdCpu::open().map(Self::Amd),
            _ => Err("Solo se lee la temperatura de CPU Intel y AMD".into()),
        }
    }

    pub fn temperature(&self) -> Result<u32, String> {
        match self {
            Self::Intel(cpu) => cpu.temperature(),
            Self::Amd(cpu) => cpu.temperature(),
        }
    }
}

fn vendor() -> [u8; 12] {
    let id = __cpuid(0);
    let mut name = [0; 12];
    for (bytes, part) in name.as_chunks_mut::<4>().0.iter_mut().zip([id.ebx, id.edx, id.ecx]) {
        *bytes = part.to_le_bytes();
    }
    name
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_vendor_in_order() {
        let vendor = super::vendor();
        assert!(matches!(&vendor, b"GenuineIntel" | b"AuthenticAMD"), "{}", vendor.escape_ascii());
    }
}
