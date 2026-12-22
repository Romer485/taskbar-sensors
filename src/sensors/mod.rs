//! Lectura de sensores. Cada fuente falla por separado y nunca inventa valores.

mod cpu_intel;
mod gpu_nvidia;
mod load;
mod memory;

use std::time::{Duration, Instant};

use cpu_intel::IntelCpu;
use gpu_nvidia::NvidiaGpu;
use load::LoadMeter;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub cpu: Option<u32>,
    pub gpu: Option<u32>,
    pub ram: Option<u32>,
    pub cpu_usage: Option<u32>,
    pub gpu_usage: Option<u32>,
    pub disk: Option<u32>,
    pub cpu_error: Option<String>,
    pub gpu_error: Option<String>,
    pub load_error: Option<String>,
}

/// Fuente que se abre al primer uso y se reintenta cada cierto tiempo si falla.
struct Source<T> {
    device: Option<T>,
    retry_at: Option<Instant>,
    error: Option<String>,
}

impl<T> Source<T> {
    const RETRY: Duration = Duration::from_secs(15);

    fn new() -> Self {
        Self { device: None, retry_at: None, error: None }
    }

    fn read<R>(
        &mut self,
        open: impl FnOnce() -> Result<T, String>,
        read: impl FnOnce(&T) -> Result<R, String>,
    ) -> Option<R> {
        if self.device.is_none() {
            if self.retry_at.is_some_and(|at| Instant::now() < at) {
                return None;
            }
            match open() {
                Ok(device) => self.device = Some(device),
                Err(error) => return self.fail(error),
            }
        }
        match read(self.device.as_ref()?) {
            Ok(value) => {
                self.error = None;
                Some(value)
            }
            Err(error) => {
                self.device = None;
                self.fail(error)
            }
        }
    }

    fn fail<R>(&mut self, error: String) -> Option<R> {
        self.error = Some(error);
        self.retry_at = Some(Instant::now() + Self::RETRY);
        None
    }
}

pub struct Sensors {
    cpu: Source<IntelCpu>,
    gpu: Source<NvidiaGpu>,
    load: Source<LoadMeter>,
}

impl Sensors {
    pub fn new() -> Self {
        Self { cpu: Source::new(), gpu: Source::new(), load: Source::new() }
    }

    pub fn read(&mut self) -> Reading {
        let cpu = self.cpu.read(IntelCpu::open, IntelCpu::temperature);
        let gpu = self.gpu.read(NvidiaGpu::open, NvidiaGpu::temperature);
        let load = self.load.read(LoadMeter::open, LoadMeter::read).unwrap_or_default();
        Reading {
            cpu,
            gpu,
            ram: memory::used_percent(),
            cpu_usage: load.cpu,
            gpu_usage: self.gpu.device.as_ref().and_then(NvidiaGpu::usage),
            disk: load.disk,
            cpu_error: self.cpu.error.clone(),
            gpu_error: self.gpu.error.clone(),
            load_error: self.load.error.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_source_waits_before_retrying() {
        let mut source = Source::<()>::new();
        assert_eq!(source.read(|| Err("sin controlador".into()), |_| Ok(1)), None);
        assert_eq!(source.error.as_deref(), Some("sin controlador"));
        assert_eq!(source.read(|| panic!("no debe reintentar tan pronto"), |_| Ok(1)), None);
    }

    #[test]
    fn source_recovers_and_clears_error() {
        let mut source = Source::<()>::new();
        source.read(|| Err("fallo".into()), |_| Ok(1));
        source.retry_at = None;
        assert_eq!(source.read(|| Ok(()), |_| Ok(44)), Some(44));
        assert_eq!(source.error, None);
    }
}
