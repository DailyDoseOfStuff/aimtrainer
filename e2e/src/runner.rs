use std::env;
use std::fs;
use std::io::Read;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::bin_locator::require_binary;
use crate::schema::{
    MonitorBoundsReport, TelemetryReport, WindowPlacementReport,
    validate_m36_window_placement_schema, validate_telemetry_schema_strict,
};

#[cfg(windows)]
mod win_bg {
    use std::collections::{HashMap, HashSet};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use crate::schema::MonitorBoundsReport;

    const QDC_ONLY_ACTIVE_PATHS: u32 = 2;
    const DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME: i32 = 1;
    const DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME: i32 = 2;
    const MONITORINFOF_PRIMARY: u32 = 1;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const HWND_BOTTOM: isize = 1;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: i32 = 122;

    const DISPLAYCONFIG_OUTPUT_TECH_INTERNAL: u32 = 0x8000_0000;
    const DISPLAYCONFIG_OUTPUT_TECH_LVDS: u32 = 6;
    const DISPLAYCONFIG_OUTPUT_TECH_DP_EMBEDDED: u32 = 11;
    const DISPLAYCONFIG_OUTPUT_TECH_UDI_EMBEDDED: u32 = 13;
    const EDID_MFG_DELL_LE: u16 = 0xAC10;

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    impl From<Rect> for MonitorBoundsReport {
        fn from(r: Rect) -> Self {
            Self {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MonitorInfoExW {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
        sz_device: [u16; 32],
    }

    impl Default for MonitorInfoExW {
        fn default() -> Self {
            Self {
                cb_size: std::mem::size_of::<Self>() as u32,
                rc_monitor: Rect::default(),
                rc_work: Rect::default(),
                dw_flags: 0,
                sz_device: [0; 32],
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DisplayDeviceW {
        cb: u32,
        device_name: [u16; 32],
        device_string: [u16; 128],
        state_flags: u32,
        device_id: [u16; 128],
        device_key: [u16; 128],
    }

    impl Default for DisplayDeviceW {
        fn default() -> Self {
            Self {
                cb: std::mem::size_of::<Self>() as u32,
                device_name: [0; 32],
                device_string: [0; 128],
                state_flags: 0,
                device_id: [0; 128],
                device_key: [0; 128],
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Luid {
        low_part: u32,
        high_part: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct DisplayConfigDeviceInfoHeader {
        info_type: i32,
        size: u32,
        adapter_id: Luid,
        id: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DisplayConfigSourceDeviceName {
        header: DisplayConfigDeviceInfoHeader,
        view_gdi_device_name: [u16; 32],
    }

    impl Default for DisplayConfigSourceDeviceName {
        fn default() -> Self {
            Self {
                header: DisplayConfigDeviceInfoHeader {
                    info_type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of::<Self>() as u32,
                    adapter_id: Luid::default(),
                    id: 0,
                },
                view_gdi_device_name: [0; 32],
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DisplayConfigTargetDeviceName {
        header: DisplayConfigDeviceInfoHeader,
        flags: u32,
        output_technology: i32,
        edid_manufacture_id: u16,
        edid_product_code_id: u16,
        connector_instance: u32,
        monitor_friendly_device_name: [u16; 64],
        monitor_device_path: [u16; 128],
    }

    impl Default for DisplayConfigTargetDeviceName {
        fn default() -> Self {
            Self {
                header: DisplayConfigDeviceInfoHeader {
                    info_type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: std::mem::size_of::<Self>() as u32,
                    adapter_id: Luid::default(),
                    id: 0,
                },
                flags: 0,
                output_technology: 0,
                edid_manufacture_id: 0,
                edid_product_code_id: 0,
                connector_instance: 0,
                monitor_friendly_device_name: [0; 64],
                monitor_device_path: [0; 128],
            }
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct DisplayConfigPathSourceInfo {
        adapter_id: Luid,
        id: u32,
        mode_info_idx: u32,
        status_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct DisplayConfigRational {
        numerator: u32,
        denominator: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct DisplayConfigPathTargetInfo {
        adapter_id: Luid,
        id: u32,
        mode_info_idx: u32,
        output_technology: i32,
        rotation: i32,
        scaling: i32,
        refresh_rate: DisplayConfigRational,
        scan_line_ordering: i32,
        target_available: i32,
        status_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct DisplayConfigPathInfo {
        source_info: DisplayConfigPathSourceInfo,
        target_info: DisplayConfigPathTargetInfo,
        flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct DisplayConfigModeInfo {
        info_type: i32,
        id: u32,
        adapter_id: Luid,
        payload: [u64; 6],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDisplayConfigBufferSizes(
            flags: u32,
            num_path_array_elements: *mut u32,
            num_mode_info_array_elements: *mut u32,
        ) -> i32;
        fn QueryDisplayConfig(
            flags: u32,
            num_path_array_elements: *mut u32,
            path_array: *mut DisplayConfigPathInfo,
            num_mode_info_array_elements: *mut u32,
            mode_info_array: *mut DisplayConfigModeInfo,
            current_topology_id: *mut c_void,
        ) -> i32;
        fn DisplayConfigGetDeviceInfo(request_packet: *mut DisplayConfigDeviceInfoHeader) -> i32;
        fn EnumDisplayMonitors(
            hdc: isize,
            lprc_clip: *const Rect,
            lpfn_enum: unsafe extern "system" fn(isize, isize, *mut Rect, isize) -> i32,
            dw_data: isize,
        ) -> i32;
        fn GetMonitorInfoW(hmonitor: isize, lpmi: *mut MonitorInfoExW) -> i32;
        fn EnumDisplayDevicesW(
            lp_device: *const u16,
            i_dev_num: u32,
            lp_display_device: *mut DisplayDeviceW,
            dw_flags: u32,
        ) -> i32;
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(isize, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn SetWindowPos(
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn GetForegroundWindow() -> isize;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn IsWindow(hwnd: isize) -> i32;
        fn IsWindowVisible(hwnd: isize) -> i32;
        fn GetWindowRect(hwnd: isize, lp_rect: *mut Rect) -> i32;
        fn GetClassNameW(hwnd: isize, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowTextW(hwnd: isize, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowLongPtrW(hwnd: isize, n_index: i32) -> isize;
    }

    fn window_class_and_styles(hwnd: isize) -> (String, String, isize, isize) {
        const GWL_STYLE: i32 = -16;
        const GWL_EXSTYLE: i32 = -20;
        let mut cls = [0u16; 128];
        let mut txt = [0u16; 128];
        let cls_len = unsafe { GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32) };
        let txt_len = unsafe { GetWindowTextW(hwnd, txt.as_mut_ptr(), txt.len() as i32) };
        let class_name = if cls_len > 0 {
            utf16_to_string(&cls[..cls_len as usize])
        } else {
            String::new()
        };
        let title = if txt_len > 0 {
            utf16_to_string(&txt[..txt_len as usize])
        } else {
            String::new()
        };
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
        let exstyle = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        (class_name, title, style, exstyle)
    }

    fn is_winit_hidden_event_target(class_name: &str, exstyle: isize) -> bool {
        const WS_EX_TRANSPARENT: isize = 0x0000_0020;
        const WS_EX_LAYERED: isize = 0x0008_0000;
        class_name == "Winit Thread Event Target"
            && (exstyle & (WS_EX_TRANSPARENT | WS_EX_LAYERED))
                == (WS_EX_TRANSPARENT | WS_EX_LAYERED)
    }

    fn utf16_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    fn classify_is_dell(
        edid_mfg_id: u16,
        friendly_name: &str,
        device_string: &str,
        device_id: &str,
        monitor_device_path: &str,
    ) -> bool {
        if edid_mfg_id == EDID_MFG_DELL_LE {
            return true;
        }
        [friendly_name, device_string, device_id, monitor_device_path]
            .iter()
            .any(|s| {
                let lower = s.to_ascii_lowercase();
                lower.contains("dell") || lower.contains("deld")
            })
    }

    fn classify_is_internal(
        output_tech: u32,
        has_display_config: bool,
        is_primary: bool,
        is_dell: bool,
    ) -> bool {
        if has_display_config {
            matches!(
                output_tech,
                DISPLAYCONFIG_OUTPUT_TECH_INTERNAL
                    | DISPLAYCONFIG_OUTPUT_TECH_LVDS
                    | DISPLAYCONFIG_OUTPUT_TECH_DP_EMBEDDED
                    | DISPLAYCONFIG_OUTPUT_TECH_UDI_EMBEDDED
            )
        } else {
            !is_primary && !is_dell
        }
    }

    #[derive(Debug, Clone)]
    pub struct ClassifiedMonitor {
        pub gdi_name: String,
        pub monitor_bounds: MonitorBoundsReport,
        pub work_area: MonitorBoundsReport,
        pub is_primary: bool,
        pub is_internal: bool,
        pub is_dell: bool,
    }

    struct RawMonitorInfo {
        gdi_name: String,
        monitor_bounds: MonitorBoundsReport,
        work_area: MonitorBoundsReport,
        is_primary: bool,
    }

    unsafe extern "system" fn enum_monitor_cb(
        hmon: isize,
        _hdc: isize,
        _rect: *mut Rect,
        data: isize,
    ) -> i32 {
        let out = unsafe { &mut *(data as *mut Vec<RawMonitorInfo>) };
        let mut mi = MonitorInfoExW::default();
        if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
            out.push(RawMonitorInfo {
                gdi_name: utf16_to_string(&mi.sz_device),
                monitor_bounds: mi.rc_monitor.into(),
                work_area: mi.rc_work.into(),
                is_primary: (mi.dw_flags & MONITORINFOF_PRIMARY) != 0,
            });
        }
        1
    }

    struct DisplayConfigInfo {
        output_tech: u32,
        edid_mfg_id: u16,
        friendly_name: String,
        monitor_device_path: String,
    }

    fn query_display_config_map() -> HashMap<String, DisplayConfigInfo> {
        let mut map = HashMap::new();
        for _ in 0..3 {
            let mut num_paths = 0_u32;
            let mut num_modes = 0_u32;
            let rc_sizes = unsafe {
                GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut num_paths, &mut num_modes)
            };
            if rc_sizes != ERROR_SUCCESS || num_paths == 0 {
                return map;
            }
            let mut paths = vec![DisplayConfigPathInfo::default(); num_paths as usize];
            let mut modes = vec![DisplayConfigModeInfo::default(); num_modes.max(1) as usize];
            let rc_query = unsafe {
                QueryDisplayConfig(
                    QDC_ONLY_ACTIVE_PATHS,
                    &mut num_paths,
                    paths.as_mut_ptr(),
                    &mut num_modes,
                    modes.as_mut_ptr(),
                    null_mut(),
                )
            };
            if rc_query == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            if rc_query != ERROR_SUCCESS {
                return map;
            }
            paths.truncate(num_paths as usize);
            for path in paths {
                let mut src_name = DisplayConfigSourceDeviceName::default();
                src_name.header.adapter_id = path.source_info.adapter_id;
                src_name.header.id = path.source_info.id;
                let rc_src = unsafe { DisplayConfigGetDeviceInfo(&raw mut src_name.header) };
                if rc_src != ERROR_SUCCESS {
                    continue;
                }
                let gdi_name = utf16_to_string(&src_name.view_gdi_device_name);
                if gdi_name.is_empty() {
                    continue;
                }

                let mut tgt_name = DisplayConfigTargetDeviceName::default();
                tgt_name.header.adapter_id = path.target_info.adapter_id;
                tgt_name.header.id = path.target_info.id;
                let rc_tgt = unsafe { DisplayConfigGetDeviceInfo(&raw mut tgt_name.header) };
                if rc_tgt != ERROR_SUCCESS {
                    continue;
                }
                let output_tech = if tgt_name.output_technology != 0 {
                    tgt_name.output_technology as u32
                } else {
                    path.target_info.output_technology as u32
                };
                let info = DisplayConfigInfo {
                    output_tech,
                    edid_mfg_id: tgt_name.edid_manufacture_id,
                    friendly_name: utf16_to_string(&tgt_name.monitor_friendly_device_name),
                    monitor_device_path: utf16_to_string(&tgt_name.monitor_device_path),
                };
                map.entry(gdi_name).or_insert(info);
            }
            return map;
        }
        map
    }

    pub fn enumerate_monitors() -> Vec<ClassifiedMonitor> {
        let mut raw = Vec::<RawMonitorInfo>::new();
        let ok =
            unsafe { EnumDisplayMonitors(0, null(), enum_monitor_cb, (&raw mut raw) as isize) };
        if ok == 0 {
            return Vec::new();
        }
        let cfg_map = query_display_config_map();
        let mut out = Vec::with_capacity(raw.len());
        for m in raw {
            let mut dd_name_utf16: Vec<u16> = m.gdi_name.encode_utf16().collect();
            dd_name_utf16.push(0);
            let mut dd = DisplayDeviceW::default();
            let (device_string, device_id) =
                if unsafe { EnumDisplayDevicesW(dd_name_utf16.as_ptr(), 0, &mut dd, 0) } != 0 {
                    (
                        utf16_to_string(&dd.device_string),
                        utf16_to_string(&dd.device_id),
                    )
                } else {
                    (String::new(), String::new())
                };

            let (output_tech, edid_mfg_id, friendly_name, monitor_device_path, has_cfg) =
                match cfg_map.get(&m.gdi_name) {
                    Some(cfg) => (
                        cfg.output_tech,
                        cfg.edid_mfg_id,
                        cfg.friendly_name.clone(),
                        cfg.monitor_device_path.clone(),
                        true,
                    ),
                    None => (0, 0, String::new(), String::new(), false),
                };

            let is_dell = classify_is_dell(
                edid_mfg_id,
                &friendly_name,
                &device_string,
                &device_id,
                &monitor_device_path,
            );
            let is_internal = classify_is_internal(output_tech, has_cfg, m.is_primary, is_dell);

            out.push(ClassifiedMonitor {
                gdi_name: m.gdi_name,
                monitor_bounds: m.monitor_bounds,
                work_area: m.work_area,
                is_primary: m.is_primary,
                is_internal,
                is_dell,
            });
        }
        out
    }

    pub fn select_laptop_monitor(monitors: &[ClassifiedMonitor]) -> Option<ClassifiedMonitor> {
        monitors
            .iter()
            .find(|m| m.is_internal && !m.is_dell)
            .or_else(|| monitors.iter().find(|m| !m.is_primary && !m.is_dell))
            .or_else(|| monitors.iter().find(|m| !m.is_dell))
            .cloned()
    }

    pub fn forbidden_monitor_bounds(
        monitors: &[ClassifiedMonitor],
        laptop: Option<&ClassifiedMonitor>,
    ) -> Vec<(String, MonitorBoundsReport)> {
        monitors
            .iter()
            .filter(|m| {
                m.is_dell || (m.is_primary && laptop.is_some_and(|lap| lap.gdi_name != m.gdi_name))
            })
            .map(|m| (m.gdi_name.clone(), m.monitor_bounds))
            .collect()
    }

    pub fn find_laptop_monitor_bounds() -> Option<MonitorBoundsReport> {
        let monitors = enumerate_monitors();
        select_laptop_monitor(&monitors).map(|m| m.monitor_bounds)
    }

    pub fn find_non_primary_monitor_work_area() -> Option<MonitorBoundsReport> {
        let monitors = enumerate_monitors();
        select_laptop_monitor(&monitors).map(|m| m.work_area)
    }

    pub fn find_dell_monitor_bounds() -> Vec<MonitorBoundsReport> {
        enumerate_monitors()
            .into_iter()
            .filter(|m| m.is_dell)
            .map(|m| m.monitor_bounds)
            .collect()
    }

    struct EnumChildCtx {
        target_pid: u32,
        hwnds: Vec<isize>,
    }

    unsafe extern "system" fn enum_windows_cb(hwnd: isize, l_param: isize) -> i32 {
        let ctx = unsafe { &mut *(l_param as *mut EnumChildCtx) };
        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == ctx.target_pid {
            ctx.hwnds.push(hwnd);
        }
        1
    }

    pub struct BackgroundGuard {
        target_pid: u32,
        prev_fg: isize,
        laptop: Option<ClassifiedMonitor>,
        forbidden: Vec<(String, MonitorBoundsReport)>,
        seen_visible: HashSet<isize>,
        recorded_keys: HashSet<String>,
        violations: Vec<String>,
    }

    impl BackgroundGuard {
        pub fn capture_before_spawn() -> (
            isize,
            Option<ClassifiedMonitor>,
            Vec<(String, MonitorBoundsReport)>,
        ) {
            let prev_fg = unsafe { GetForegroundWindow() };
            let monitors = enumerate_monitors();
            let laptop = select_laptop_monitor(&monitors);
            let forbidden = forbidden_monitor_bounds(&monitors, laptop.as_ref());
            (prev_fg, laptop, forbidden)
        }

        pub fn new(
            target_pid: u32,
            prev_fg: isize,
            laptop: Option<ClassifiedMonitor>,
            forbidden: Vec<(String, MonitorBoundsReport)>,
        ) -> Self {
            Self {
                target_pid,
                prev_fg,
                laptop,
                forbidden,
                seen_visible: HashSet::new(),
                recorded_keys: HashSet::new(),
                violations: Vec::new(),
            }
        }

        fn record_violation(
            recorded_keys: &mut HashSet<String>,
            violations: &mut Vec<String>,
            key: String,
            msg: String,
        ) {
            if recorded_keys.insert(key) {
                violations.push(msg);
            }
        }

        pub fn keep_in_background(&mut self) {
            let mut ctx = EnumChildCtx {
                target_pid: self.target_pid,
                hwnds: Vec::new(),
            };
            unsafe {
                EnumWindows(enum_windows_cb, (&raw mut ctx) as isize);
            }
            for hwnd in ctx.hwnds {
                if unsafe { IsWindowVisible(hwnd) } == 0 {
                    continue;
                }
                let (class_name, title, style, exstyle) = window_class_and_styles(hwnd);
                if is_winit_hidden_event_target(&class_name, exstyle) {
                    continue;
                }
                self.seen_visible.insert(hwnd);

                let mut raw_rect = Rect::default();
                let got_rect = unsafe { GetWindowRect(hwnd, &mut raw_rect) };
                if got_rect == 0 {
                    // Teardown/close race: ignore destroyed or hidden HWNDs.
                    if unsafe { IsWindow(hwnd) } == 0 || unsafe { IsWindowVisible(hwnd) } == 0 {
                        continue;
                    }
                    Self::record_violation(
                        &mut self.recorded_keys,
                        &mut self.violations,
                        format!("rect_fail:{hwnd}"),
                        format!(
                            "BackgroundGuard: GetWindowRect returned 0 on live visible HWND {hwnd:#x} (pid {})",
                            self.target_pid
                        ),
                    );
                    continue;
                }

                let rect: MonitorBoundsReport = raw_rect.into();
                let mut bad = false;
                let diag = format!(
                    "class='{class_name}' title='{title}' style={style:#x} exstyle={exstyle:#x}"
                );

                for (name, forb) in &self.forbidden {
                    if forb.intersects(rect) {
                        bad = true;
                        Self::record_violation(
                            &mut self.recorded_keys,
                            &mut self.violations,
                            format!(
                                "forbidden:{hwnd}:{name}:{},{},{},{}",
                                rect.left, rect.top, rect.right, rect.bottom
                            ),
                            format!(
                                "BackgroundGuard: visible window {hwnd:#x} ({diag}) rect {:?} intersects forbidden/Dell monitor '{}' bounds {:?}",
                                rect, name, forb
                            ),
                        );
                    }
                }

                match &self.laptop {
                    Some(lap) => {
                        if !lap.monitor_bounds.contains_rect(rect) {
                            bad = true;
                            Self::record_violation(
                                &mut self.recorded_keys,
                                &mut self.violations,
                                format!(
                                    "off_laptop:{hwnd}:{},{},{},{}",
                                    rect.left, rect.top, rect.right, rect.bottom
                                ),
                                format!(
                                    "BackgroundGuard: visible window {hwnd:#x} ({diag}) rect {:?} is not strictly contained inside laptop monitor '{}' bounds {:?}",
                                    rect, lap.gdi_name, lap.monitor_bounds
                                ),
                            );
                        }
                    }
                    None => {
                        bad = true;
                        Self::record_violation(
                            &mut self.recorded_keys,
                            &mut self.violations,
                            format!("no_laptop:{hwnd}"),
                            format!(
                                "BackgroundGuard: visible window {hwnd:#x} rect {:?} opened without any non-Dell laptop monitor",
                                rect
                            ),
                        );
                    }
                }

                if bad {
                    if let Some(lap) = &self.laptop {
                        let x = lap.work_area.left + 32;
                        let y = lap.work_area.top + 32;
                        unsafe {
                            SetWindowPos(
                                hwnd,
                                HWND_BOTTOM,
                                x,
                                y,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOACTIVATE,
                            );
                        }
                    } else {
                        unsafe {
                            SetWindowPos(
                                hwnd,
                                HWND_BOTTOM,
                                0,
                                0,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOACTIVATE | 0x0002,
                            );
                        }
                    }
                }
            }

            let fg = unsafe { GetForegroundWindow() };
            if fg != 0 && fg != self.prev_fg {
                let mut fg_pid: u32 = 0;
                unsafe {
                    GetWindowThreadProcessId(fg, &mut fg_pid);
                }
                if fg_pid == self.target_pid {
                    Self::record_violation(
                        &mut self.recorded_keys,
                        &mut self.violations,
                        format!("focus_steal:{fg}"),
                        format!(
                            "BackgroundGuard: child pid {} stole foreground focus (fg={fg:#x}, prev_fg={:#x})",
                            self.target_pid, self.prev_fg
                        ),
                    );
                    if self.prev_fg != 0 {
                        unsafe {
                            SetForegroundWindow(self.prev_fg);
                        }
                    }
                }
            }
        }

        pub fn has_seen_visible_window(&self) -> bool {
            !self.seen_visible.is_empty()
        }

        pub fn take_violations(&mut self) -> Vec<String> {
            std::mem::take(&mut self.violations)
        }
    }
}

/// Returns `(left, top, right, bottom)` bounds (`rc_monitor`) of the built-in laptop
/// (non-Dell) monitor on Windows, if present.
pub fn laptop_monitor_bounds() -> Option<(i32, i32, i32, i32)> {
    #[cfg(windows)]
    {
        win_bg::find_laptop_monitor_bounds().map(|r| (r.left, r.top, r.right, r.bottom))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Returns `(left, top, right, bottom)` work area of the non-Dell laptop/non-primary
/// monitor on Windows, if present.
pub fn non_primary_monitor_work_area() -> Option<(i32, i32, i32, i32)> {
    #[cfg(windows)]
    {
        win_bg::find_non_primary_monitor_work_area().map(|r| (r.left, r.top, r.right, r.bottom))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Returns all detected Dell monitor bounds `(left, top, right, bottom)` on Windows.
pub fn dell_monitor_bounds() -> Vec<(i32, i32, i32, i32)> {
    #[cfg(windows)]
    {
        win_bg::find_dell_monitor_bounds()
            .into_iter()
            .map(|r| (r.left, r.top, r.right, r.bottom))
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Serializes all windowed GPU `--scripted-run` invocations so concurrent tests
/// never fight over Windows foreground focus, cursor lock, or DX12 swapchains.
pub static GPU_RUN_LOCK: Mutex<()> = Mutex::new(());

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// RAII temporary directory isolated per test, deleted on drop unless
/// `AIMTRAINER_E2E_KEEP_TEMP=1` is set.
#[derive(Debug)]
pub struct TempTestDir {
    path: PathBuf,
}

impl TempTestDir {
    pub fn new(label: &str) -> Self {
        let sanitized: String = label
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir_name = format!("{}_{}_{}", std::process::id(), seq, sanitized);
        let path = env::temp_dir().join("aimtrainer_e2e").join(dir_name);
        fs::create_dir_all(&path)
            .unwrap_or_else(|e| panic!("Failed to create TempTestDir at {}: {e}", path.display()));
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn child(&self, filename: &str) -> PathBuf {
        self.path.join(filename)
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        if env::var("AIMTRAINER_E2E_KEEP_TEMP").as_deref() == Ok("1") {
            return;
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, Clone)]
pub struct CmdOutput {
    pub status_code: Option<i32>,
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub elapsed: Duration,
}

#[derive(Debug, Clone, Copy)]
pub struct ScriptedRunOptions<'a> {
    pub inject_cli_defaults: bool,
    pub clear_monitor_env: bool,
    pub env_overrides: &'a [(&'a str, &'a str)],
}

impl Default for ScriptedRunOptions<'_> {
    fn default() -> Self {
        Self {
            inject_cli_defaults: true,
            clear_monitor_env: false,
            env_overrides: &[],
        }
    }
}

fn reject_primary_monitor_cli_arg(args: &[String]) {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].trim();
        let lower = arg.to_ascii_lowercase();
        if let Some(val) = lower.strip_prefix("--monitor=") {
            assert!(
                val.trim() != "primary",
                "Forbidden '--monitor=primary' passed to scripted E2E runner: {args:?}"
            );
        } else if lower == "--monitor"
            && let Some(next) = args.get(i + 1)
        {
            assert!(
                !next.trim().eq_ignore_ascii_case("primary"),
                "Forbidden '--monitor primary' passed to scripted E2E runner: {args:?}"
            );
            i += 1;
        }
        i += 1;
    }
}

fn spawn_and_wait_with_timeout(
    bin: &Path,
    args: &[String],
    timeout: Duration,
    clear_monitor_env: bool,
    env_overrides: &[(&str, &str)],
    apply_default_monitor_env: bool,
) -> CmdOutput {
    #[cfg(windows)]
    let (prev_fg, laptop, forbidden) = win_bg::BackgroundGuard::capture_before_spawn();

    let start = Instant::now();
    let mut cmd = Command::new(bin);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    if clear_monitor_env {
        cmd.env_remove("AIMTRAINER_TEST_MONITOR");
        cmd.env_remove("AIMTRAINER_BACKGROUND_TEST");
    } else if apply_default_monitor_env {
        cmd.env("AIMTRAINER_TEST_MONITOR", "laptop");
        cmd.env("AIMTRAINER_BACKGROUND_TEST", "1");
    }
    for (k, v) in env_overrides {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("Failed to spawn {} {:?}: {e}", bin.display(), args));

    #[cfg(windows)]
    let mut bg_guard = win_bg::BackgroundGuard::new(child.id(), prev_fg, laptop, forbidden);

    let mut stdout_pipe = child.stdout.take().expect("stdout piped");
    let mut stderr_pipe = child.stderr.take().expect("stderr piped");

    let stdout_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });
    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    });

    let status = loop {
        #[cfg(windows)]
        bg_guard.keep_in_background();

        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let out = stdout_handle.join().unwrap_or_default();
                    let err = stderr_handle.join().unwrap_or_default();
                    #[cfg(windows)]
                    let violations = bg_guard.take_violations();
                    #[cfg(not(windows))]
                    let violations: Vec<String> = Vec::new();
                    panic!(
                        "Subprocess timed out after {:?}: {} {:?}\n--- violations ---\n{}\n--- stdout ---\n{}\n--- stderr ---\n{}",
                        timeout,
                        bin.display(),
                        args,
                        violations.join("\n"),
                        out,
                        err
                    );
                }
                #[cfg(windows)]
                let sleep_ms = if !bg_guard.has_seen_visible_window() {
                    2
                } else {
                    10
                };
                #[cfg(not(windows))]
                let sleep_ms = 10;
                thread::sleep(Duration::from_millis(sleep_ms));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("Failed waiting on {} {:?}: {e}", bin.display(), args);
            }
        }
    };

    let elapsed = start.elapsed();
    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();

    #[cfg(windows)]
    {
        let violations = bg_guard.take_violations();
        assert!(
            violations.is_empty(),
            "Background/laptop placement guard detected {} violation(s) for {} {:?} (exit {:?}):\n{}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            violations.len(),
            bin.display(),
            args,
            status.code(),
            violations.join("\n"),
            stdout,
            stderr
        );
    }

    CmdOutput {
        status_code: status.code(),
        success: status.success(),
        stdout,
        stderr,
        elapsed,
    }
}

/// Runs a non-windowed CLI command against `aimtrainer.exe` with timeout watchdog.
/// Panics loudly if `aimtrainer.exe` is missing or if the subprocess times out.
pub fn run_cli<I, S>(args: I, timeout: Duration) -> CmdOutput
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    run_cli_with_options(
        args,
        timeout,
        ScriptedRunOptions {
            inject_cli_defaults: false,
            clear_monitor_env: false,
            env_overrides: &[],
        },
    )
}

/// Runs a non-windowed CLI command with explicit environment control.
pub fn run_cli_with_options<I, S>(
    args: I,
    timeout: Duration,
    options: ScriptedRunOptions<'_>,
) -> CmdOutput
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let bin = require_binary();
    let args_vec: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
    spawn_and_wait_with_timeout(
        &bin,
        &args_vec,
        timeout,
        options.clear_monitor_env,
        options.env_overrides,
        false,
    )
}

/// Runs a windowed `--scripted-run` command serialized by `GPU_RUN_LOCK` with
/// laptop-only and background-test defaults enforced.
pub fn run_scripted_raw<I, S>(args: I, timeout: Duration) -> CmdOutput
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    run_scripted_raw_with_options(args, timeout, ScriptedRunOptions::default())
}

/// Runs a windowed `--scripted-run` command serialized by `GPU_RUN_LOCK` with explicit options.
pub fn run_scripted_raw_with_options<I, S>(
    args: I,
    timeout: Duration,
    options: ScriptedRunOptions<'_>,
) -> CmdOutput
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let bin = require_binary();
    let mut args_vec: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
    reject_primary_monitor_cli_arg(&args_vec);

    if !args_vec.iter().any(|a| a == "--scripted-run") {
        args_vec.insert(0, "--scripted-run".to_string());
    }
    if options.inject_cli_defaults {
        let has_monitor_flag = args_vec
            .iter()
            .any(|a| a == "--monitor" || a.starts_with("--monitor="));
        if !has_monitor_flag {
            args_vec.push("--monitor".to_string());
            args_vec.push("laptop".to_string());
        }
        let has_bg_flag = args_vec
            .iter()
            .any(|a| a == "--background-test" || a.starts_with("--background-test="));
        if !has_bg_flag {
            args_vec.push("--background-test".to_string());
        }
    }

    let _guard = GPU_RUN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    spawn_and_wait_with_timeout(
        &bin,
        &args_vec,
        timeout,
        options.clear_monitor_env,
        options.env_overrides,
        options.inject_cli_defaults,
    )
}

fn verify_host_window_placement(wp: &WindowPlacementReport) {
    if let Some((left, top, right, bottom)) = laptop_monitor_bounds() {
        let lap = MonitorBoundsReport {
            left,
            top,
            right,
            bottom,
        };
        assert!(
            lap.contains_rect(wp.actual_window_rect),
            "Telemetry actual_window_rect {:?} is outside host laptop monitor bounds {:?}",
            wp.actual_window_rect,
            lap
        );
    }
    for (left, top, right, bottom) in dell_monitor_bounds() {
        let dell = MonitorBoundsReport {
            left,
            top,
            right,
            bottom,
        };
        assert!(
            !dell.intersects(wp.actual_window_rect),
            "Telemetry actual_window_rect {:?} intersects forbidden Dell monitor bounds {:?}",
            wp.actual_window_rect,
            dell
        );
    }
}

/// Runs `--scripted-run` with `--telemetry-json <telemetry_path>`, asserts exit code 0,
/// strictly validates telemetry & M3.6 `window_placement` schemas, and returns `(CmdOutput, TelemetryReport, raw_json)`.
pub fn run_scripted<I, S>(
    args: I,
    telemetry_path: &Path,
    timeout: Duration,
) -> (CmdOutput, TelemetryReport, String)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    run_scripted_with_options(args, telemetry_path, timeout, ScriptedRunOptions::default())
}

/// Runs `--scripted-run` with `--telemetry-json <telemetry_path>` and explicit `ScriptedRunOptions`.
pub fn run_scripted_with_options<I, S>(
    args: I,
    telemetry_path: &Path,
    timeout: Duration,
    options: ScriptedRunOptions<'_>,
) -> (CmdOutput, TelemetryReport, String)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut args_vec: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
    if !args_vec.iter().any(|a| a == "--scripted-run") {
        args_vec.insert(0, "--scripted-run".to_string());
    }
    if !args_vec.iter().any(|a| a == "--telemetry-json") {
        args_vec.push("--telemetry-json".to_string());
        args_vec.push(telemetry_path.to_string_lossy().into_owned());
    }

    let output = run_scripted_raw_with_options(&args_vec, timeout, options);
    assert!(
        output.success,
        "Scripted run failed (exit {:?}) for args {:?}\n--- stdout ---\n{}\n--- stderr ---\n{}",
        output.status_code, args_vec, output.stdout, output.stderr
    );
    assert!(
        telemetry_path.is_file(),
        "Expected telemetry JSON file at {} was not created.\nstdout: {}\nstderr: {}",
        telemetry_path.display(),
        output.stdout,
        output.stderr
    );
    let raw_json = fs::read_to_string(telemetry_path).unwrap_or_else(|e| {
        panic!(
            "Failed reading telemetry JSON at {}: {e}",
            telemetry_path.display()
        )
    });
    let report = validate_telemetry_schema_strict(&raw_json);
    let wp = validate_m36_window_placement_schema(&raw_json, &report);
    verify_host_window_placement(wp);
    (output, report, raw_json)
}
