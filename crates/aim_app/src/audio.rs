//! Lightweight zero-dependency synthesized audio feedback via Windows `winmm` `waveOut`.
//!
//! Uses a lock-free `AtomicU64` cue slot on the main thread (`< 20 ns` publish, zero allocations)
//! and an 8-voice damped-sine mixer on a dedicated background thread when active.
//! In `--scripted-run`, `--no-audio`, or headless environments without an audio device,
//! degrades silently to a no-op with zero threads spawned.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioConfig {
    pub enabled: bool,
    pub hit_sound_cooldown_secs: f32,
    pub pitch_scaling: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hit_sound_cooldown_secs: 0.025,
            pitch_scaling: true,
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

fn pack_cue(kind: AudioCueKind, pitch_cents: u16, seq: u32) -> u64 {
    ((kind as u64) << 48) | ((pitch_cents as u64) << 32) | (seq as u64)
}

#[cfg(windows)]
fn unpack_cue(packed: u64) -> (u16, f32, u32) {
    let kind = ((packed >> 48) & 0xffff) as u16;
    let cents = ((packed >> 32) & 0xffff) as u16;
    let seq = (packed & 0xffff_ffff) as u32;
    let pitch = (cents as f32 / 1000.0).clamp(0.5, 2.5);
    (kind, pitch, seq)
}

pub struct AudioFeedback {
    config: AudioConfig,
    cue_slot: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
    seq: u32,
    last_hit_cue: Option<Instant>,
    worker: Option<JoinHandle<()>>,
    device_active: bool,
}

impl AudioFeedback {
    pub fn new(config: AudioConfig, suppress_hardware: bool) -> Self {
        let cue_slot = Arc::new(AtomicU64::new(0));
        let running = Arc::new(AtomicBool::new(false));
        let mut feedback = Self {
            config,
            cue_slot,
            running,
            seq: 1,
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

        let pitch = pitch_factor_for_streak(streak, self.config.pitch_scaling);
        let pitch_cents = (pitch * 1000.0).round().clamp(500.0, 2500.0) as u16;
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1).max(1);
        self.cue_slot
            .store(pack_cue(kind, pitch_cents, seq), Ordering::Release);
        true
    }

    #[cfg(windows)]
    fn start_worker_if_available(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let cue_slot = Arc::clone(&self.cue_slot);
        let running = Arc::clone(&self.running);
        running.store(true, Ordering::Release);
        let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<bool>(1);
        if let Ok(handle) = std::thread::Builder::new()
            .name("aim_audio".to_string())
            .spawn(move || {
                winmm_audio_thread(cue_slot, running, init_tx);
            })
        {
            match init_rx.recv_timeout(Duration::from_millis(500)) {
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
#[derive(Clone, Copy, Default)]
struct SynthVoice {
    phase: f32,
    phase_inc: f32,
    amp: f32,
    decay: f32,
}

#[cfg(windows)]
fn spawn_voice_for_cue(voices: &mut [SynthVoice; 8], kind: u16, pitch: f32, sample_rate: f32) {
    let (freq_hz, amp, decay) = match kind {
        1 => (980.0 * pitch, 0.22, 0.9993),  // Hit: crisp high ping
        2 => (1480.0 * pitch, 0.28, 0.9994), // Headshot: bright dink
        3 => (740.0 * pitch, 0.24, 0.9991),  // Kill: resonant chime
        4 => (520.0, 0.12, 0.9988),          // Spawn: soft low blip
        5 => (260.0, 0.10, 0.9984),          // Miss: muted click
        6 => (620.0, 0.18, 0.9990),          // CountdownTick: crisp beat
        7 => (1240.0, 0.26, 0.9994),         // CountdownGo: bright start chime
        _ => (260.0, 0.10, 0.9984),
    };
    let slot = voices.iter().position(|v| v.amp < 0.002).unwrap_or(0);
    voices[slot] = SynthVoice {
        phase: 0.0,
        phase_inc: std::f32::consts::TAU * freq_hz / sample_rate,
        amp,
        decay,
    };
}

#[cfg(windows)]
fn winmm_audio_thread(
    cue_slot: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
    init_tx: std::sync::mpsc::SyncSender<bool>,
) {
    use std::ptr::null_mut;
    use winmm::*;

    const SAMPLE_RATE: u32 = 44_100;
    const BUF_SAMPLES: usize = 512;
    const NUM_BUFS: usize = 3;

    let fmt = WaveFormatEx {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: 1,
        n_samples_per_sec: SAMPLE_RATE,
        n_avg_bytes_per_sec: SAMPLE_RATE * 2,
        n_block_align: 2,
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
    let mut last_seq = 0_u32;

    while running.load(Ordering::Acquire) {
        let packed = cue_slot.load(Ordering::Acquire);
        if packed != 0 {
            let (kind, pitch, seq) = unpack_cue(packed);
            if seq != last_seq {
                last_seq = seq;
                spawn_voice_for_cue(&mut voices, kind, pitch, SAMPLE_RATE as f32);
            }
        }

        let mut submitted_any = false;
        for (idx, hdr) in headers.iter_mut().enumerate() {
            if (hdr.dw_flags & WHDR_DONE) != 0 {
                for sample in &mut pcm_bufs[idx] {
                    let mut mix = 0.0_f32;
                    for v in &mut voices {
                        if v.amp > 0.0005 {
                            mix += v.phase.sin() * v.amp;
                            v.phase = (v.phase + v.phase_inc) % std::f32::consts::TAU;
                            v.amp *= v.decay;
                        } else {
                            v.amp = 0.0;
                        }
                    }
                    *sample = (mix.clamp(-0.95, 0.95) * i16::MAX as f32) as i16;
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

        // Disabled/headless audio never spawns worker thread
        let mut audio_off = AudioFeedback::new(
            AudioConfig {
                enabled: false,
                hit_sound_cooldown_secs: 0.05,
                pitch_scaling: true,
            },
            true,
        );
        assert!(!audio_off.is_device_active());
        assert!(!audio_off.emit_cue(AudioCueKind::Hit, 1));

        // Enabled + suppress_hardware (CI/scripted mode) still tracks cues/cooldown safely with zero threads
        let mut audio_suppressed = AudioFeedback::new(
            AudioConfig {
                enabled: true,
                hit_sound_cooldown_secs: 1.0,
                pitch_scaling: true,
            },
            true,
        );
        assert!(!audio_suppressed.is_device_active());
        assert!(audio_suppressed.emit_cue(AudioCueKind::Headshot, 2));
        // Immediate second hit within 1.0s cooldown is suppressed
        assert!(!audio_suppressed.emit_cue(AudioCueKind::Hit, 3));
        // Non-hit cues bypass hit cooldown
        assert!(audio_suppressed.emit_cue(AudioCueKind::Spawn, 0));
    }
}
