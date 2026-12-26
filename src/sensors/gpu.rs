//! Elige cómo leer la GPU según la marca. Si hay una NVIDIA tiene preferencia: la AMD será la integrada del procesador.

use super::{gpu_amd::AmdGpu, gpu_nvidia::NvidiaGpu};

pub enum Gpu {
    Nvidia(NvidiaGpu),
    Amd(AmdGpu),
}

impl Gpu {
    pub fn open() -> Result<Self, String> {
        if let Some(gpu) = NvidiaGpu::open()? {
            return Ok(Self::Nvidia(gpu));
        }
        AmdGpu::open()?.map(Self::Amd).ok_or_else(|| "No se encontró una GPU NVIDIA o AMD".into())
    }

    pub fn temperature(&self) -> Result<u32, String> {
        match self {
            Self::Nvidia(gpu) => gpu.temperature(),
            Self::Amd(gpu) => gpu.temperature(),
        }
    }

    pub fn usage(&self) -> Option<u32> {
        match self {
            Self::Nvidia(gpu) => gpu.usage(),
            Self::Amd(gpu) => gpu.usage(),
        }
    }
}
