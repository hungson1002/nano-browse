use serde::Serialize;

/// Exact OS process memory statistics.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessMemoryStats {
    pub working_set_bytes: u64,
    pub peak_working_set_bytes: u64,
    pub private_bytes: u64,
    pub working_set_mb: f64,
    pub peak_working_set_mb: f64,
    pub private_mb: f64,
}

impl ProcessMemoryStats {
    fn from_bytes(working_set_bytes: u64, peak_working_set_bytes: u64, private_bytes: u64) -> Self {
        const MB: f64 = 1024.0 * 1024.0;
        Self {
            working_set_bytes,
            peak_working_set_bytes,
            private_bytes,
            working_set_mb: (working_set_bytes as f64 / MB * 100.0).round() / 100.0,
            peak_working_set_mb: (peak_working_set_bytes as f64 / MB * 100.0).round() / 100.0,
            private_mb: (private_bytes as f64 / MB * 100.0).round() / 100.0,
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::ProcessMemoryStats;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};

    type Handle = *mut c_void;
    type Bool = i32;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct PROCESS_MEMORY_COUNTERS_EX {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
        PrivateUsage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn K32GetProcessMemoryInfo(
            process: Handle,
            ppsmem_counters: *mut PROCESS_MEMORY_COUNTERS_EX,
            cb: u32,
        ) -> Bool;
        fn K32QueryWorkingSet(process: Handle, pv: *mut c_void, cb: u32) -> Bool;
        fn K32EmptyWorkingSet(process: Handle) -> Bool;
    }

    fn query_private_working_set_bytes(proc_handle: Handle) -> Option<u64> {
        let mut cap = 16_384usize;
        for _ in 0..2 {
            let mut buf = vec![0usize; 1 + cap];
            let cb = (buf.len() * size_of::<usize>()) as u32;
            let ok = unsafe { K32QueryWorkingSet(proc_handle, buf.as_mut_ptr() as *mut c_void, cb) };
            let count = buf[0];
            if ok != 0 {
                let n = count.min(buf.len() - 1);
                let mut priv_pages = 0u64;
                for &entry in &buf[1..=n] {
                    // PSAPI_WORKING_SET_BLOCK bit 8 (0x100) indicates Shared page.
                    if (entry & 0x100) == 0 {
                        priv_pages += 1;
                    }
                }
                return Some(priv_pages * 4096);
            }
            if count > cap && count < 2_000_000 {
                cap = count + 2048;
            } else {
                break;
            }
        }
        None
    }

    pub fn read_process_memory() -> ProcessMemoryStats {
        unsafe {
            let proc_handle = GetCurrentProcess();
            let mut counters: PROCESS_MEMORY_COUNTERS_EX = zeroed();
            counters.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            let ok = K32GetProcessMemoryInfo(
                proc_handle,
                &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX,
                counters.cb,
            );
            if ok != 0 {
                let ws = counters.WorkingSetSize as u64;
                let priv_ws = query_private_working_set_bytes(proc_handle)
                    .unwrap_or_else(|| ws.min(counters.PrivateUsage as u64))
                    .min(ws);
                ProcessMemoryStats::from_bytes(
                    ws,
                    counters.PeakWorkingSetSize as u64,
                    priv_ws,
                )
            } else {
                ProcessMemoryStats::from_bytes(0, 0, 0)
            }
        }
    }

    pub fn trim_working_set() -> bool {
        unsafe { K32EmptyWorkingSet(GetCurrentProcess()) != 0 }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::ProcessMemoryStats;
    use std::fs;

    pub fn read_process_memory() -> ProcessMemoryStats {
        let statm = fs::read_to_string("/proc/self/statm").unwrap_or_default();
        let mut parts = statm.split_whitespace();
        let _total_pages: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let rss_pages: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let shared_pages: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let page_size: u64 = 4096;
        let rss = rss_pages * page_size;
        let priv_bytes = rss_pages.saturating_sub(shared_pages) * page_size;
        ProcessMemoryStats::from_bytes(rss, rss, priv_bytes)
    }

    pub fn trim_working_set() -> bool {
        false
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod imp {
    use super::ProcessMemoryStats;

    pub fn read_process_memory() -> ProcessMemoryStats {
        ProcessMemoryStats::from_bytes(0, 0, 0)
    }

    pub fn trim_working_set() -> bool {
        false
    }
}

/// Returns current OS process working set (RSS), peak working set, and private committed bytes.
pub fn read_process_memory() -> ProcessMemoryStats {
    imp::read_process_memory()
}

/// Reclaims unused resident pages back to the OS where supported.
pub fn trim_working_set() -> bool {
    imp::trim_working_set()
}
