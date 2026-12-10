//! Ultra-low-latency WASAPI `IAudioClient3` shared-mode stereo audio backend
//! with graceful `winmm` `waveOut` fallback and lock-free SPSC command queue.
//!
//! Uses a wait-free `SpscRing<AudioCmd, 64>` on the main thread (zero allocations)
//! and an 8-voice damped-sine / resampled-PCM stereo mixer on a dedicated thread.
//! In `--scripted-run`, `--no-audio`, or headless environments without an audio device,
//! degrades silently to a no-op with zero threads spawned.

use crate::raw_input::SpscRing;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum AudioCueKind {
    Hit = 1,
    Headshot = 2,
    Kill = 3,
    Spawn = 4,
    Miss = 5,
    CountdownTick = 6,
    CountdownGo = 7,
    #[allow(dead_code)]
    Reload = 8,
    #[allow(dead_code)]
    MbsBad = 9,
    #[allow(dead_code)]
    MbsOkay = 10,
    #[allow(dead_code)]
    MbsGood = 11,
    SpatialPing = 12,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub enabled: bool,
    pub hit_sound_cooldown_secs: f32,
    pub pitch_scaling: bool,
    pub pace_based_pitch: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hit_sound_cooldown_secs: 0.025,
            pitch_scaling: true,
            pace_based_pitch: true,
        }
    }
}

pub fn pitch_factor_for_streak(streak: u32, pitch_scaling: bool) -> f32 {
    if !pitch_scaling {
        1.0
    } else {
        1.0 + (streak.min(12) as f32) * 0.035
    }
}

#[inline]
pub fn semitone_pitch_factor(streak: u32, enabled: bool) -> f32 {
    if !enabled {
        1.0
    } else {
        let streak_semitones = (streak.min(12) as f32) * 0.5;
        2.0_f32.powf(streak_semitones / 12.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioCmd {
    pub kind: AudioCueKind,
    pub pitch_factor: f32,
    pub pan: f32,
    pub gain: f32,
}

/// Decodes an uncompressed PCM (8/16-bit) or IEEE float (32-bit) mono/stereo WAV into mono f32 [-1, 1].
#[allow(dead_code)]
pub fn decode_wav_mono_f32(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }

    let mut offset = 12_usize;
    let mut format_tag = 0_u16;
    let mut channels = 0_u16;
    let mut bits_per_sample = 0_u16;
    let mut fmt_found = false;
    let mut data_slice: Option<&[u8]> = None;

    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let chunk_size =
            u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let payload_start = offset + 8;
        let payload_end = payload_start.checked_add(chunk_size)?;
        if payload_end > bytes.len() {
            return None;
        }
        let payload = &bytes[payload_start..payload_end];

        if id == b"fmt " {
            if payload.len() < 16 {
                return None;
            }
            format_tag = u16::from_le_bytes(payload[0..2].try_into().ok()?);
            channels = u16::from_le_bytes(payload[2..4].try_into().ok()?);
            bits_per_sample = u16::from_le_bytes(payload[14..16].try_into().ok()?);
            fmt_found = true;
        } else if id == b"data" {
            data_slice = Some(payload);
        }

        // RIFF chunks are word-aligned (padded to even size).
        offset = payload_start.checked_add((chunk_size + 1) & !1)?;
    }

    if !fmt_found || !matches!(channels, 1 | 2) {
        return None;
    }
    let data = data_slice?;
    let ch = channels as usize;

    let out = match (format_tag, bits_per_sample) {
        (1, 16) => {
            let frame_bytes = 2 * ch;
            let frames = data.len() / frame_bytes;
            let mut out = Vec::with_capacity(frames);
            for f in 0..frames {
                let base = f * frame_bytes;
                let s0 = i16::from_le_bytes([data[base], data[base + 1]]) as f32 / 32768.0;
                if ch == 2 {
                    let s1 = i16::from_le_bytes([data[base + 2], data[base + 3]]) as f32 / 32768.0;
                    out.push(0.5 * (s0 + s1));
                } else {
                    out.push(s0);
                }
            }
            out
        }
        (1, 8) => {
            let frames = data.len() / ch;
            let mut out = Vec::with_capacity(frames);
            for f in 0..frames {
                let base = f * ch;
                let s0 = (data[base] as f32 - 128.0) / 128.0;
                if ch == 2 {
                    let s1 = (data[base + 1] as f32 - 128.0) / 128.0;
                    out.push(0.5 * (s0 + s1));
                } else {
                    out.push(s0);
                }
            }
            out
        }
        (3, 32) => {
            let frame_bytes = 4 * ch;
            let frames = data.len() / frame_bytes;
            let mut out = Vec::with_capacity(frames);
            for f in 0..frames {
                let base = f * frame_bytes;
                let s0 = f32::from_le_bytes(data[base..base + 4].try_into().ok()?);
                if ch == 2 {
                    let s1 = f32::from_le_bytes(data[base + 4..base + 8].try_into().ok()?);
                    out.push((0.5 * (s0 + s1)).clamp(-1.0, 1.0));
                } else {
                    out.push(s0.clamp(-1.0, 1.0));
                }
            }
            out
        }
        _ => return None,
    };

    if out.is_empty() { None } else { Some(out) }
}

/// Linearly interpolates a mono PCM slice at fractional sample index `pos`.
#[inline]
#[allow(dead_code)]
pub fn sample_linear(samples: &[f32], pos: f32) -> f32 {
    if samples.is_empty() || pos < 0.0 {
        return 0.0;
    }
    let idx = pos as usize;
    if idx >= samples.len() {
        return 0.0;
    }
    let frac = pos - idx as f32;
    let s0 = samples[idx];
    let s1 = samples.get(idx + 1).copied().unwrap_or(0.0);
    s0 + (s1 - s0) * frac
}

pub struct AudioFeedback {
    config: AudioConfig,
    cmd_queue: Arc<SpscRing<AudioCmd, 64>>,
    running: Arc<AtomicBool>,
    last_hit_cue: Option<Instant>,
    worker: Option<JoinHandle<()>>,
    device_active: bool,
}

impl AudioFeedback {
    pub fn new(config: AudioConfig, suppress_hardware: bool) -> Self {
        let cmd_queue = Arc::new(SpscRing::new());
        let running = Arc::new(AtomicBool::new(false));
        let mut feedback = Self {
            config,
            cmd_queue,
            running,
            last_hit_cue: None,
            worker: None,
            device_active: false,
        };
        if config.enabled && !suppress_hardware {
            feedback.start_worker_if_available();
        }
        feedback
    }

    #[allow(dead_code)]
    pub fn config(&self) -> AudioConfig {
        self.config
    }

    pub fn set_config(&mut self, config: AudioConfig, suppress_hardware: bool) {
        self.config = config;
        if !config.enabled || suppress_hardware {
            self.stop_worker();
        } else if self.worker.is_none() {
            self.start_worker_if_available();
        }
    }

    #[allow(dead_code)]
    pub fn is_device_active(&self) -> bool {
        self.device_active
    }

    #[allow(dead_code)]
    pub fn queue_len(&self) -> usize {
        self.cmd_queue.len()
    }

    pub fn emit_cue(&mut self, kind: AudioCueKind, streak: u32) -> bool {
        if !self.config.enabled {
            return false;
        }
        let now = Instant::now();
        let is_hit_like = matches!(
            kind,
            AudioCueKind::Hit | AudioCueKind::Headshot | AudioCueKind::Kill
        );
        if is_hit_like {
            let safe_cd = if self.config.hit_sound_cooldown_secs.is_finite() {
                self.config.hit_sound_cooldown_secs.clamp(0.0, 60.0)
            } else {
                0.0
            };
            let cooldown = Duration::from_secs_f32(safe_cd);
            if let Some(prev) = self.last_hit_cue
                && now.duration_since(prev) < cooldown
            {
                return false;
            }
            self.last_hit_cue = Some(now);
        }

        let pitch_factor = if self.config.pace_based_pitch {
            semitone_pitch_factor(streak, self.config.pitch_scaling)
        } else {
            pitch_factor_for_streak(streak, self.config.pitch_scaling)
        };
        let _ = self.cmd_queue.push(AudioCmd {
            kind,
            pitch_factor: pitch_factor.clamp(0.5, 2.5),
            pan: 0.0,
            gain: 1.0,
        });
        true
    }

    pub fn emit_spatial_cue(&mut self, azimuth_rad: f32, distance_m: f32, is_behind: bool) -> bool {
        if !self.config.enabled {
            return false;
        }
        let pan = if azimuth_rad.is_finite() {
            azimuth_rad.sin().clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let safe_dist = if distance_m.is_finite() {
            distance_m.max(4.0)
        } else {
            12.0
        };
        let gain = (12.0 / safe_dist).clamp(0.25, 1.0);
        let pitch_factor = if is_behind { 0.85 } else { 1.0 };
        let _ = self.cmd_queue.push(AudioCmd {
            kind: AudioCueKind::SpatialPing,
            pitch_factor,
            pan,
            gain,
        });
        true
    }

    #[cfg(windows)]
    fn start_worker_if_available(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let cmd_queue = Arc::clone(&self.cmd_queue);
        let running = Arc::clone(&self.running);
        running.store(true, Ordering::Release);
        let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        if let Ok(handle) = std::thread::Builder::new()
            .name("aim_audio".to_string())
            .spawn(move || {
                audio_worker_thread(cmd_queue, running, init_tx);
            })
        {
            match init_rx.recv_timeout(Duration::from_millis(800)) {
                Ok(true) => {
                    self.device_active = true;
                    self.worker = Some(handle);
                }
                _ => {
                    self.running.store(false, Ordering::Release);
                    let _ = handle.join();
                    self.device_active = false;
                }
            }
        } else {
            self.running.store(false, Ordering::Release);
            self.device_active = false;
        }
    }

    #[cfg(not(windows))]
    fn start_worker_if_available(&mut self) {
        self.device_active = false;
    }

    fn stop_worker(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.device_active = false;
    }
}

impl Drop for AudioFeedback {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

#[cfg(windows)]
#[derive(Clone, Copy, Default)]
struct SynthVoice {
    phase: f32,
    phase_inc: f32,
    amp: f32,
    decay: f32,
    left_gain: f32,
    right_gain: f32,
}

#[cfg(windows)]
fn spawn_voice_for_cmd(voices: &mut [SynthVoice; 8], cmd: AudioCmd, sample_rate: f32) {
    let pitch = cmd.pitch_factor.clamp(0.5, 2.5);
    let (freq_hz, base_amp, decay) = match cmd.kind {
        AudioCueKind::Hit => (980.0 * pitch, 0.22, 0.9993),
        AudioCueKind::Headshot => (1480.0 * pitch, 0.28, 0.9994),
        AudioCueKind::Kill => (740.0 * pitch, 0.24, 0.9991),
        AudioCueKind::Spawn => (520.0, 0.12, 0.9988),
        AudioCueKind::Miss => (260.0, 0.10, 0.9984),
        AudioCueKind::CountdownTick => (620.0, 0.18, 0.9990),
        AudioCueKind::CountdownGo => (1240.0, 0.26, 0.9994),
        AudioCueKind::Reload => (420.0 * pitch, 0.16, 0.9989),
        AudioCueKind::MbsBad => (220.0, 0.18, 0.9987),
        AudioCueKind::MbsOkay => (660.0, 0.18, 0.9990),
        AudioCueKind::MbsGood => (1320.0, 0.22, 0.9993),
        AudioCueKind::SpatialPing => (880.0 * pitch, 0.24, 0.9991),
    };
    let angle = (cmd.pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    let gain = cmd.gain.clamp(0.0, 1.0);
    let slot = voices.iter().position(|v| v.amp < 0.002).unwrap_or(0);
    voices[slot] = SynthVoice {
        phase: 0.0,
        phase_inc: std::f32::consts::TAU * freq_hz / sample_rate.max(8000.0),
        amp: base_amp * gain,
        decay,
        left_gain: angle.cos(),
        right_gain: angle.sin(),
    };
}

#[cfg(windows)]
#[inline]
fn step_voices_stereo(voices: &mut [SynthVoice; 8]) -> (f32, f32) {
    let mut left = 0.0_f32;
    let mut right = 0.0_f32;
    for v in voices.iter_mut() {
        if v.amp > 0.0005 {
            let s = v.phase.sin() * v.amp;
            left += s * v.left_gain;
            right += s * v.right_gain;
            v.phase = (v.phase + v.phase_inc) % std::f32::consts::TAU;
            v.amp *= v.decay;
        } else {
            v.amp = 0.0;
        }
    }
    (left.clamp(-0.95, 0.95), right.clamp(-0.95, 0.95))
}

#[cfg(windows)]
fn audio_worker_thread(
    cmd_queue: Arc<SpscRing<AudioCmd, 64>>,
    running: Arc<AtomicBool>,
    init_tx: std::sync::mpsc::SyncSender<bool>,
) {
    if try_wasapi_audio_thread(&cmd_queue, &running, &init_tx) {
        return;
    }
    if running.load(Ordering::Acquire) {
        winmm_audio_thread(cmd_queue, running, init_tx);
    } else {
        let _ = init_tx.send(false);
    }
}

#[cfg(windows)]
fn try_wasapi_audio_thread(
    cmd_queue: &SpscRing<AudioCmd, 64>,
    running: &AtomicBool,
    init_tx: &std::sync::mpsc::SyncSender<bool>,
) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        IAudioClient3, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
        WAVEFORMATEXTENSIBLE, eConsole, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: windows::core::GUID =
        windows::core::GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            // SAFETY: balanced with `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() };
        }
    }

    // SAFETY: initialize MTA COM on the dedicated audio worker thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() {
        return false;
    }
    let _com = ComGuard;

    // SAFETY: instantiate system device enumerator and default render endpoint.
    let enumerator: IMMDeviceEnumerator =
        match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
            Ok(e) => e,
            Err(_) => return false,
        };
    let device = match unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(d) => d,
        Err(_) => return false,
    };
    let audio_client: IAudioClient3 = match unsafe { device.Activate(CLSCTX_ALL, None) } {
        Ok(c) => c,
        Err(_) => return false,
    };

    // Try 48kHz IEEE float stereo first; fall back to device mix format if needed.
    let preferred_fmt = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
        nChannels: 2,
        nSamplesPerSec: 48_000,
        nAvgBytesPerSec: 48_000 * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let mut closest_ptr: *mut WAVEFORMATEX = std::ptr::null_mut();
    // SAFETY: valid format pointer for `IsFormatSupported`.
    let pref_hr = unsafe {
        audio_client.IsFormatSupported(
            AUDCLNT_SHAREMODE_SHARED,
            &preferred_fmt,
            Some(&mut closest_ptr),
        )
    };
    if !closest_ptr.is_null() {
        // SAFETY: `IsFormatSupported` allocates `closest_ptr` with COM task allocator.
        unsafe { CoTaskMemFree(Some(closest_ptr as *const _)) };
    }

    let mix_ptr: *mut WAVEFORMATEX = if pref_hr.0 == 0 {
        std::ptr::null_mut()
    } else {
        match unsafe { audio_client.GetMixFormat() } {
            Ok(p) => p,
            Err(_) => return false,
        }
    };
    struct MixFmtGuard(*mut WAVEFORMATEX);
    impl Drop for MixFmtGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: allocated by `GetMixFormat`.
                unsafe { CoTaskMemFree(Some(self.0 as *const _)) };
            }
        }
    }
    let _mix_guard = MixFmtGuard(mix_ptr);

    let active_fmt_ptr: *const WAVEFORMATEX = if mix_ptr.is_null() {
        &preferred_fmt
    } else {
        mix_ptr
    };
    // SAFETY: `active_fmt_ptr` points to a valid `WAVEFORMATEX`.
    let active_fmt = unsafe { *active_fmt_ptr };
    if active_fmt.wBitsPerSample != 32
        || active_fmt.nChannels < 2
        || !matches!(
            active_fmt.wFormatTag,
            WAVE_FORMAT_IEEE_FLOAT | WAVE_FORMAT_EXTENSIBLE
        )
    {
        return false;
    }
    if active_fmt.wFormatTag == WAVE_FORMAT_EXTENSIBLE {
        if active_fmt.cbSize < 22 {
            return false;
        }
        // SAFETY: `cbSize >= 22` guarantees `active_fmt_ptr` spans a full `WAVEFORMATEXTENSIBLE`.
        let ext = unsafe { (active_fmt_ptr as *const WAVEFORMATEXTENSIBLE).read_unaligned() };
        let sub_format = ext.SubFormat;
        if sub_format != KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
            return false;
        }
    }

    let mut default_period = 0_u32;
    let mut fundamental_period = 0_u32;
    let mut min_period = 0_u32;
    let mut max_period = 0_u32;
    // SAFETY: valid pointers for engine periodicity query.
    if unsafe {
        audio_client.GetSharedModeEnginePeriod(
            active_fmt_ptr,
            &mut default_period,
            &mut fundamental_period,
            &mut min_period,
            &mut max_period,
        )
    }
    .is_err()
    {
        return false;
    }

    // SAFETY: initializes lowest-latency shared event-driven stream at `min_period`.
    if unsafe {
        audio_client.InitializeSharedAudioStream(
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            min_period,
            active_fmt_ptr,
            None,
        )
    }
    .is_err()
    {
        return false;
    }

    // SAFETY: creates auto-reset event handle for WASAPI buffer readiness notifications.
    let event = match unsafe { CreateEventW(None, false, false, None) } {
        Ok(e) => e,
        Err(_) => return false,
    };
    struct HandleGuard(windows::Win32::Foundation::HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            // SAFETY: owned Win32 event handle.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _event_guard = HandleGuard(event);

    // SAFETY: attaches event handle to WASAPI stream.
    if unsafe { audio_client.SetEventHandle(event) }.is_err() {
        return false;
    }
    let buffer_frames = match unsafe { audio_client.GetBufferSize() } {
        Ok(n) => n,
        Err(_) => return false,
    };
    let render_client: IAudioRenderClient = match unsafe { audio_client.GetService() } {
        Ok(r) => r,
        Err(_) => return false,
    };

    // Prime buffer with silence before starting.
    if let Ok(ptr) = unsafe { render_client.GetBuffer(buffer_frames) } {
        let total_bytes = buffer_frames as usize * active_fmt.nBlockAlign as usize;
        // SAFETY: `ptr` spans `buffer_frames` frames of `nBlockAlign` bytes.
        unsafe {
            std::ptr::write_bytes(ptr, 0, total_bytes);
            let _ = render_client.ReleaseBuffer(buffer_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32);
        }
    }

    if unsafe { audio_client.Start() }.is_err() {
        return false;
    }

    let _ = init_tx.send(true);

    let sample_rate = active_fmt.nSamplesPerSec as f32;
    let channels = active_fmt.nChannels as usize;
    let mut voices = [SynthVoice::default(); 8];

    while running.load(Ordering::Acquire) {
        // SAFETY: waits for WASAPI buffer event or 50ms timeout so shutdown stays responsive.
        let wait = unsafe { WaitForSingleObject(event, 50) };
        while let Some(cmd) = cmd_queue.pop() {
            spawn_voice_for_cmd(&mut voices, cmd, sample_rate);
        }
        if wait != WAIT_OBJECT_0 {
            continue;
        }
        let padding = match unsafe { audio_client.GetCurrentPadding() } {
            Ok(p) => p,
            Err(_) => break,
        };
        let avail_frames = buffer_frames.saturating_sub(padding);
        if avail_frames == 0 {
            continue;
        }
        let Ok(buf_ptr) = (unsafe { render_client.GetBuffer(avail_frames) }) else {
            break;
        };
        // SAFETY: `buf_ptr` is valid for `avail_frames * channels` f32 samples.
        let samples = unsafe {
            std::slice::from_raw_parts_mut(buf_ptr as *mut f32, avail_frames as usize * channels)
        };
        for frame in samples.chunks_exact_mut(channels) {
            let (l, r) = step_voices_stereo(&mut voices);
            frame[0] = l;
            frame[1] = r;
            for extra in &mut frame[2..] {
                *extra = 0.0;
            }
        }
        // SAFETY: releasing the exact `avail_frames` acquired above.
        if unsafe { render_client.ReleaseBuffer(avail_frames, 0) }.is_err() {
            break;
        }
    }

    // SAFETY: stop stream cleanly before dropping COM interfaces and event handle.
    unsafe {
        let _ = audio_client.Stop();
    }
    true
}

#[cfg(windows)]
mod winmm {
    use std::ffi::c_void;

    #[allow(clippy::upper_case_acronyms)]
    pub type HWAVEOUT = *mut c_void;
    pub const WAVE_FORMAT_PCM: u16 = 1;
    pub const WAVE_MAPPER: u32 = u32::MAX;
    pub const WHDR_DONE: u32 = 0x0000_0001;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct WaveFormatEx {
        pub w_format_tag: u16,
        pub n_channels: u16,
        pub n_samples_per_sec: u32,
        pub n_avg_bytes_per_sec: u32,
        pub n_block_align: u16,
        pub w_bits_per_sample: u16,
        pub cb_size: u16,
    }

    #[repr(C)]
    pub struct WaveHdr {
        pub lp_data: *mut i16,
        pub dw_buffer_length: u32,
        pub dw_bytes_recorded: u32,
        pub dw_user: usize,
        pub dw_flags: u32,
        pub dw_loops: u32,
        pub lp_next: *mut WaveHdr,
        pub reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn waveOutOpen(
            phwo: *mut HWAVEOUT,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        pub fn waveOutPrepareHeader(hwo: HWAVEOUT, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutWrite(hwo: HWAVEOUT, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutUnprepareHeader(hwo: HWAVEOUT, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutReset(hwo: HWAVEOUT) -> u32;
        pub fn waveOutClose(hwo: HWAVEOUT) -> u32;
    }
}

#[cfg(windows)]
fn winmm_audio_thread(
    cmd_queue: Arc<SpscRing<AudioCmd, 64>>,
    running: Arc<AtomicBool>,
    init_tx: std::sync::mpsc::SyncSender<bool>,
) {
    use std::ptr::null_mut;
    use winmm::*;

    const SAMPLE_RATE: u32 = 44_100;
    const BUF_FRAMES: usize = 512;
    const BUF_SAMPLES: usize = BUF_FRAMES * 2;
    const NUM_BUFS: usize = 3;

    let fmt = WaveFormatEx {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: 2,
        n_samples_per_sec: SAMPLE_RATE,
        n_avg_bytes_per_sec: SAMPLE_RATE * 4,
        n_block_align: 4,
        w_bits_per_sample: 16,
        cb_size: 0,
    };

    let mut hwo: HWAVEOUT = null_mut();
    // SAFETY: valid WaveFormatEx pointer, polling mode (callback = 0)
    let open_res = unsafe { waveOutOpen(&mut hwo, WAVE_MAPPER, &fmt, 0, 0, 0) };
    if open_res != 0 || hwo.is_null() {
        let _ = init_tx.send(false);
        return;
    }
    let _ = init_tx.send(true);

    let mut pcm_bufs = [[0_i16; BUF_SAMPLES]; NUM_BUFS];
    let mut headers: [WaveHdr; NUM_BUFS] = std::array::from_fn(|i| WaveHdr {
        lp_data: pcm_bufs[i].as_mut_ptr(),
        dw_buffer_length: (BUF_SAMPLES * 2) as u32,
        dw_bytes_recorded: 0,
        dw_user: 0,
        dw_flags: 0,
        dw_loops: 0,
        lp_next: null_mut(),
        reserved: 0,
    });

    let hdr_size = std::mem::size_of::<WaveHdr>() as u32;
    for hdr in &mut headers {
        // SAFETY: header and pinned pcm_bufs live for the entire function scope.
        unsafe {
            waveOutPrepareHeader(hwo, hdr as *mut WaveHdr, hdr_size);
            waveOutWrite(hwo, hdr as *mut WaveHdr, hdr_size);
        }
    }

    let mut voices = [SynthVoice::default(); 8];

    while running.load(Ordering::Acquire) {
        while let Some(cmd) = cmd_queue.pop() {
            spawn_voice_for_cmd(&mut voices, cmd, SAMPLE_RATE as f32);
        }

        let mut submitted_any = false;
        for (idx, hdr) in headers.iter_mut().enumerate() {
            if (hdr.dw_flags & WHDR_DONE) != 0 {
                for frame in pcm_bufs[idx].as_chunks_mut::<2>().0 {
                    let (l, r) = step_voices_stereo(&mut voices);
                    frame[0] = (l * i16::MAX as f32) as i16;
                    frame[1] = (r * i16::MAX as f32) as i16;
                }
                // SAFETY: header stays prepared and pcm_bufs stays alive until waveOutReset/Close.
                unsafe {
                    waveOutWrite(hwo, hdr as *mut WaveHdr, hdr_size);
                }
                submitted_any = true;
            }
        }
        if !submitted_any {
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    // SAFETY: stop playback and unprepare before pcm_bufs/headers drop.
    unsafe {
        waveOutReset(hwo);
        for hdr in &mut headers {
            waveOutUnprepareHeader(hwo, hdr as *mut WaveHdr, hdr_size);
        }
        waveOutClose(hwo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_cooldown_pitch_scaling_and_headless_noop() {
        assert!((pitch_factor_for_streak(0, true) - 1.0).abs() < 1e-6);
        assert!(pitch_factor_for_streak(5, true) > 1.1);
        assert_eq!(pitch_factor_for_streak(10, false), 1.0);
        assert!((semitone_pitch_factor(12, true) - std::f32::consts::SQRT_2).abs() < 1e-5);
        assert_eq!(semitone_pitch_factor(12, false), 1.0);

        // Disabled/headless audio never spawns worker thread
        let mut audio_off = AudioFeedback::new(
            AudioConfig {
                enabled: false,
                hit_sound_cooldown_secs: 0.05,
                pitch_scaling: true,
                pace_based_pitch: true,
            },
            true,
        );
        assert!(!audio_off.is_device_active());
        assert!(!audio_off.emit_cue(AudioCueKind::Hit, 1));
        assert!(!audio_off.emit_spatial_cue(0.5, 10.0, false));

        // Enabled + suppress_hardware (CI/scripted mode) still tracks cues/cooldown safely with zero threads
        let mut audio_suppressed = AudioFeedback::new(
            AudioConfig {
                enabled: true,
                hit_sound_cooldown_secs: 1.0,
                pitch_scaling: true,
                pace_based_pitch: true,
            },
            true,
        );
        assert!(!audio_suppressed.is_device_active());
        assert!(audio_suppressed.emit_cue(AudioCueKind::Headshot, 2));
        // Immediate second hit within 1.0s cooldown is suppressed
        assert!(!audio_suppressed.emit_cue(AudioCueKind::Hit, 3));
        // Non-hit cues bypass hit cooldown
        assert!(audio_suppressed.emit_cue(AudioCueKind::Spawn, 0));
        // Spatial cues push onto lock-free SPSC command ring with stereo pan
        assert!(audio_suppressed.emit_spatial_cue(std::f32::consts::FRAC_PI_2, 12.0, false));
        assert_eq!(audio_suppressed.queue_len(), 3);

        let c0 = audio_suppressed.cmd_queue.pop().unwrap();
        assert_eq!(c0.kind, AudioCueKind::Headshot);
        let c1 = audio_suppressed.cmd_queue.pop().unwrap();
        assert_eq!(c1.kind, AudioCueKind::Spawn);
        let c2 = audio_suppressed.cmd_queue.pop().unwrap();
        assert_eq!(c2.kind, AudioCueKind::SpatialPing);
        assert!((c2.pan - 1.0).abs() < 1e-5);
        assert!((c2.gain - 1.0).abs() < 1e-5);
    }

    #[test]
    fn decode_wav_mono_f32_parses_pcm16_stereo_and_rejects_bad_headers() {
        // Minimal 2-frame stereo 16-bit PCM WAV: frame0 = (+16384, 0), frame1 = (-16384, -16384)
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + 8_u32).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&2_u16.to_le_bytes()); // stereo
        wav.extend_from_slice(&48_000_u32.to_le_bytes());
        wav.extend_from_slice(&(48_000 * 4_u32).to_le_bytes());
        wav.extend_from_slice(&4_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&8_u32.to_le_bytes());
        wav.extend_from_slice(&16384_i16.to_le_bytes());
        wav.extend_from_slice(&0_i16.to_le_bytes());
        wav.extend_from_slice(&(-16384_i16).to_le_bytes());
        wav.extend_from_slice(&(-16384_i16).to_le_bytes());

        let decoded = decode_wav_mono_f32(&wav).expect("valid wav");
        assert_eq!(decoded.len(), 2);
        assert!((decoded[0] - 0.25).abs() < 1e-4);
        assert!((decoded[1] + 0.5).abs() < 1e-4);
        assert!((sample_linear(&decoded, 0.5) - (-0.125)).abs() < 1e-4);

        assert!(decode_wav_mono_f32(b"NOT_A_WAV").is_none());
        assert!(decode_wav_mono_f32(&wav[..20]).is_none());
    }
}
