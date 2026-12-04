//! Display topology discovery, monitor selection, and hard-enforced Win32 window placement.
//!
//! Ensures automated/background/scripted runs never pop visible or focus-stealing windows
//! onto the user's primary Dell display (`\\.\DISPLAY6`) and target the internal laptop
//! panel (`\\.\DISPLAY1`, e.g. `CMN153C`) or remain strictly off-screen/unfocused.

use serde::Serialize;
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MonitorPreference {
    #[default]
    Auto,
    Primary,
    Laptop,
    NonDell,
    Named(String),
}

impl MonitorPreference {
    pub fn as_cli_str(&self) -> &str {
        match self {
            Self::Auto => "auto",
            Self::Primary => "primary",
            Self::Laptop => "laptop",
            Self::NonDell => "non-dell",
            Self::Named(name) => name.as_str(),
        }
    }
}

impl fmt::Display for MonitorPreference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_cli_str())
    }
}

impl FromStr for MonitorPreference {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err("monitor preference cannot be empty".to_string());
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "primary" => Ok(Self::Primary),
            "laptop" | "internal" => Ok(Self::Laptop),
            "non-dell" | "nondell" | "non_dell" => Ok(Self::NonDell),
            _ => Ok(Self::Named(trimmed.to_string())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct MonitorBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorBounds {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn contains_rect(self, inner: MonitorBounds) -> bool {
        inner.right > inner.left
            && inner.bottom > inner.top
            && inner.left >= self.left
            && inner.top >= self.top
            && inner.right <= self.right
            && inner.bottom <= self.bottom
    }

    pub fn intersects(self, other: MonitorBounds) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorDescriptor {
    pub gdi_name: String,
    pub friendly_name: String,
    pub device_string: String,
    pub device_id: String,
    pub monitor_device_path: String,
    pub monitor_bounds: MonitorBounds,
    pub work_area: MonitorBounds,
    pub is_primary: bool,
    pub is_internal: bool,
    pub is_dell: bool,
    pub output_tech: u32,
    pub edid_mfg_id: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacementPlan {
    pub target: MonitorDescriptor,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub background: bool,
}

impl PlacementPlan {
    #[allow(dead_code)]
    pub fn window_rect(&self) -> MonitorBounds {
        MonitorBounds {
            left: self.x,
            top: self.y,
            right: self.x.saturating_add(self.width as i32),
            bottom: self.y.saturating_add(self.height as i32),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowPlacementReport {
    pub device_name: String,
    pub friendly_name: String,
    pub device_id: String,
    pub is_primary: bool,
    pub is_internal: bool,
    pub is_dell: bool,
    pub background_mode: bool,
    pub hidden: bool,
    pub window_x: i32,
    pub window_y: i32,
    pub window_width: u32,
    pub window_height: u32,
    pub monitor_bounds: MonitorBounds,
    pub actual_window_rect: MonitorBounds,
    pub verified_on_target: bool,
    pub foreground_untouched: bool,
}

pub const DISPLAYCONFIG_OUTPUT_TECH_INTERNAL: u32 = 0x8000_0000;
pub const DISPLAYCONFIG_OUTPUT_TECH_LVDS: u32 = 6;
pub const DISPLAYCONFIG_OUTPUT_TECH_DP_EMBEDDED: u32 = 11;
pub const DISPLAYCONFIG_OUTPUT_TECH_UDI_EMBEDDED: u32 = 13;
pub const EDID_MFG_DELL_LE: u16 = 0xAC10;

pub fn classify_is_dell(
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

pub fn is_internal_output_tech(output_tech: u32) -> bool {
    matches!(
        output_tech,
        DISPLAYCONFIG_OUTPUT_TECH_INTERNAL
            | DISPLAYCONFIG_OUTPUT_TECH_LVDS
            | DISPLAYCONFIG_OUTPUT_TECH_DP_EMBEDDED
            | DISPLAYCONFIG_OUTPUT_TECH_UDI_EMBEDDED
    )
}

pub fn classify_is_internal(
    output_tech: u32,
    has_display_config: bool,
    is_primary: bool,
    is_dell: bool,
) -> bool {
    if has_display_config {
        is_internal_output_tech(output_tech)
    } else {
        !is_primary && !is_dell
    }
}

fn monitor_matches_pattern(m: &MonitorDescriptor, pattern: &str) -> bool {
    let pat = pattern.trim().to_ascii_lowercase();
    if pat.is_empty() {
        return false;
    }
    [
        m.gdi_name.as_str(),
        m.friendly_name.as_str(),
        m.device_string.as_str(),
        m.device_id.as_str(),
        m.monitor_device_path.as_str(),
    ]
    .iter()
    .any(|field| field.to_ascii_lowercase().contains(&pat))
}

fn describe_monitors(monitors: &[MonitorDescriptor]) -> String {
    monitors
        .iter()
        .map(|m| {
            format!(
                "{}(friendly='{}', id='{}', primary={}, internal={}, dell={}, bounds=({},{}..{},{}))",
                m.gdi_name,
                m.friendly_name,
                m.device_id,
                m.is_primary,
                m.is_internal,
                m.is_dell,
                m.monitor_bounds.left,
                m.monitor_bounds.top,
                m.monitor_bounds.right,
                m.monitor_bounds.bottom
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn resolve_target_monitor(
    monitors: &[MonitorDescriptor],
    pref: &MonitorPreference,
    background: bool,
    req_width: u32,
    req_height: u32,
) -> Result<PlacementPlan, String> {
    if monitors.is_empty() {
        return Err("cannot resolve target monitor: no active displays found".to_string());
    }

    let target: &MonitorDescriptor = match pref {
        MonitorPreference::Primary => monitors
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| monitors.first())
            .ok_or_else(|| "no primary monitor found".to_string())?,
        MonitorPreference::Laptop => monitors
            .iter()
            .find(|m| m.is_internal && !m.is_dell)
            .or_else(|| monitors.iter().find(|m| !m.is_primary && !m.is_dell))
            .or_else(|| monitors.iter().find(|m| !m.is_dell))
            .ok_or_else(|| {
                format!(
                    "hard-fail: --monitor laptop requested, but no non-Dell laptop/internal monitor was found [{}]",
                    describe_monitors(monitors)
                )
            })?,
        MonitorPreference::NonDell => monitors
            .iter()
            .find(|m| !m.is_primary && !m.is_dell)
            .or_else(|| monitors.iter().find(|m| m.is_internal && !m.is_dell))
            .or_else(|| monitors.iter().find(|m| !m.is_dell))
            .ok_or_else(|| {
                format!(
                    "hard-fail: --monitor non-dell requested, but all detected monitors are Dell [{}]",
                    describe_monitors(monitors)
                )
            })?,
        MonitorPreference::Auto => {
            if background {
                monitors
                    .iter()
                    .find(|m| m.is_internal && !m.is_dell)
                    .or_else(|| monitors.iter().find(|m| !m.is_primary && !m.is_dell))
                    .or_else(|| monitors.iter().find(|m| !m.is_dell))
                    .ok_or_else(|| {
                        format!(
                            "hard-fail: background mode refuses Dell/primary fallback [{}]",
                            describe_monitors(monitors)
                        )
                    })?
            } else {
                monitors
                    .iter()
                    .find(|m| m.is_primary)
                    .or_else(|| monitors.first())
                    .ok_or_else(|| "no monitors available".to_string())?
            }
        }
        MonitorPreference::Named(pat) => monitors
            .iter()
            .find(|m| monitor_matches_pattern(m, pat))
            .ok_or_else(|| {
                format!(
                    "monitor matching '{pat}' not found among [{}]",
                    describe_monitors(monitors)
                )
            })?,
    };

    // Hard-enforcement guard: never allow Laptop/NonDell or background Auto/Named to resolve
    // onto a Dell or primary monitor when an internal/non-primary non-Dell monitor exists.
    let forbid_dell = matches!(pref, MonitorPreference::Laptop | MonitorPreference::NonDell)
        || (background && *pref != MonitorPreference::Primary);
    if forbid_dell && target.is_dell {
        return Err(format!(
            "hard-fail: resolved monitor '{}' is a Dell display, which is forbidden for pref='{}' (background={}) [{}]",
            target.gdi_name,
            pref,
            background,
            describe_monitors(monitors)
        ));
    }
    let has_other_non_dell_laptop_or_secondary = monitors
        .iter()
        .any(|m| m.gdi_name != target.gdi_name && !m.is_dell && (m.is_internal || !m.is_primary));
    if forbid_dell && has_other_non_dell_laptop_or_secondary && target.is_primary {
        return Err(format!(
            "hard-fail: resolved monitor '{}' is primary while a non-Dell internal/secondary monitor exists [{}]",
            target.gdi_name,
            describe_monitors(monitors)
        ));
    }

    let work = if target.work_area.width() > 0 && target.work_area.height() > 0 {
        target.work_area
    } else {
        target.monitor_bounds
    };
    let work_w = work.width().max(1) as u32;
    let work_h = work.height().max(1) as u32;
    let width = req_width.max(1).min(work_w);
    let height = req_height.max(1).min(work_h);

    let avail_x = (work.width() - width as i32).max(0);
    let avail_y = (work.height() - height as i32).max(0);
    let x = work.left + avail_x.min(32);
    let y = work.top + avail_y.min(32);

    Ok(PlacementPlan {
        target: target.clone(),
        x,
        y,
        width,
        height,
        background,
    })
}

pub fn validate_pre_show_window_rect(
    actual_rect: MonitorBounds,
    plan: &PlacementPlan,
    check_dell_intersection: bool,
    all_monitors: &[MonitorDescriptor],
) -> Result<(), String> {
    if !plan.target.monitor_bounds.contains_rect(actual_rect) {
        return Err(format!(
            "refusing to show window: outer rect {:?} is not strictly contained inside target monitor '{}' ({:?})",
            actual_rect, plan.target.gdi_name, plan.target.monitor_bounds
        ));
    }
    if check_dell_intersection && plan.background && !plan.target.is_dell {
        for m in all_monitors.iter().filter(|m| m.is_dell) {
            if actual_rect.intersects(m.monitor_bounds) {
                return Err(format!(
                    "refusing to show window: outer rect {:?} intersects Dell monitor '{}' ({:?})",
                    actual_rect, m.gdi_name, m.monitor_bounds
                ));
            }
        }
    }
    Ok(())
}

pub fn validate_verified_window_rect(
    actual_rect: MonitorBounds,
    plan: &PlacementPlan,
    background: bool,
    all_monitors: &[MonitorDescriptor],
) -> Result<(), String> {
    if background && !plan.target.is_dell {
        for m in all_monitors.iter().filter(|m| m.is_dell) {
            if actual_rect.intersects(m.monitor_bounds) {
                return Err(format!(
                    "window rect {:?} intersects Dell monitor '{}' ({:?})",
                    actual_rect, m.gdi_name, m.monitor_bounds
                ));
            }
        }
    }

    if background && !plan.target.monitor_bounds.contains_rect(actual_rect) {
        return Err(format!(
            "window rect {:?} is not strictly contained inside target monitor '{}' ({:?})",
            actual_rect, plan.target.gdi_name, plan.target.monitor_bounds
        ));
    }

    Ok(())
}

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    pub const QDC_ONLY_ACTIVE_PATHS: u32 = 2;
    pub const DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME: i32 = 1;
    pub const DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME: i32 = 2;
    pub const MONITORINFOF_PRIMARY: u32 = 1;
    pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
    pub const GWL_EXSTYLE: i32 = -20;
    pub const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    pub const WS_EX_APPWINDOW: isize = 0x0004_0000;
    pub const WS_EX_NOACTIVATE: isize = 0x0800_0000;
    pub const HWND_BOTTOM: isize = 1;
    pub const SWP_NOSIZE: u32 = 0x0001;
    pub const SWP_NOMOVE: u32 = 0x0002;
    pub const SWP_NOZORDER: u32 = 0x0004;
    pub const SWP_NOACTIVATE: u32 = 0x0010;
    pub const SWP_FRAMECHANGED: u32 = 0x0020;
    pub const SW_SHOWNORMAL: i32 = 1;
    pub const SW_SHOWNOACTIVATE: i32 = 4;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_INSUFFICIENT_BUFFER: i32 = 122;

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    impl From<Rect> for MonitorBounds {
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
    pub struct MonitorInfoExW {
        pub cb_size: u32,
        pub rc_monitor: Rect,
        pub rc_work: Rect,
        pub dw_flags: u32,
        pub sz_device: [u16; 32],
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
    pub struct DisplayDeviceW {
        pub cb: u32,
        pub device_name: [u16; 32],
        pub device_string: [u16; 128],
        pub state_flags: u32,
        pub device_id: [u16; 128],
        pub device_key: [u16; 128],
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
    pub struct Luid {
        pub low_part: u32,
        pub high_part: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct DisplayConfigDeviceInfoHeader {
        pub info_type: i32,
        pub size: u32,
        pub adapter_id: Luid,
        pub id: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DisplayConfigSourceDeviceName {
        pub header: DisplayConfigDeviceInfoHeader,
        pub view_gdi_device_name: [u16; 32],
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
    pub struct DisplayConfigTargetDeviceName {
        pub header: DisplayConfigDeviceInfoHeader,
        pub flags: u32,
        pub output_technology: i32,
        pub edid_manufacture_id: u16,
        pub edid_product_code_id: u16,
        pub connector_instance: u32,
        pub monitor_friendly_device_name: [u16; 64],
        pub monitor_device_path: [u16; 128],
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
    pub struct DisplayConfigPathSourceInfo {
        pub adapter_id: Luid,
        pub id: u32,
        pub mode_info_idx: u32,
        pub status_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct DisplayConfigRational {
        pub numerator: u32,
        pub denominator: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct DisplayConfigPathTargetInfo {
        pub adapter_id: Luid,
        pub id: u32,
        pub mode_info_idx: u32,
        pub output_technology: i32,
        pub rotation: i32,
        pub scaling: i32,
        pub refresh_rate: DisplayConfigRational,
        pub scan_line_ordering: i32,
        pub target_available: i32,
        pub status_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct DisplayConfigPathInfo {
        pub source_info: DisplayConfigPathSourceInfo,
        pub target_info: DisplayConfigPathTargetInfo,
        pub flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct DisplayConfigModeInfo {
        pub info_type: i32,
        pub id: u32,
        pub adapter_id: Luid,
        pub payload: [u64; 6],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn GetDisplayConfigBufferSizes(
            flags: u32,
            num_path_array_elements: *mut u32,
            num_mode_info_array_elements: *mut u32,
        ) -> i32;
        pub fn QueryDisplayConfig(
            flags: u32,
            num_path_array_elements: *mut u32,
            path_array: *mut DisplayConfigPathInfo,
            num_mode_info_array_elements: *mut u32,
            mode_info_array: *mut DisplayConfigModeInfo,
            current_topology_id: *mut c_void,
        ) -> i32;
        pub fn DisplayConfigGetDeviceInfo(
            request_packet: *mut DisplayConfigDeviceInfoHeader,
        ) -> i32;
        pub fn EnumDisplayMonitors(
            hdc: isize,
            lprc_clip: *const Rect,
            lpfn_enum: unsafe extern "system" fn(isize, isize, *mut Rect, isize) -> i32,
            dw_data: isize,
        ) -> i32;
        pub fn GetMonitorInfoW(hmonitor: isize, lpmi: *mut MonitorInfoExW) -> i32;
        pub fn EnumDisplayDevicesW(
            lp_device: *const u16,
            i_dev_num: u32,
            lp_display_device: *mut DisplayDeviceW,
            dw_flags: u32,
        ) -> i32;
        pub fn GetForegroundWindow() -> isize;
        pub fn SetForegroundWindow(hwnd: isize) -> i32;
        pub fn MonitorFromWindow(hwnd: isize, dw_flags: u32) -> isize;
        pub fn GetWindowRect(hwnd: isize, lp_rect: *mut Rect) -> i32;
        pub fn GetWindowLongPtrW(hwnd: isize, n_index: i32) -> isize;
        pub fn SetWindowLongPtrW(hwnd: isize, n_index: i32, dw_new_long: isize) -> isize;
        pub fn SetWindowPos(
            hwnd: isize,
            hwnd_insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        pub fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
    }

    pub fn utf16_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    struct RawMonitorInfo {
        gdi_name: String,
        monitor_bounds: MonitorBounds,
        work_area: MonitorBounds,
        is_primary: bool,
    }

    unsafe extern "system" fn enum_monitor_cb(
        hmon: isize,
        _hdc: isize,
        _rect: *mut Rect,
        data: isize,
    ) -> i32 {
        let out = unsafe { &mut *(data as *mut Vec<RawMonitorInfo>) };
        let mut info = MonitorInfoExW::default();
        if unsafe { GetMonitorInfoW(hmon, &mut info) } != 0 {
            out.push(RawMonitorInfo {
                gdi_name: utf16_to_string(&info.sz_device),
                monitor_bounds: info.rc_monitor.into(),
                work_area: info.rc_work.into(),
                is_primary: (info.dw_flags & MONITORINFOF_PRIMARY) != 0,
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
                let rc_src = unsafe {
                    DisplayConfigGetDeviceInfo(
                        &mut src_name.header as *mut DisplayConfigDeviceInfoHeader,
                    )
                };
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
                let rc_tgt = unsafe {
                    DisplayConfigGetDeviceInfo(
                        &mut tgt_name.header as *mut DisplayConfigDeviceInfoHeader,
                    )
                };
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

    pub fn enumerate_monitors_win32() -> Result<Vec<MonitorDescriptor>, String> {
        let mut raw = Vec::<RawMonitorInfo>::new();
        let ok =
            unsafe { EnumDisplayMonitors(0, null(), enum_monitor_cb, &mut raw as *mut _ as isize) };
        if ok == 0 {
            return Err("EnumDisplayMonitors failed".to_string());
        }

        let cfg_map = query_display_config_map();
        let mut descriptors = Vec::with_capacity(raw.len());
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

            descriptors.push(MonitorDescriptor {
                gdi_name: m.gdi_name,
                friendly_name,
                device_string,
                device_id,
                monitor_device_path,
                monitor_bounds: m.monitor_bounds,
                work_area: m.work_area,
                is_primary: m.is_primary,
                is_internal,
                is_dell,
                output_tech,
                edid_mfg_id,
            });
        }
        Ok(descriptors)
    }

    fn monitor_info_for_hwnd(hwnd: isize) -> Result<MonitorInfoExW, String> {
        let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if hmon == 0 {
            return Err("MonitorFromWindow returned NULL".to_string());
        }
        let mut info = MonitorInfoExW::default();
        if unsafe { GetMonitorInfoW(hmon, &mut info) } == 0 {
            return Err("GetMonitorInfoW failed for window monitor".to_string());
        }
        Ok(info)
    }

    pub fn apply_background_window_styles_and_pos_win32(
        hwnd: isize,
        plan: &PlacementPlan,
        show_window: bool,
    ) -> Result<(), String> {
        if hwnd == 0 {
            return Err("invalid NULL HWND".to_string());
        }
        if plan.background {
            let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
            let new_ex = (ex_style | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
            unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_ex) };

            let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED;
            let ok = unsafe { SetWindowPos(hwnd, HWND_BOTTOM, plan.x, plan.y, 0, 0, flags) };
            if ok == 0 {
                return Err(
                    "SetWindowPos failed while placing window on target monitor".to_string()
                );
            }

            // If the non-client frame pushes the outer rect slightly past the target monitor edge,
            // clamp the outer position synchronously so no border pixel overlaps an adjacent monitor.
            let mut rect = Rect::default();
            if unsafe { GetWindowRect(hwnd, &mut rect) } != 0 {
                let bounds = plan.target.monitor_bounds;
                let mut adj_x = plan.x;
                let mut adj_y = plan.y;
                if rect.right > bounds.right {
                    adj_x -= rect.right - bounds.right;
                }
                if rect.left < bounds.left {
                    adj_x += bounds.left - rect.left;
                }
                if rect.bottom > bounds.bottom {
                    adj_y -= rect.bottom - bounds.bottom;
                }
                if rect.top < bounds.top {
                    adj_y += bounds.top - rect.top;
                }
                if adj_x != plan.x || adj_y != plan.y {
                    let _ = unsafe { SetWindowPos(hwnd, HWND_BOTTOM, adj_x, adj_y, 0, 0, flags) };
                }
            }

            let mut post_clamp_rect = Rect::default();
            if unsafe { GetWindowRect(hwnd, &mut post_clamp_rect) } == 0 {
                return Err("GetWindowRect failed after clamping window position".to_string());
            }
            let actual_rect: MonitorBounds = post_clamp_rect.into();
            let monitors_for_dell_check = if show_window && !plan.target.is_dell {
                enumerate_monitors_win32()?
            } else {
                Vec::new()
            };
            validate_pre_show_window_rect(
                actual_rect,
                plan,
                show_window,
                &monitors_for_dell_check,
            )?;

            if show_window {
                let info = monitor_info_for_hwnd(hwnd)?;
                let actual_dev = utf16_to_string(&info.sz_device);
                if actual_dev != plan.target.gdi_name {
                    return Err(format!(
                        "refusing to show window: MonitorFromWindow resolved to '{}' instead of '{}'",
                        actual_dev, plan.target.gdi_name
                    ));
                }
                unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
                unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND_BOTTOM,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        } else {
            let ok = unsafe {
                SetWindowPos(
                    hwnd,
                    0,
                    plan.x,
                    plan.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            if ok == 0 {
                return Err(
                    "SetWindowPos failed while placing window on target monitor".to_string()
                );
            }

            let info = monitor_info_for_hwnd(hwnd)?;
            let actual_dev = utf16_to_string(&info.sz_device);
            if actual_dev != plan.target.gdi_name {
                return Err(format!(
                    "refusing to show window: MonitorFromWindow resolved to '{}' instead of '{}'",
                    actual_dev, plan.target.gdi_name
                ));
            }

            if show_window {
                unsafe { ShowWindow(hwnd, SW_SHOWNORMAL) };
                // Best-effort foreground activation (0 return e.g. under Windows Foreground Lock Timeout is non-fatal).
                let _ = unsafe { SetForegroundWindow(hwnd) };
            }
        }
        Ok(())
    }

    pub fn verify_window_placement_win32(
        hwnd: isize,
        plan: &PlacementPlan,
        background: bool,
        all_monitors: &[MonitorDescriptor],
    ) -> Result<(MonitorBounds, bool), String> {
        if hwnd == 0 {
            return Err("invalid NULL HWND during placement verification".to_string());
        }
        let info = monitor_info_for_hwnd(hwnd)?;
        let actual_dev = utf16_to_string(&info.sz_device);
        if actual_dev != plan.target.gdi_name {
            return Err(format!(
                "window placement mismatch: expected monitor '{}', got '{}'",
                plan.target.gdi_name, actual_dev
            ));
        }

        let mut raw_rect = Rect::default();
        if unsafe { GetWindowRect(hwnd, &mut raw_rect) } == 0 {
            return Err("GetWindowRect failed during placement verification".to_string());
        }
        let actual_rect: MonitorBounds = raw_rect.into();

        validate_verified_window_rect(actual_rect, plan, background, all_monitors)?;

        let fg = unsafe { GetForegroundWindow() };
        let foreground_untouched = fg != hwnd;
        if background && !foreground_untouched {
            return Err(format!(
                "background mode violation: aimtrainer HWND {hwnd} became foreground window"
            ));
        }

        Ok((actual_rect, foreground_untouched))
    }

    pub fn is_window_foreground_win32(hwnd: isize) -> bool {
        hwnd != 0 && unsafe { GetForegroundWindow() } == hwnd
    }

    pub fn current_window_rect_and_fg_win32(hwnd: isize) -> (MonitorBounds, bool) {
        let mut rect = Rect::default();
        let actual_rect = if hwnd != 0 && unsafe { GetWindowRect(hwnd, &mut rect) } != 0 {
            rect.into()
        } else {
            MonitorBounds::default()
        };
        let fg_untouched = hwnd == 0 || unsafe { GetForegroundWindow() } != hwnd;
        (actual_rect, fg_untouched)
    }
}

pub fn enumerate_monitors() -> Result<Vec<MonitorDescriptor>, String> {
    #[cfg(windows)]
    {
        win32::enumerate_monitors_win32()
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

pub fn apply_background_window_styles_and_pos(
    hwnd: isize,
    plan: &PlacementPlan,
    show_window: bool,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        win32::apply_background_window_styles_and_pos_win32(hwnd, plan, show_window)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, plan, show_window);
        Ok(())
    }
}

pub fn is_window_foreground(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        win32::is_window_foreground_win32(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

pub fn verify_window_placement(
    hwnd: isize,
    plan: &PlacementPlan,
    background: bool,
    all_monitors: &[MonitorDescriptor],
) -> Result<(MonitorBounds, bool), String> {
    #[cfg(windows)]
    {
        win32::verify_window_placement_win32(hwnd, plan, background, all_monitors)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, background, all_monitors);
        Ok((plan.window_rect(), true))
    }
}

pub fn current_window_rect_and_fg(hwnd: isize) -> (MonitorBounds, bool) {
    #[cfg(windows)]
    {
        win32::current_window_rect_and_fg_win32(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        (MonitorBounds::default(), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_dell_primary() -> MonitorDescriptor {
        MonitorDescriptor {
            gdi_name: r"\\.\DISPLAY6".to_string(),
            friendly_name: "DELL S3422DWG".to_string(),
            device_string: "Dell S3422DWG(DisplayPort HDR)".to_string(),
            device_id: r"MONITOR\DELD12C\{4d36e96e-e325-11ce-bfc1-08002be10318}\0002".to_string(),
            monitor_device_path: r"\\?\DISPLAY#DELD12C#5&226830ae&0&UID4352".to_string(),
            monitor_bounds: MonitorBounds {
                left: 0,
                top: 0,
                right: 3440,
                bottom: 1440,
            },
            work_area: MonitorBounds {
                left: 0,
                top: 0,
                right: 3440,
                bottom: 1440,
            },
            is_primary: true,
            is_internal: false,
            is_dell: true,
            output_tech: 10,
            edid_mfg_id: EDID_MFG_DELL_LE,
        }
    }

    fn synthetic_cmn_laptop_internal() -> MonitorDescriptor {
        let friendly = "";
        let device_string = "Generic PnP Monitor";
        let device_id = r"MONITOR\CMN153C\{4d36e96e-e325-11ce-bfc1-08002be10318}\0001";
        let path = r"\\?\DISPLAY#CMN153C#5&158d8267&0&UID256";
        let is_dell = classify_is_dell(0xAE0D, friendly, device_string, device_id, path);
        let is_internal =
            classify_is_internal(DISPLAYCONFIG_OUTPUT_TECH_INTERNAL, true, false, is_dell);
        MonitorDescriptor {
            gdi_name: r"\\.\DISPLAY1".to_string(),
            friendly_name: friendly.to_string(),
            device_string: device_string.to_string(),
            device_id: device_id.to_string(),
            monitor_device_path: path.to_string(),
            monitor_bounds: MonitorBounds {
                left: -1920,
                top: 360,
                right: 0,
                bottom: 1440,
            },
            work_area: MonitorBounds {
                left: -1920,
                top: 360,
                right: 0,
                bottom: 1440,
            },
            is_primary: false,
            is_internal,
            is_dell,
            output_tech: DISPLAYCONFIG_OUTPUT_TECH_INTERNAL,
            edid_mfg_id: 0xAE0D,
        }
    }

    #[test]
    fn resolves_cmn153c_internal_panel_with_empty_friendly_name_and_avoids_dell() {
        let dell = synthetic_dell_primary();
        let laptop = synthetic_cmn_laptop_internal();
        assert!(dell.is_dell);
        assert!(!laptop.is_dell);
        assert!(laptop.is_internal);

        let monitors = vec![dell.clone(), laptop.clone()];
        for (pref, bg) in [
            (MonitorPreference::Laptop, false),
            (MonitorPreference::Laptop, true),
            (MonitorPreference::NonDell, false),
            (MonitorPreference::NonDell, true),
            (MonitorPreference::Auto, true),
        ] {
            let plan = resolve_target_monitor(&monitors, &pref, bg, 1280, 720).unwrap();
            assert_eq!(plan.target.gdi_name, r"\\.\DISPLAY1");
            assert!(!plan.target.is_primary);
            assert!(!plan.target.is_dell);
            assert!(plan.target.is_internal);
            assert_eq!(plan.x, -1888);
            assert_eq!(plan.y, 392);
            assert_eq!(plan.width, 1280);
            assert_eq!(plan.height, 720);
            assert!(laptop.monitor_bounds.contains_rect(plan.window_rect()));
            assert!(!dell.monitor_bounds.intersects(plan.window_rect()));
        }

        // Interactive Auto and explicit Primary still allow primary display
        let auto_fg =
            resolve_target_monitor(&monitors, &MonitorPreference::Auto, false, 1280, 720).unwrap();
        assert_eq!(auto_fg.target.gdi_name, r"\\.\DISPLAY6");
        let primary_override =
            resolve_target_monitor(&monitors, &MonitorPreference::Primary, true, 1280, 720)
                .unwrap();
        assert_eq!(primary_override.target.gdi_name, r"\\.\DISPLAY6");
    }

    #[test]
    fn hard_fails_on_dell_only_or_missing_named_or_dell_in_background() {
        let dell = synthetic_dell_primary();
        let laptop = synthetic_cmn_laptop_internal();
        let dell_only = vec![dell.clone()];

        assert!(
            resolve_target_monitor(&dell_only, &MonitorPreference::Laptop, false, 1280, 720)
                .is_err()
        );
        assert!(
            resolve_target_monitor(&dell_only, &MonitorPreference::NonDell, false, 1280, 720)
                .is_err()
        );
        assert!(
            resolve_target_monitor(&dell_only, &MonitorPreference::Auto, true, 1280, 720).is_err()
        );

        // Named Dell monitor must be rejected when background mode is active
        let both = vec![dell, laptop];
        assert!(
            resolve_target_monitor(
                &both,
                &MonitorPreference::Named("DELL".to_string()),
                true,
                1280,
                720
            )
            .is_err()
        );
        // Missing monitor name fails cleanly
        assert!(
            resolve_target_monitor(
                &both,
                &MonitorPreference::Named("NONEXISTENT_XYZ".to_string()),
                false,
                1280,
                720
            )
            .is_err()
        );
        // Empty monitor list fails cleanly
        assert!(resolve_target_monitor(&[], &MonitorPreference::Laptop, true, 1280, 720).is_err());
    }

    #[test]
    fn clamps_oversized_window_strictly_inside_laptop_work_area() {
        let dell = synthetic_dell_primary();
        let laptop = synthetic_cmn_laptop_internal();
        let plan = resolve_target_monitor(
            &[dell.clone(), laptop.clone()],
            &MonitorPreference::Laptop,
            true,
            3840,
            2160,
        )
        .unwrap();
        assert_eq!(plan.width, 1920);
        assert_eq!(plan.height, 1080);
        assert_eq!(plan.x, -1920);
        assert_eq!(plan.y, 360);
        assert!(laptop.work_area.contains_rect(plan.window_rect()));
        assert!(!dell.monitor_bounds.intersects(plan.window_rect()));
    }

    #[test]
    fn preference_parsing_and_dell_classification_edge_cases() {
        assert_eq!(
            MonitorPreference::from_str("auto").unwrap(),
            MonitorPreference::Auto
        );
        assert_eq!(
            MonitorPreference::from_str("PRIMARY").unwrap(),
            MonitorPreference::Primary
        );
        assert_eq!(
            MonitorPreference::from_str("laptop").unwrap(),
            MonitorPreference::Laptop
        );
        assert_eq!(
            MonitorPreference::from_str("internal").unwrap(),
            MonitorPreference::Laptop
        );
        assert_eq!(
            MonitorPreference::from_str("non-dell").unwrap(),
            MonitorPreference::NonDell
        );
        assert_eq!(
            MonitorPreference::from_str("CMN153C").unwrap(),
            MonitorPreference::Named("CMN153C".to_string())
        );
        assert!(MonitorPreference::from_str("   ").is_err());

        // Dell detected via EDID mfg ID even if strings are generic
        assert!(classify_is_dell(0xAC10, "", "Generic PnP", "", ""));
        // Dell detected via device_id DELD* even if EDID ID is 0
        assert!(classify_is_dell(0, "", "", r"MONITOR\DELD12C\0002", ""));
        // Non-Dell fallback when DisplayConfig is unavailable
        assert!(classify_is_internal(0, false, false, false));
        assert!(!classify_is_internal(0, false, true, false));
    }

    #[test]
    fn pre_show_window_rect_rejects_oversized_overhang_and_dell_intersection() {
        let dell = synthetic_dell_primary();
        let laptop = synthetic_cmn_laptop_internal();
        let monitors = vec![dell.clone(), laptop.clone()];

        // Simulates --width 1920 --height 1080 on a 1920x1080 laptop panel:
        // Win32 non-client frame (+16x+39) expands the outer rect to 1936x1119,
        // overhanging (-1920, 360, 0, 1440) and touching Dell (0, 0, 3440, 1440).
        let plan = resolve_target_monitor(&monitors, &MonitorPreference::Laptop, true, 1920, 1080)
            .unwrap();
        let oversized_outer_rect = MonitorBounds {
            left: -1920,
            top: 360,
            right: 16,
            bottom: 1479,
        };
        assert_eq!(oversized_outer_rect.width(), 1936);
        assert_eq!(oversized_outer_rect.height(), 1119);
        assert!(!laptop.monitor_bounds.contains_rect(oversized_outer_rect));
        assert!(dell.monitor_bounds.intersects(oversized_outer_rect));

        let err = validate_pre_show_window_rect(oversized_outer_rect, &plan, true, &monitors)
            .expect_err("oversized overhanging rect must be rejected before ShowWindow");
        assert!(err.contains("not strictly contained"));

        // Even when show_unfocused=false, non-contained rect is rejected before ShowWindow.
        assert!(validate_pre_show_window_rect(oversized_outer_rect, &plan, false, &[]).is_err());

        // Also test direct Dell-intersection rejection when target monitor bounds overlap Dell.
        let mut overlapping_target_plan = plan.clone();
        overlapping_target_plan.target.monitor_bounds = MonitorBounds {
            left: -1920,
            top: 360,
            right: 64,
            bottom: 1440,
        };
        let dell_touching_rect = MonitorBounds {
            left: -1920,
            top: 360,
            right: 16,
            bottom: 1440,
        };
        let dell_err = validate_pre_show_window_rect(
            dell_touching_rect,
            &overlapping_target_plan,
            true,
            &monitors,
        )
        .expect_err("rect intersecting Dell monitor must be rejected before ShowWindow");
        assert!(dell_err.contains("intersects Dell monitor"));

        // Valid decorated 1280x720 outer rect strictly inside laptop monitor passes cleanly.
        let valid_outer_rect = MonitorBounds {
            left: -1888,
            top: 392,
            right: -592,
            bottom: 1151,
        };
        assert!(validate_pre_show_window_rect(valid_outer_rect, &plan, true, &monitors).is_ok());
    }

    #[test]
    fn interactive_non_background_allows_native_border_overhang_while_background_stays_strict() {
        assert!(!is_window_foreground(0));

        let dell = synthetic_dell_primary();
        let laptop = synthetic_cmn_laptop_internal();
        let monitors = vec![dell.clone(), laptop.clone()];

        // Native-res interactive launch on primary Dell display: outer rect has +16x+39 border overhang.
        let primary_fg_plan =
            resolve_target_monitor(&monitors, &MonitorPreference::Primary, false, 3440, 1440)
                .unwrap();
        assert!(!primary_fg_plan.background);
        assert_eq!(primary_fg_plan.target.gdi_name, r"\\.\DISPLAY6");
        let primary_native_outer_rect = MonitorBounds {
            left: 0,
            top: 0,
            right: 3456,
            bottom: 1479,
        };
        assert!(!dell.monitor_bounds.contains_rect(primary_native_outer_rect));
        assert!(
            validate_verified_window_rect(
                primary_native_outer_rect,
                &primary_fg_plan,
                false,
                &monitors
            )
            .is_ok()
        );
        // validate_pre_show_window_rect itself stays strict regardless of plan.background.
        assert!(
            validate_pre_show_window_rect(
                primary_native_outer_rect,
                &primary_fg_plan,
                false,
                &monitors
            )
            .is_err()
        );

        // Native-res interactive launch on laptop display also passes verification when !background.
        let laptop_fg_plan =
            resolve_target_monitor(&monitors, &MonitorPreference::Laptop, false, 1920, 1080)
                .unwrap();
        assert!(!laptop_fg_plan.background);
        let laptop_native_outer_rect = MonitorBounds {
            left: -1920,
            top: 360,
            right: 16,
            bottom: 1479,
        };
        assert!(
            validate_verified_window_rect(
                laptop_native_outer_rect,
                &laptop_fg_plan,
                false,
                &monitors
            )
            .is_ok()
        );

        // Background mode remains strictly contained and non-intersecting with Dell.
        let laptop_bg_plan =
            resolve_target_monitor(&monitors, &MonitorPreference::Laptop, true, 1920, 1080)
                .unwrap();
        assert!(laptop_bg_plan.background);
        assert!(
            validate_verified_window_rect(
                laptop_native_outer_rect,
                &laptop_bg_plan,
                true,
                &monitors
            )
            .is_err()
        );
    }

    #[test]
    fn single_display_non_dell_laptop_resolves_when_internal_panel_is_primary() {
        let mut solo_laptop = synthetic_cmn_laptop_internal();
        solo_laptop.is_primary = true;
        solo_laptop.monitor_bounds = MonitorBounds {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        solo_laptop.work_area = solo_laptop.monitor_bounds;

        let monitors = vec![solo_laptop];
        for (pref, bg) in [
            (MonitorPreference::Laptop, true),
            (MonitorPreference::NonDell, true),
            (MonitorPreference::Auto, true),
            (MonitorPreference::Named("CMN153C".to_string()), true),
        ] {
            let plan = resolve_target_monitor(&monitors, &pref, bg, 1280, 720)
                .unwrap_or_else(|err| {
                    panic!(
                        "single-display non-Dell internal laptop should resolve for {pref:?}: {err}"
                    )
                });
            assert_eq!(plan.target.gdi_name, r"\\.\DISPLAY1");
            assert!(!plan.target.is_dell);
            assert!(plan.target.is_internal);
        }
    }

    #[cfg(all(test, windows))]
    #[test]
    fn win32_struct_sizes_and_readonly_live_topology() {
        use win32::*;
        assert_eq!(std::mem::size_of::<MonitorInfoExW>(), 104);
        assert_eq!(std::mem::size_of::<DisplayDeviceW>(), 840);
        assert_eq!(std::mem::size_of::<DisplayConfigDeviceInfoHeader>(), 20);
        assert_eq!(std::mem::size_of::<DisplayConfigSourceDeviceName>(), 84);
        assert_eq!(std::mem::size_of::<DisplayConfigTargetDeviceName>(), 420);
        assert_eq!(std::mem::size_of::<DisplayConfigPathInfo>(), 72);
        assert_eq!(std::mem::size_of::<DisplayConfigModeInfo>(), 64);

        let monitors = enumerate_monitors().expect("live monitor enumeration should succeed");
        assert!(
            !monitors.is_empty(),
            "at least one display must be enumerated"
        );
        if monitors
            .iter()
            .any(|m| !m.is_dell && (m.is_internal || !m.is_primary))
        {
            let plan =
                resolve_target_monitor(&monitors, &MonitorPreference::Laptop, true, 1280, 720)
                    .expect("laptop monitor resolution must succeed on dual-display host");
            assert!(!plan.target.is_dell);
            assert!(plan.target.is_internal || !plan.target.is_primary);
        }
    }
}
