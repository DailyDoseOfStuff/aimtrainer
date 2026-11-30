use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProcessMemoryStats {
    pub working_set_bytes: u64,
    pub private_bytes: u64,
}

#[cfg(windows)]
#[repr(C)]
struct ProcessMemoryCountersEx {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn K32GetProcessMemoryInfo(
        process: *mut std::ffi::c_void,
        ppsmem_counters: *mut ProcessMemoryCountersEx,
        cb: u32,
    ) -> i32;
}

pub fn query_process_memory_stats() -> ProcessMemoryStats {
    #[cfg(windows)]
    {
        let mut pmc = std::mem::MaybeUninit::<ProcessMemoryCountersEx>::zeroed();
        let cb = std::mem::size_of::<ProcessMemoryCountersEx>() as u32;
        unsafe {
            let ptr = pmc.as_mut_ptr();
            (*ptr).cb = cb;
            let ok = K32GetProcessMemoryInfo(GetCurrentProcess(), ptr, cb);
            if ok != 0 {
                let info = pmc.assume_init();
                return ProcessMemoryStats {
                    working_set_bytes: info.working_set_size as u64,
                    private_bytes: info.private_usage as u64,
                };
            }
        }
        ProcessMemoryStats::default()
    }

    #[cfg(not(windows))]
    {
        ProcessMemoryStats::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn process_memory_counters_ex_size_and_query() {
        assert_eq!(std::mem::size_of::<ProcessMemoryCountersEx>(), 80);
        let stats = query_process_memory_stats();
        assert!(
            stats.working_set_bytes > 0,
            "expected non-zero working_set_bytes, got {stats:?}"
        );
        assert!(
            stats.private_bytes > 0,
            "expected non-zero private_bytes, got {stats:?}"
        );
        // Unit test process RAM footprint must remain well under 512 MiB.
        assert!(
            stats.working_set_bytes < 512 * 1024 * 1024,
            "working set unexpectedly high: {}",
            stats.working_set_bytes
        );
        assert!(
            stats.private_bytes < 512 * 1024 * 1024,
            "private bytes unexpectedly high: {}",
            stats.private_bytes
        );
    }
}
