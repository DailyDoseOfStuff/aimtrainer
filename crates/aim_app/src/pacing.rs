//! Sub-10µs WaitableTimer + QPC hybrid frame pacer.

use std::time::Duration;

const SPIN_MARGIN_NS: u64 = 1_500_000; // 1.5 ms hybrid spin threshold

pub struct FramePacer {
    qpc_freq: u64,
    #[cfg(windows)]
    timer_handle: Option<windows::Win32::Foundation::HANDLE>,
}

impl FramePacer {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            use windows::Win32::System::Performance::QueryPerformanceFrequency;
            use windows::Win32::System::Threading::{
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, TIMER_ALL_ACCESS,
            };

            let mut freq = 0_i64;
            // SAFETY: valid aligned `i64` out pointer.
            unsafe {
                let _ = QueryPerformanceFrequency(&mut freq);
            }
            // SAFETY: creates an anonymous synchronization waitable timer with high resolution.
            let timer_handle = unsafe {
                CreateWaitableTimerExW(
                    None,
                    None,
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS.0,
                )
                .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))
                .ok()
            };
            Self {
                qpc_freq: freq.max(1) as u64,
                timer_handle,
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                qpc_freq: 1_000_000_000,
            }
        }
    }

    #[inline]
    pub fn now_ticks(&self) -> u64 {
        #[cfg(windows)]
        {
            use windows::Win32::System::Performance::QueryPerformanceCounter;
            let mut ticks = 0_i64;
            // SAFETY: valid aligned `i64` out pointer.
            unsafe {
                let _ = QueryPerformanceCounter(&mut ticks);
            }
            ticks.max(0) as u64
        }
        #[cfg(not(windows))]
        {
            use std::sync::OnceLock;
            use std::time::Instant;
            static EPOCH: OnceLock<Instant> = OnceLock::new();
            let epoch = EPOCH.get_or_init(Instant::now);
            epoch.elapsed().as_nanos() as u64
        }
    }

    #[inline]
    pub fn duration_to_ticks(&self, dur: Duration) -> u64 {
        ((dur.as_nanos() * self.qpc_freq as u128) / 1_000_000_000) as u64
    }

    #[inline]
    pub fn ticks_to_ns(&self, ticks: u64) -> u64 {
        ((ticks as u128 * 1_000_000_000) / self.qpc_freq as u128) as u64
    }

    #[inline]
    #[allow(dead_code)]
    pub fn has_high_res_timer(&self) -> bool {
        #[cfg(windows)]
        {
            self.timer_handle.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn wait_until_deadline(&self, deadline_ticks: u64) {
        let now = self.now_ticks();
        if now >= deadline_ticks {
            return;
        }
        let remaining_ns = self.ticks_to_ns(deadline_ticks - now);
        if remaining_ns > SPIN_MARGIN_NS {
            let sleep_ns = remaining_ns - SPIN_MARGIN_NS;
            #[cfg(windows)]
            if let Some(handle) = self.timer_handle {
                use windows::Win32::System::Threading::{
                    INFINITE, SetWaitableTimer, WaitForSingleObject,
                };
                // Negative relative due time in 100-nanosecond intervals.
                let due_time = -((sleep_ns / 100).max(1) as i64);
                // SAFETY: `handle` is an owned WaitableTimer handle and `due_time` outlives the call.
                let armed =
                    unsafe { SetWaitableTimer(handle, &due_time, 0, None, None, false) }.is_ok();
                if armed {
                    // SAFETY: waits until timer signals.
                    unsafe {
                        let _ = WaitForSingleObject(handle, INFINITE);
                    }
                } else {
                    std::thread::sleep(Duration::from_nanos(sleep_ns));
                }
            } else {
                std::thread::sleep(Duration::from_nanos(sleep_ns));
            }
            #[cfg(not(windows))]
            {
                std::thread::sleep(Duration::from_nanos(sleep_ns));
            }
        }

        while self.now_ticks() < deadline_ticks {
            std::hint::spin_loop();
        }
    }
}

impl Default for FramePacer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FramePacer {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(handle) = self.timer_handle.take() {
            // SAFETY: `handle` was created by `CreateWaitableTimerExW` and is closed once here.
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(handle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_pacer_conversion_and_short_deadline_accuracy() {
        let pacer = FramePacer::new();
        let _ = pacer.has_high_res_timer();

        let t0 = pacer.now_ticks();
        let target_dur = Duration::from_millis(2);
        let deadline = t0 + pacer.duration_to_ticks(target_dur);
        pacer.wait_until_deadline(deadline);
        let t1 = pacer.now_ticks();

        assert!(t1 >= deadline);
        let elapsed_ns = pacer.ticks_to_ns(t1 - t0);
        // Must have waited at least 2ms and not overslept wildly (< 15ms even on loaded CI).
        assert!(elapsed_ns >= 2_000_000, "elapsed_ns={elapsed_ns}");
        assert!(elapsed_ns < 15_000_000, "elapsed_ns={elapsed_ns}");

        // Past deadline returns immediately
        pacer.wait_until_deadline(t0);
    }
}
