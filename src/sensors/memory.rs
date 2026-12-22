use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Porcentaje de memoria física en uso.
pub fn used_percent() -> Option<u32> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.dwMemoryLoad)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reports_a_percentage() {
        assert!((1..=100).contains(&super::used_percent().unwrap()));
    }
}
