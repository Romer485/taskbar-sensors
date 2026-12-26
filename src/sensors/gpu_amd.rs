//! Temperatura y uso de GPU AMD Radeon mediante ADL, incluida en su controlador. No necesita elevación.
//!
//! Las RX Vega, 5000 y posteriores informan todo en una tabla de sensores (PMLog). Las RX 400 y 500 usan las
//! funciones anteriores, llamadas OverdriveN y Overdrive5.

use std::{
    ffi::{c_char, c_void},
    ptr::null_mut,
};

use crate::system::Library;

type Context = *mut c_void;
type Allocate = unsafe extern "system" fn(i32) -> *mut c_void;
type Create = unsafe extern "C" fn(Allocate, i32, *mut Context) -> i32;
type Destroy = unsafe extern "C" fn(Context) -> i32;
type Count = unsafe extern "C" fn(Context, *mut i32) -> i32;
type Info = unsafe extern "C" fn(Context, *mut AdapterInfo, i32) -> i32;
type AsicFamily = unsafe extern "C" fn(Context, i32, *mut i32, *mut i32) -> i32;
type Caps = unsafe extern "C" fn(Context, i32, *mut i32, *mut i32, *mut i32) -> i32;
type QueryLog = unsafe extern "C" fn(Context, i32, *mut SensorLog) -> i32;
type TemperatureN = unsafe extern "C" fn(Context, i32, i32, *mut i32) -> i32;
type Temperature5 = unsafe extern "C" fn(Context, i32, i32, *mut Temperature) -> i32;
type Activity5 = unsafe extern "C" fn(Context, i32, *mut Activity) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
struct AdapterInfo {
    size: i32,
    index: i32,
    udid: [c_char; 256],
    bus: i32,
    device: i32,
    function: i32,
    vendor: i32,
    name: [c_char; 256],
    display: [c_char; 256],
    present: i32,
    exist: i32,
    driver_path: [c_char; 256],
    driver_path_ext: [c_char; 256],
    pnp: [c_char; 256],
    os_display: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SensorValue {
    supported: i32,
    value: i32,
}

/// `ADLPMLogDataOutput`
#[repr(C)]
struct SensorLog {
    size: i32,
    sensors: [SensorValue; 256],
}

impl SensorLog {
    const EDGE_TEMPERATURE: usize = 8;
    const ACTIVITY: usize = 19;
    const GFX_TEMPERATURE: usize = 28;

    fn get(&self, sensor: usize) -> Option<i32> {
        let SensorValue { supported, value } = self.sensors[sensor];
        (supported != 0).then_some(value)
    }

    /// Las que no tienen sensor en el borde del chip informan el del núcleo gráfico.
    fn temperature(&self) -> Option<u32> {
        [Self::EDGE_TEMPERATURE, Self::GFX_TEMPERATURE].into_iter().find_map(|sensor| degrees(self.get(sensor)?))
    }
}

#[repr(C)]
#[derive(Default)]
struct Temperature {
    size: i32,
    millidegrees: i32,
}

/// `ADLPMActivity`
#[repr(C)]
#[derive(Default)]
struct Activity {
    size: i32,
    engine_clock: i32,
    memory_clock: i32,
    vddc: i32,
    percent: i32,
    rest: [i32; 5],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Adapter {
    index: i32,
    integrated: bool,
    /// Versión de Overdrive, o `None` si el controlador no la ofrece.
    overdrive: Option<i32>,
}

pub struct AmdGpu {
    context: Context,
    adapters: Vec<Adapter>,
    destroy: Destroy,
    query_log: Option<QueryLog>,
    temperature_n: Option<TemperatureN>,
    temperature_5: Option<Temperature5>,
    activity_5: Option<Activity5>,
    _library: Library,
}

impl AmdGpu {
    /// `None` si el equipo no tiene una GPU AMD en uso.
    pub fn open() -> Result<Option<Self>, String> {
        let Ok(library) = Library::system32("atiadlxx.dll") else { return Ok(None) };
        Self::with(library)
    }

    fn with(library: Library) -> Result<Option<Self>, String> {
        const ONLY_ENABLED: i32 = 1;
        // SAFETY: firmas y estructuras tomadas de adl_sdk.h; la biblioteca vive tanto como los punteros.
        unsafe {
            let create: Create = library.function(c"ADL2_Main_Control_Create")?;
            let destroy: Destroy = library.function(c"ADL2_Main_Control_Destroy")?;
            let count: Count = library.function(c"ADL2_Adapter_NumberOfAdapters_Get")?;
            let info: Info = library.function(c"ADL2_Adapter_AdapterInfo_Get")?;
            let family: Option<AsicFamily> = library.function(c"ADL2_Adapter_ASICFamilyType_Get").ok();
            let caps: Option<Caps> = library.function(c"ADL2_Overdrive_Caps").ok();
            let mut context = null_mut();
            check(create(allocate, ONLY_ENABLED, &mut context))?;
            // A partir de aquí Drop se encarga de cerrar ADL.
            let mut gpu = Self {
                context,
                adapters: Vec::new(),
                destroy,
                query_log: library.function(c"ADL2_New_QueryPMLogData_Get").ok(),
                temperature_n: library.function(c"ADL2_OverdriveN_Temperature_Get").ok(),
                temperature_5: library.function(c"ADL2_Overdrive5_Temperature_Get").ok(),
                activity_5: library.function(c"ADL2_Overdrive5_CurrentActivity_Get").ok(),
                _library: library,
            };
            let mut total = 0;
            check(count(context, &mut total))?;
            if total <= 0 {
                return Ok(None);
            }
            let mut infos = vec![std::mem::zeroed::<AdapterInfo>(); total as usize];
            check(info(context, infos.as_mut_ptr(), size_of_val(infos.as_slice()) as i32))?;
            let found = boards(&infos).into_iter().map(|index| Adapter {
                index,
                integrated: family.is_some_and(|family| {
                    let (mut types, mut valid) = (0, 0);
                    family(context, index, &mut types, &mut valid) == 0 && is_integrated(types, valid)
                }),
                overdrive: caps.and_then(|caps| {
                    let (mut supported, mut enabled, mut version) = (0, 0, 0);
                    let code = caps(context, index, &mut supported, &mut enabled, &mut version);
                    (code == 0 && supported != 0).then_some(version)
                }),
            });
            gpu.adapters = preferred(found.collect());
            Ok((!gpu.adapters.is_empty()).then_some(gpu))
        }
    }

    /// Con varias GPU, la más caliente.
    pub fn temperature(&self) -> Result<u32, String> {
        self.adapters
            .iter()
            .filter_map(|adapter| self.adapter_temperature(adapter))
            .max()
            .ok_or_else(|| "La GPU AMD no informó su temperatura".into())
    }

    /// Con varias GPU, la más ocupada.
    pub fn usage(&self) -> Option<u32> {
        self.adapters.iter().filter_map(|adapter| self.adapter_usage(adapter)).max()
    }

    fn adapter_temperature(&self, adapter: &Adapter) -> Option<u32> {
        const EDGE: i32 = 1;
        if let Some(value) = self.log(adapter).and_then(|log| log.temperature()) {
            return Some(value);
        }
        let modern = || {
            let mut value = 0;
            let read = self.temperature_n.filter(|_| adapter.overdrive.is_some_and(|version| version >= 7))?;
            (unsafe { read(self.context, adapter.index, EDGE, &mut value) } == 0).then_some(value)
        };
        let old = || {
            let mut value = Temperature { size: size_of::<Temperature>() as i32, ..Default::default() };
            (unsafe { self.temperature_5?(self.context, adapter.index, 0, &mut value) } == 0)
                .then_some(value.millidegrees)
        };
        let from_thousandths = |value: i32| degrees((value + 500).div_euclid(1000));
        modern().and_then(from_thousandths).or_else(|| old().and_then(from_thousandths))
    }

    fn adapter_usage(&self, adapter: &Adapter) -> Option<u32> {
        if let Some(value) = self.log(adapter).and_then(|log| log.get(SensorLog::ACTIVITY)) {
            return Some(percent(value));
        }
        let mut activity = Activity { size: size_of::<Activity>() as i32, ..Default::default() };
        (unsafe { self.activity_5?(self.context, adapter.index, &mut activity) } == 0)
            .then_some(percent(activity.percent))
    }

    /// Tabla de sensores de las tarjetas que la ofrecen.
    fn log(&self, adapter: &Adapter) -> Option<SensorLog> {
        let query = self.query_log.filter(|_| adapter.overdrive.is_none_or(|version| version >= 8))?;
        let mut log = SensorLog { size: 0, sensors: [SensorValue::default(); 256] };
        (unsafe { query(self.context, adapter.index, &mut log) } == 0).then_some(log)
    }
}

impl Drop for AmdGpu {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.context) };
    }
}

/// ADL exige una función para reservar memoria, aunque ninguna de las llamadas usadas aquí la entrega.
unsafe extern "system" fn allocate(size: i32) -> *mut c_void {
    unsafe extern "C" {
        fn malloc(size: usize) -> *mut c_void;
    }
    unsafe { malloc(size.max(0) as usize) }
}

/// Un índice por tarjeta AMD: ADL repite cada una por cada salida de vídeo.
fn boards(infos: &[AdapterInfo]) -> Vec<i32> {
    let mut seen = Vec::new();
    let mut indices = Vec::new();
    for info in infos {
        let place = (info.bus, info.device);
        if is_amd(&info.udid) && !seen.contains(&place) {
            seen.push(place);
            indices.push(info.index);
        }
    }
    indices
}

/// El campo del fabricante llega mal en Windows, así que se mira el identificador PCI.
fn is_amd(udid: &[c_char]) -> bool {
    let text: String = udid.iter().take_while(|&&c| c != 0).map(|&c| char::from(c as u8)).collect();
    text.to_ascii_uppercase().contains("VEN_1002")
}

fn is_integrated(types: i32, valid: i32) -> bool {
    const INTEGRATED: i32 = 1 << 1;
    const FUSION: i32 = 1 << 5;
    types & valid & (INTEGRATED | FUSION) != 0
}

/// Si hay una tarjeta dedicada, la integrada en el procesador no cuenta.
fn preferred(mut adapters: Vec<Adapter>) -> Vec<Adapter> {
    if adapters.iter().any(|adapter| !adapter.integrated) {
        adapters.retain(|adapter| !adapter.integrated);
    }
    adapters
}

fn degrees(value: i32) -> Option<u32> {
    (1..=150).contains(&value).then_some(value as u32)
}

fn percent(value: i32) -> u32 {
    value.clamp(0, 100) as u32
}

fn check(code: i32) -> Result<(), String> {
    // Los códigos positivos son avisos; los negativos, errores.
    if code >= 0 { Ok(()) } else { Err(format!("El controlador AMD no respondió (ADL {code})")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(index: i32, bus: i32, udid: &str) -> AdapterInfo {
        let mut info = unsafe { std::mem::zeroed::<AdapterInfo>() };
        (info.index, info.bus) = (index, bus);
        for (target, byte) in info.udid.iter_mut().zip(udid.bytes()) {
            *target = byte as c_char;
        }
        info
    }

    fn log(values: &[(usize, i32)]) -> SensorLog {
        let mut log = SensorLog { size: 0, sensors: [SensorValue::default(); 256] };
        for &(sensor, value) in values {
            log.sensors[sensor] = SensorValue { supported: 1, value };
        }
        log
    }

    #[test]
    fn matches_the_sizes_of_the_driver() {
        assert_eq!(size_of::<AdapterInfo>(), 1572);
        assert_eq!(size_of::<SensorLog>(), 2052);
        assert_eq!(size_of::<Activity>(), 40);
    }

    #[test]
    fn counts_each_amd_board_once() {
        let amd = "PCI_VEN_1002&DEV_73DF&SUBSYS_0&REV_C1";
        let infos = [info(0, 3, amd), info(1, 3, amd), info(4, 9, amd), info(5, 1, "PCI_VEN_10DE&DEV_1F99")];
        assert_eq!(boards(&infos), [0, 4]);
    }

    #[test]
    fn prefers_the_dedicated_board() {
        let board = |index, integrated| Adapter { index, integrated, overdrive: Some(8) };
        assert_eq!(preferred(vec![board(0, true), board(4, false)]), [board(4, false)]);
        assert_eq!(preferred(vec![board(0, true)]), [board(0, true)]);
        assert!(is_integrated(1 << 1 | 1 << 5, 0xFF) && !is_integrated(1, 0xFF) && !is_integrated(1 << 1, 1));
    }

    #[test]
    fn reads_edge_or_core_temperature() {
        assert_eq!(log(&[(8, 47), (28, 50)]).temperature(), Some(47));
        assert_eq!(log(&[(28, 50)]).temperature(), Some(50));
        assert_eq!(log(&[(8, 0)]).temperature(), None);
        assert_eq!(log(&[]).get(SensorLog::ACTIVITY), None);
    }
}
