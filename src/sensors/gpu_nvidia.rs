//! Temperatura y uso de GPU NVIDIA mediante NVML, incluida en su controlador. No necesita elevación.

use std::{ffi::c_void, ptr::null_mut};

use crate::system::Library;

type Device = *mut c_void;
type Init = unsafe extern "C" fn() -> i32;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Temperature = unsafe extern "C" fn(Device, i32, *mut u32) -> i32;
type Utilization = unsafe extern "C" fn(Device, *mut Rates) -> i32;

/// `nvmlUtilization_t`
#[repr(C)]
#[derive(Default)]
struct Rates {
    gpu: u32,
    memory: u32,
}

const CORE: i32 = 0;

pub struct NvidiaGpu {
    devices: Vec<Device>,
    temperature: Temperature,
    utilization: Utilization,
    shutdown: Init,
    _library: Library,
}

impl NvidiaGpu {
    /// `None` si el equipo no tiene una GPU NVIDIA en uso.
    pub fn open() -> Result<Option<Self>, String> {
        /// Quedan restos del controlador, pero no hay ninguna tarjeta que lo use.
        const DRIVER_NOT_LOADED: i32 = 9;
        let Ok(library) = Library::system32("nvml.dll") else { return Ok(None) };
        // SAFETY: firmas tomadas de nvml.h; la biblioteca vive tanto como los punteros.
        unsafe {
            let init: Init = library.function(c"nvmlInit_v2")?;
            let shutdown: Init = library.function(c"nvmlShutdown")?;
            let count: Count = library.function(c"nvmlDeviceGetCount_v2")?;
            let by_index: ByIndex = library.function(c"nvmlDeviceGetHandleByIndex_v2")?;
            let temperature: Temperature = library.function(c"nvmlDeviceGetTemperature")?;
            let utilization: Utilization = library.function(c"nvmlDeviceGetUtilizationRates")?;
            match init() {
                DRIVER_NOT_LOADED => return Ok(None),
                code => check(code)?,
            }
            // A partir de aquí Drop se encarga de cerrar NVML.
            let mut gpu = Self { devices: Vec::new(), temperature, utilization, shutdown, _library: library };
            let mut total = 0;
            check(count(&mut total))?;
            for index in 0..total {
                let mut device = null_mut();
                if by_index(index, &mut device) == 0 {
                    gpu.devices.push(device);
                }
            }
            Ok((!gpu.devices.is_empty()).then_some(gpu))
        }
    }

    /// Con varias GPU, la más caliente.
    pub fn temperature(&self) -> Result<u32, String> {
        let mut hottest = None;
        let mut last = 0;
        for &device in &self.devices {
            let mut value = 0;
            last = unsafe { (self.temperature)(device, CORE, &mut value) };
            if last == 0 && value <= 150 {
                hottest = hottest.max(Some(value));
            }
        }
        hottest.ok_or_else(|| format!("La GPU no informó su temperatura (NVML {last})"))
    }

    /// Con varias GPU, la más ocupada. Algunas antiguas no lo informan.
    pub fn usage(&self) -> Option<u32> {
        let read = |&device: &Device| {
            let mut rates = Rates::default();
            (unsafe { (self.utilization)(device, &mut rates) } == 0).then_some(rates.gpu.min(100))
        };
        self.devices.iter().filter_map(read).max()
    }
}

impl Drop for NvidiaGpu {
    fn drop(&mut self) {
        unsafe { (self.shutdown)() };
    }
}

fn check(code: i32) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(format!("El controlador NVIDIA no respondió (NVML {code})")) }
}
