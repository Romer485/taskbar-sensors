//! Uso de CPU y disco con los contadores de rendimiento de Windows. No necesita elevación.

use std::{thread, time::Duration};

use windows::Win32::System::Performance::*;
use windows::core::{PCWSTR, w};

/// Porcentajes de uso. Cada contador puede faltar por separado.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub cpu: Option<u32>,
    pub disk: Option<u32>,
}

pub struct LoadMeter {
    query: PDH_HQUERY,
    cpu: Option<PDH_HCOUNTER>,
    disk_idle: Option<PDH_HCOUNTER>,
}

impl LoadMeter {
    pub fn open() -> Result<Self, String> {
        let mut meter = Self { query: PDH_HQUERY::default(), cpu: None, disk_idle: None };
        check(unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut meter.query) })?;
        // El nombre inglés funciona con Windows en cualquier idioma.
        meter.cpu = meter.add(w!(r"\Processor Information(_Total)\% Processor Utility"));
        meter.disk_idle = meter.add(w!(r"\PhysicalDisk(*)\% Idle Time"));
        if meter.cpu.is_none() && meter.disk_idle.is_none() {
            return Err("Windows no ofrece sus contadores de rendimiento".into());
        }
        // El uso se calcula entre dos muestras: esta es la primera.
        check(unsafe { PdhCollectQueryData(meter.query) })?;
        thread::sleep(Duration::from_millis(250));
        Ok(meter)
    }

    pub fn read(&self) -> Result<Load, String> {
        check(unsafe { PdhCollectQueryData(self.query) })?;
        Ok(Load {
            cpu: self.cpu.and_then(|counter| values(counter).first().map(|(_, value)| percent(*value))),
            disk: self.disk_idle.and_then(|counter| busiest_disk(&values(counter))),
        })
    }

    fn add(&self, path: PCWSTR) -> Option<PDH_HCOUNTER> {
        let mut counter = PDH_HCOUNTER::default();
        (unsafe { PdhAddEnglishCounterW(self.query, path, 0, &mut counter) } == 0).then_some(counter)
    }
}

impl Drop for LoadMeter {
    fn drop(&mut self) {
        if !self.query.0.is_null() {
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

/// Nombre y valor de cada elemento que mide el contador.
fn values(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    type Item = PDH_FMT_COUNTERVALUE_ITEM_W;
    let (mut bytes, mut count) = (0u32, 0u32);
    unsafe {
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None) != PDH_MORE_DATA {
            return Vec::new();
        }
        // Los nombres se guardan detrás de los elementos, en la misma memoria.
        let mut items = vec![Item::default(); (bytes as usize).div_ceil(size_of::<Item>())];
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items.as_mut_ptr())) != 0
        {
            return Vec::new();
        }
        items[..count as usize]
            .iter()
            .filter(|item| matches!(item.FmtValue.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA))
            .map(|item| (item.szName.to_string().unwrap_or_default(), item.FmtValue.Anonymous.doubleValue))
            .collect()
    }
}

/// Con varios discos, el más ocupado, igual que el Administrador de tareas.
fn busiest_disk(idle: &[(String, f64)]) -> Option<u32> {
    idle.iter().filter(|(name, _)| name != "_Total").map(|(_, idle)| percent(100.0 - idle)).max()
}

/// La CPU puede pasar de 100 cuando acelera por encima de su frecuencia base.
fn percent(value: f64) -> u32 {
    value.clamp(0.0, 100.0).round() as u32
}

fn check(code: u32) -> Result<(), String> {
    if code == 0 { Ok(()) } else { Err(format!("Los contadores de Windows no respondieron ({code:#x})")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_this_computer() {
        let load = LoadMeter::open().unwrap().read().unwrap();
        assert!(load.cpu.is_some_and(|v| v <= 100), "{load:?}");
    }

    #[test]
    fn picks_the_busiest_disk_and_ignores_the_average() {
        let idle = [("0 C:".into(), 90.0), ("1 D:".into(), 25.4), ("_Total".into(), 3.0)];
        assert_eq!(busiest_disk(&idle), Some(75));
        assert_eq!(busiest_disk(&[("_Total".into(), 3.0)]), None);
    }

    #[test]
    fn never_leaves_the_scale() {
        assert_eq!((percent(-0.4), percent(131.0), percent(12.6)), (0, 100, 13));
    }
}
