//! Best-effort peak working-set measurement for benchmark child processes.
//!
//! The Windows path is the only `unsafe` code in the benchmark tooling: it declares
//! Win32 `GetProcessMemoryInfo` directly so the benchmark binary does not need a
//! Windows bindings dependency. Core crates keep `unsafe_code = deny`.

use std::process::Child;

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "declares the Win32 GetProcessMemoryInfo binding without a Windows bindings dependency"
)]
fn peak_working_set(child: &Child) -> Option<u64> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};

    #[repr(C)]
    struct ProcessMemoryCounters {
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
    }

    // Win32 `GetProcessMemoryInfo` signature; the call below passes a live process
    // handle and a valid `ProcessMemoryCounters` buffer sized in `cb`.
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    let counter_size = u32::try_from(size_of::<ProcessMemoryCounters>()).unwrap_or(u32::MAX);
    let mut counters = ProcessMemoryCounters {
        cb: counter_size,
        page_fault_count: 0,
        peak_working_set_size: 0,
        working_set_size: 0,
        quota_peak_paged_pool_usage: 0,
        quota_paged_pool_usage: 0,
        quota_peak_non_paged_pool_usage: 0,
        quota_non_paged_pool_usage: 0,
        pagefile_usage: 0,
        peak_pagefile_usage: 0,
    };
    // SAFETY: `child` owns a live process handle, and `counters` is a valid,
    // correctly sized PROCESS_MEMORY_COUNTERS for the duration of the call.
    let ok =
        unsafe { GetProcessMemoryInfo(child.as_raw_handle(), &raw mut counters, counter_size) };
    if ok == 0 {
        return None;
    }
    Some(u64::try_from(counters.peak_working_set_size).unwrap_or(u64::MAX))
}

#[cfg(not(windows))]
fn peak_working_set(_child: &Child) -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
fn sample_peak(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in status.lines() {
        if let Some(value) = line.strip_prefix("VmHWM:") {
            let mut parts = value.split_whitespace();
            let kilobytes = parts.next().and_then(|value| value.parse::<u64>().ok())?;
            return Some(kilobytes.saturating_mul(1024));
        }
    }
    None
}

/// Samples a Linux child's peak resident set while the parent blocks in `wait`.
pub struct PeakSampler {
    #[cfg(target_os = "linux")]
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(target_os = "linux")]
    peak: std::sync::Arc<std::sync::atomic::AtomicU64>,
    #[cfg(target_os = "linux")]
    handle: Option<std::thread::JoinHandle<()>>,
}

impl PeakSampler {
    #[must_use]
    pub fn start(pid: u32) -> Self {
        #[cfg(target_os = "linux")]
        {
            use std::sync::{
                Arc,
                atomic::{AtomicBool, AtomicU64, Ordering},
            };
            let stop = Arc::new(AtomicBool::new(false));
            let peak = Arc::new(AtomicU64::new(0));
            let stop_thread = Arc::clone(&stop);
            let peak_thread = Arc::clone(&peak);
            let handle = std::thread::spawn(move || {
                while !stop_thread.load(Ordering::Relaxed) {
                    if let Some(value) = sample_peak(pid) {
                        peak_thread.fetch_max(value, Ordering::Relaxed);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            });
            Self {
                stop,
                peak,
                handle: Some(handle),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = pid;
            Self {}
        }
    }

    #[must_use]
    pub fn finish(self) -> Option<u64> {
        #[cfg(target_os = "linux")]
        {
            self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            if let Some(handle) = self.handle {
                let _ = handle.join();
            }
            let peak = self.peak.load(std::sync::atomic::Ordering::Relaxed);
            (peak > 0).then_some(peak)
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }
}

pub fn child_peak(child: &Child) -> Option<u64> {
    peak_working_set(child)
}
