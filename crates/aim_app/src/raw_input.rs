//! Ultra-low-latency Win32 Raw Input pipeline (`HWND_MESSAGE` thread + lock-free SPSC ring).

use std::cell::UnsafeCell;
use std::mem::{MaybeUninit, size_of};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;

/// Cache-line padded atomic index to avoid false sharing between producer and consumer.
#[repr(align(64))]
struct AlignedIndex(AtomicUsize);

/// Lock-free, wait-free single-producer single-consumer ring buffer.
///
/// Capacity `N` must be a power of two >= 2. Never allocates on push or pop.
pub struct SpscRing<T, const N: usize> {
    head: AlignedIndex,
    tail: AlignedIndex,
    buf: UnsafeCell<[MaybeUninit<T>; N]>,
}

// SAFETY: SPSC protocol guarantees single writer to `head` / written slots and single reader
// to `tail` / read slots, synchronized via Acquire/Release ordering on `head` and `tail`.
unsafe impl<T: Send, const N: usize> Send for SpscRing<T, N> {}
unsafe impl<T: Send, const N: usize> Sync for SpscRing<T, N> {}

impl<T, const N: usize> SpscRing<T, N> {
    pub const fn new() -> Self {
        const {
            assert!(
                N >= 2 && N.is_power_of_two(),
                "SpscRing N must be a power of two >= 2"
            );
        }
        Self {
            head: AlignedIndex(AtomicUsize::new(0)),
            tail: AlignedIndex(AtomicUsize::new(0)),
            buf: UnsafeCell::new([const { MaybeUninit::uninit() }; N]),
        }
    }

    #[inline]
    pub fn push(&self, item: T) -> Result<(), T> {
        let head = self.head.0.load(Ordering::Relaxed);
        let tail = self.tail.0.load(Ordering::Acquire);
        if head.wrapping_sub(tail) >= N {
            return Err(item);
        }
        let slot = head & (N - 1);
        // SAFETY: `head - tail < N`, so `slot` is exclusively owned by the producer.
        unsafe {
            (*self.buf.get())[slot].write(item);
        }
        self.head.0.store(head.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    #[inline]
    pub fn pop(&self) -> Option<T> {
        let tail = self.tail.0.load(Ordering::Relaxed);
        let head = self.head.0.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let slot = tail & (N - 1);
        // SAFETY: `head != tail`, so `slot` was initialized before `head` Release store.
        let item = unsafe { (*self.buf.get())[slot].assume_init_read() };
        self.tail.0.store(tail.wrapping_add(1), Ordering::Release);
        Some(item)
    }

    #[inline]
    pub fn len(&self) -> usize {
        let head = self.head.0.load(Ordering::Acquire);
        let tail = self.tail.0.load(Ordering::Acquire);
        head.wrapping_sub(tail)
    }

    #[inline]
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn drain_into(&self, out: &mut Vec<T>) {
        while let Some(ev) = self.pop() {
            out.push(ev);
        }
    }
}

impl<T, const N: usize> Default for SpscRing<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> Drop for SpscRing<T, N> {
    fn drop(&mut self) {
        while self.pop().is_some() {}
    }
}

pub const RAW_BTN_LEFT_DOWN: u16 = 0x0001;
pub const RAW_BTN_LEFT_UP: u16 = 0x0002;
pub const RAW_BTN_RIGHT_DOWN: u16 = 0x0004;
#[allow(dead_code)]
pub const RAW_BTN_RIGHT_UP: u16 = 0x0008;
pub const RAW_BTN_RELEVANT_MASK: u16 = RAW_BTN_LEFT_DOWN | RAW_BTN_LEFT_UP | RAW_BTN_RIGHT_DOWN;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawMouseEvent {
    pub timestamp_ns: u64,
    pub dx: i32,
    pub dy: i32,
    pub button_flags: u16,
    pub _pad: u16,
}

const _: () = assert!(size_of::<RawMouseEvent>() == 24);

#[inline]
pub fn qpc_to_ns(ticks: u64, freq: u64) -> u64 {
    if freq == 0 {
        return 0;
    }
    ((ticks as u128 * 1_000_000_000) / freq as u128) as u64
}

/// Current OS monotonic timestamp in nanoseconds on the same clock as `RawMouseEvent::timestamp_ns`.
#[cfg(windows)]
pub fn now_qpc_ns() -> u64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let mut freq = 0_i64;
    let mut qpc = 0_i64;
    // SAFETY: valid aligned out pointers.
    unsafe {
        let _ = QueryPerformanceFrequency(&mut freq);
        let _ = QueryPerformanceCounter(&mut qpc);
    }
    qpc_to_ns(qpc.max(0) as u64, freq.max(1) as u64)
}

#[cfg(not(windows))]
pub fn now_qpc_ns() -> u64 {
    0
}

/// Aligns pointer offset to the next 8-byte QWORD boundary for `GetRawInputBuffer`.
#[inline]
pub fn next_raw_input_block(ptr: usize, dw_size: usize) -> usize {
    (ptr + dw_size + 7) & !7
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawInputAction {
    Delta(i32, i32),
    LeftDown,
    LeftUp,
    RightDown,
}

/// Drains raw mouse events and interleaves button transitions at exact sub-frame boundaries.
///
/// Accumulates `(dx, dy)` up to any button event, applies accumulated deltas BEFORE firing
/// the button callback (ensuring camera rotation is up to date before hitscan raycast),
/// resets accumulators, then applies remaining deltas after the last button event.
pub fn drain_and_interleave<I>(events: I, mut on_action: impl FnMut(RawInputAction))
where
    I: IntoIterator<Item = RawMouseEvent>,
{
    let mut acc_dx = 0_i32;
    let mut acc_dy = 0_i32;

    for ev in events {
        acc_dx = acc_dx.saturating_add(ev.dx);
        acc_dy = acc_dy.saturating_add(ev.dy);

        let flags = ev.button_flags & RAW_BTN_RELEVANT_MASK;
        if flags != 0 {
            if acc_dx != 0 || acc_dy != 0 {
                on_action(RawInputAction::Delta(acc_dx, acc_dy));
                acc_dx = 0;
                acc_dy = 0;
            }
            if (flags & RAW_BTN_RIGHT_DOWN) != 0 {
                on_action(RawInputAction::RightDown);
            }
            if (flags & RAW_BTN_LEFT_DOWN) != 0 {
                on_action(RawInputAction::LeftDown);
            }
            if (flags & RAW_BTN_LEFT_UP) != 0 {
                on_action(RawInputAction::LeftUp);
            }
        }
    }

    if acc_dx != 0 || acc_dy != 0 {
        on_action(RawInputAction::Delta(acc_dx, acc_dy));
    }
}

pub const RAW_RING_CAPACITY: usize = 2048;

pub struct RawInputManager {
    ring: Arc<SpscRing<RawMouseEvent, RAW_RING_CAPACITY>>,
    capture_active: Arc<AtomicBool>,
    registered_ok: Arc<AtomicBool>,
    hwnd_raw: isize,
    worker: Option<JoinHandle<()>>,
}

impl RawInputManager {
    pub fn new(enabled: bool) -> Self {
        let ring = Arc::new(SpscRing::new());
        let capture_active = Arc::new(AtomicBool::new(false));
        let registered_ok = Arc::new(AtomicBool::new(false));
        let mut mgr = Self {
            ring,
            capture_active,
            registered_ok,
            hwnd_raw: 0,
            worker: None,
        };
        if enabled {
            mgr.spawn_worker();
        }
        mgr
    }

    #[inline]
    pub fn is_capture_active(&self) -> bool {
        self.worker.is_some()
            && self.capture_active.load(Ordering::Acquire)
            && self.registered_ok.load(Ordering::Acquire)
    }

    #[inline]
    pub fn drain_into(&self, out: &mut Vec<RawMouseEvent>) {
        self.ring.drain_into(out);
    }

    #[cfg(windows)]
    pub fn set_capture_active(&self, active: bool) {
        if self.worker.is_none() || self.hwnd_raw == 0 {
            self.capture_active.store(false, Ordering::Release);
            return;
        }
        let prev = self.capture_active.swap(active, Ordering::AcqRel);
        if prev != active {
            win32_impl::post_capture_toggle(self.hwnd_raw, active);
        }
    }

    #[cfg(not(windows))]
    pub fn set_capture_active(&self, _active: bool) {
        self.capture_active.store(false, Ordering::Release);
    }

    #[cfg(windows)]
    fn spawn_worker(&mut self) {
        let ring = Arc::clone(&self.ring);
        let registered_ok = Arc::clone(&self.registered_ok);
        let (tx, rx) = std::sync::mpsc::sync_channel::<isize>(1);
        if let Ok(handle) = std::thread::Builder::new()
            .name("aim_raw_input".to_string())
            .spawn(move || {
                win32_impl::raw_input_thread(ring, registered_ok, tx);
            })
        {
            match rx.recv_timeout(std::time::Duration::from_millis(500)) {
                Ok(hwnd) if hwnd != 0 => {
                    self.hwnd_raw = hwnd;
                    self.worker = Some(handle);
                }
                _ => {
                    let _ = handle.join();
                }
            }
        }
    }

    #[cfg(not(windows))]
    fn spawn_worker(&mut self) {}
}

impl Drop for RawInputManager {
    fn drop(&mut self) {
        self.capture_active.store(false, Ordering::Release);
        #[cfg(windows)]
        if self.hwnd_raw != 0 {
            win32_impl::post_quit(self.hwnd_raw);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.hwnd_raw = 0;
    }
}

#[cfg(windows)]
mod win32_impl {
    use super::*;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::UI::Input::{
        GetRawInputBuffer, GetRawInputData, HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT,
        RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIDEV_NOLEGACY, RIDEV_REMOVE,
        RIM_TYPEMOUSE, RegisterRawInputDevices,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
        GetMessageW, GetWindowLongPtrW, HWND_MESSAGE, MSG, PostMessageW, RegisterClassExW,
        SetWindowLongPtrW, UnregisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_INPUT,
        WM_NCCREATE, WM_QUIT, WNDCLASSEXW,
    };
    use windows::core::PCWSTR;

    const WM_APP_SET_CAPTURE: u32 = WM_APP + 1;
    const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
    const HID_USAGE_GENERIC_MOUSE: u16 = 0x02;

    struct ThreadState {
        ring: Arc<SpscRing<RawMouseEvent, RAW_RING_CAPACITY>>,
        registered_ok: Arc<AtomicBool>,
        qpc_freq: u64,
        scratch_qwords: Vec<u64>,
        registered: bool,
    }

    pub fn post_capture_toggle(hwnd_raw: isize, active: bool) {
        let hwnd = HWND(hwnd_raw as *mut _);
        // SAFETY: `hwnd` is a valid message-only window owned by the raw input thread.
        unsafe {
            let _ = PostMessageW(
                Some(hwnd),
                WM_APP_SET_CAPTURE,
                WPARAM(usize::from(active)),
                LPARAM(0),
            );
        }
    }

    pub fn post_quit(hwnd_raw: isize) {
        let hwnd = HWND(hwnd_raw as *mut _);
        // SAFETY: `hwnd` is a valid message-only window; posting `WM_QUIT` exits `GetMessageW`.
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }

    fn set_mouse_registration(hwnd: HWND, active: bool, state: &mut ThreadState) {
        if active == state.registered {
            state
                .registered_ok
                .store(state.registered, Ordering::Release);
            return;
        }
        let dev = if active {
            RAWINPUTDEVICE {
                usUsagePage: HID_USAGE_PAGE_GENERIC,
                usUsage: HID_USAGE_GENERIC_MOUSE,
                dwFlags: RIDEV_NOLEGACY | RIDEV_INPUTSINK,
                hwndTarget: hwnd,
            }
        } else {
            RAWINPUTDEVICE {
                usUsagePage: HID_USAGE_PAGE_GENERIC,
                usUsage: HID_USAGE_GENERIC_MOUSE,
                dwFlags: RIDEV_REMOVE,
                hwndTarget: HWND(null_mut()),
            }
        };
        // SAFETY: valid single-element `RAWINPUTDEVICE` slice and struct size.
        let ok = unsafe { RegisterRawInputDevices(&[dev], size_of::<RAWINPUTDEVICE>() as u32) };
        if ok.is_ok() {
            state.registered = active;
        }
        state
            .registered_ok
            .store(state.registered, Ordering::Release);
    }

    #[inline]
    fn push_raw_input(
        raw: &RAWINPUT,
        qpc_freq: u64,
        ring: &SpscRing<RawMouseEvent, RAW_RING_CAPACITY>,
    ) {
        if raw.header.dwType != RIM_TYPEMOUSE.0 {
            return;
        }
        // SAFETY: `dwType == RIM_TYPEMOUSE` guarantees `raw.data.mouse` is active.
        let mouse = unsafe { raw.data.mouse };
        let (dx, dy) = if (mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0) == 0 {
            (mouse.lLastX, mouse.lLastY)
        } else {
            (0, 0)
        };
        // SAFETY: standard `RAWMOUSE` union layout.
        let raw_btn_flags = unsafe { mouse.Anonymous.Anonymous.usButtonFlags };
        let button_flags = raw_btn_flags & RAW_BTN_RELEVANT_MASK;
        if dx == 0 && dy == 0 && button_flags == 0 {
            return;
        }
        let mut qpc = 0_i64;
        // SAFETY: `qpc` is a valid aligned `i64` output pointer.
        unsafe {
            let _ = QueryPerformanceCounter(&mut qpc);
        }
        let ev = RawMouseEvent {
            timestamp_ns: qpc_to_ns(qpc.max(0) as u64, qpc_freq),
            dx,
            dy,
            button_flags,
            _pad: 0,
        };
        let _ = ring.push(ev);
    }

    fn drain_wm_input(lparam: LPARAM, state: &mut ThreadState) {
        let header_size = size_of::<RAWINPUTHEADER>() as u32;
        let hraw = HRAWINPUT(lparam.0 as *mut _);

        // Phase 1: Drain the triggering `WM_INPUT` packet via `GetRawInputData`.
        let mut needed = 0_u32;
        // SAFETY: query size with null data pointer.
        let query_res = unsafe { GetRawInputData(hraw, RID_INPUT, None, &mut needed, header_size) };
        if query_res == 0 && needed > 0 {
            let qwords = (needed as usize).div_ceil(size_of::<u64>());
            if state.scratch_qwords.len() < qwords {
                state.scratch_qwords.resize(qwords, 0);
            }
            let mut written = (state.scratch_qwords.len() * size_of::<u64>()) as u32;
            // SAFETY: 8-byte aligned `Vec<u64>` buffer large enough for `needed` bytes.
            let got = unsafe {
                GetRawInputData(
                    hraw,
                    RID_INPUT,
                    Some(state.scratch_qwords.as_mut_ptr() as *mut _),
                    &mut written,
                    header_size,
                )
            };
            if got != u32::MAX && got as usize >= size_of::<RAWINPUTHEADER>() {
                // SAFETY: `scratch_qwords` is 8-byte aligned and holds at least `got` bytes of `RAWINPUT`.
                let raw = unsafe { &*(state.scratch_qwords.as_ptr() as *const RAWINPUT) };
                push_raw_input(raw, state.qpc_freq, &state.ring);
            }
        }

        // Phase 2: Drain any coalesced queued packets via `GetRawInputBuffer`.
        if state.scratch_qwords.len() < 512 {
            state.scratch_qwords.resize(512, 0);
        }
        loop {
            let mut buf_bytes = (state.scratch_qwords.len() * size_of::<u64>()) as u32;
            // SAFETY: 8-byte aligned QWORD buffer passed to `GetRawInputBuffer`.
            let count = unsafe {
                GetRawInputBuffer(
                    Some(state.scratch_qwords.as_mut_ptr() as *mut RAWINPUT),
                    &mut buf_bytes,
                    header_size,
                )
            };
            if count == 0 {
                break;
            }
            if count == u32::MAX {
                // Buffer too small; grow and retry once.
                let mut req_bytes = 0_u32;
                // SAFETY: size query with `None`.
                let _ = unsafe { GetRawInputBuffer(None, &mut req_bytes, header_size) };
                let req_qwords = (req_bytes as usize).div_ceil(size_of::<u64>()).max(1024);
                if req_qwords > state.scratch_qwords.len() && req_qwords <= 65_536 {
                    state.scratch_qwords.resize(req_qwords, 0);
                    continue;
                }
                break;
            }
            let base_ptr = state.scratch_qwords.as_ptr() as usize;
            let buf_end = base_ptr + (state.scratch_qwords.len() * size_of::<u64>());
            let mut ptr = base_ptr;
            for _ in 0..count {
                if ptr + size_of::<RAWINPUTHEADER>() > buf_end {
                    break;
                }
                // SAFETY: `ptr` is 8-byte aligned and within `scratch_qwords`.
                let raw = unsafe { &*(ptr as *const RAWINPUT) };
                let block_size = raw.header.dwSize as usize;
                if block_size < size_of::<RAWINPUTHEADER>() || ptr + block_size > buf_end {
                    break;
                }
                push_raw_input(raw, state.qpc_freq, &state.ring);
                ptr = next_raw_input_block(ptr, block_size);
            }
        }
    }

    unsafe extern "system" fn raw_input_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCREATE {
            // SAFETY: `lparam` points to `CREATESTRUCTW` during `WM_NCCREATE`.
            let cs = unsafe {
                &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW)
            };
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        // SAFETY: `GWLP_USERDATA` holds `*mut ThreadState` until `DestroyWindow` after loop exit.
        let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ThreadState;
        if !state_ptr.is_null() {
            let state = unsafe { &mut *state_ptr };
            match msg {
                WM_INPUT => {
                    drain_wm_input(lparam, state);
                    return LRESULT(0);
                }
                WM_APP_SET_CAPTURE => {
                    set_mouse_registration(hwnd, wparam.0 != 0, state);
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub fn raw_input_thread(
        ring: Arc<SpscRing<RawMouseEvent, RAW_RING_CAPACITY>>,
        registered_ok: Arc<AtomicBool>,
        tx: std::sync::mpsc::SyncSender<isize>,
    ) {
        let mut freq = 0_i64;
        // SAFETY: valid `i64` out pointer.
        unsafe {
            let _ = QueryPerformanceFrequency(&mut freq);
        }
        let state = Box::new(ThreadState {
            ring,
            registered_ok,
            qpc_freq: freq.max(1) as u64,
            scratch_qwords: vec![0_u64; 512],
            registered: false,
        });
        let state_ptr = Box::into_raw(state);

        let class_name: Vec<u16> = "aimtrainer_raw_input_msg\0".encode_utf16().collect();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(raw_input_wnd_proc),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        // SAFETY: valid `WNDCLASSEXW` with static proc and null-terminated class name.
        let atom = unsafe { RegisterClassExW(&wc) };
        if atom == 0 {
            let _ = tx.send(0);
            // SAFETY: reclaim `state_ptr` on failure.
            unsafe { drop(Box::from_raw(state_ptr)) };
            return;
        }

        // SAFETY: creates a message-only window (`HWND_MESSAGE`) owned by this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(null()),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                Some(state_ptr as *const _),
            )
        };
        let Ok(hwnd) = hwnd else {
            let _ = tx.send(0);
            unsafe {
                let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), None);
                drop(Box::from_raw(state_ptr));
            }
            return;
        };

        let _ = tx.send(hwnd.0 as isize);

        let mut msg = MSG::default();
        // SAFETY: standard Win32 message loop for thread-owned message window.
        unsafe {
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
            if (*state_ptr).registered {
                set_mouse_registration(hwnd, false, &mut *state_ptr);
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(hwnd);
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), None);
            drop(Box::from_raw(state_ptr));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_mouse_event_is_24_bytes_and_qpc_math_is_exact() {
        assert_eq!(size_of::<RawMouseEvent>(), 24);
        assert_eq!(qpc_to_ns(10_000_000, 10_000_000), 1_000_000_000);
        assert_eq!(qpc_to_ns(1, 10_000_000), 100);
        // Large tick value without u64 overflow in intermediate product
        assert_eq!(qpc_to_ns(36_000_000_000, 10_000_000), 3_600_000_000_000);
        assert_eq!(qpc_to_ns(123, 0), 0);
    }

    #[test]
    fn next_raw_input_block_aligns_to_qword_boundary() {
        assert_eq!(next_raw_input_block(0x1000, 40), 0x1028);
        assert_eq!(next_raw_input_block(0x1000, 41), 0x1030);
        assert_eq!(next_raw_input_block(0x1000, 47), 0x1030);
        assert_eq!(next_raw_input_block(0x1000, 48), 0x1030);
        assert_eq!(next_raw_input_block(0x1000, 49), 0x1038);
    }

    #[test]
    fn spsc_ring_wraparound_capacity_and_fifo_order() {
        let ring = SpscRing::<u32, 4>::new();
        assert!(ring.is_empty());
        assert_eq!(ring.pop(), None);

        for i in 1..=4 {
            assert!(ring.push(i).is_ok());
        }
        assert_eq!(ring.len(), 4);
        assert_eq!(ring.push(5), Err(5));

        assert_eq!(ring.pop(), Some(1));
        assert_eq!(ring.pop(), Some(2));
        assert!(ring.push(5).is_ok());
        assert!(ring.push(6).is_ok());
        assert_eq!(ring.push(7), Err(7));

        let mut drained = Vec::new();
        ring.drain_into(&mut drained);
        assert_eq!(drained, vec![3, 4, 5, 6]);
        assert!(ring.is_empty());
    }

    #[test]
    fn sub_frame_interleaving_rotates_before_shot_then_applies_post_click_deltas() {
        let events = [
            RawMouseEvent {
                timestamp_ns: 100,
                dx: 10,
                dy: -2,
                button_flags: 0,
                _pad: 0,
            },
            RawMouseEvent {
                timestamp_ns: 200,
                dx: 5,
                dy: 3,
                button_flags: RAW_BTN_LEFT_DOWN,
                _pad: 0,
            },
            RawMouseEvent {
                timestamp_ns: 300,
                dx: 4,
                dy: 1,
                button_flags: RAW_BTN_LEFT_UP,
                _pad: 0,
            },
            RawMouseEvent {
                timestamp_ns: 400,
                dx: 7,
                dy: -6,
                button_flags: 0,
                _pad: 0,
            },
        ];

        let mut log = Vec::new();
        let mut yaw = 0_i32;
        drain_and_interleave(events, |action| match action {
            RawInputAction::Delta(dx, dy) => {
                yaw += dx;
                log.push(format!("delta({dx},{dy})"));
            }
            RawInputAction::LeftDown => log.push(format!("left_down@yaw={yaw}")),
            RawInputAction::LeftUp => log.push(format!("left_up@yaw={yaw}")),
            RawInputAction::RightDown => log.push("right_down".to_string()),
        });

        assert_eq!(
            log,
            vec![
                "delta(15,1)",
                "left_down@yaw=15",
                "delta(4,1)",
                "left_up@yaw=19",
                "delta(7,-6)",
            ]
        );
    }

    #[test]
    fn raw_input_manager_disabled_spawns_nothing_and_enabled_drops_cleanly() {
        let disabled = RawInputManager::new(false);
        assert!(!disabled.is_capture_active());
        disabled.set_capture_active(true);
        assert!(!disabled.is_capture_active());

        let enabled = RawInputManager::new(true);
        assert!(!enabled.is_capture_active());
        enabled.set_capture_active(true);
        let start = std::time::Instant::now();
        while !enabled.is_capture_active()
            && start.elapsed() < std::time::Duration::from_millis(250)
        {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(enabled.is_capture_active());
        enabled.set_capture_active(false);
        assert!(!enabled.is_capture_active());
        drop(enabled);
    }
}
