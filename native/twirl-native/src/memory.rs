//! This process's memory, for the status bar: the private working set on Windows (what Task
//! Manager shows as "Memory") and the proportional set size on Linux.

#[cfg(target_os = "linux")]
pub fn current_mib() -> Option<f64> {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let line = text.lines().find(|l| l.starts_with("Pss:"))?;
    let kib: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib / 1024.0)
}

#[cfg(windows)]
pub fn current_mib() -> Option<f64> {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = GetProcessMemoryInfo(GetCurrentProcess(), &mut counters as *mut _ as *mut _, counters.cb);
        (ok != 0).then(|| counters.PrivateUsage as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn current_mib() -> Option<f64> {
    None
}
