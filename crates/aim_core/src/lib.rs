//! Pure, zero-GPU deterministic aim-training core library.
//!
//! Clean-room Rust implementation of sensitivity conversions, first-person camera math,
//! analytical ray-collider hit detection, training scenarios, and fixed-capacity telemetry.
//! Aim Lab-aligned schemas and KovaaK's-inspired presets are clean-room implementations
//! documented in `docs/CLEAN_ROOM_PROVENANCE.md`.

pub mod benchmarks;
pub mod camera;
pub mod drills;
pub mod dsp;
pub mod formats;
pub mod history;
pub mod hit;
pub mod movement;
pub mod peek;
pub mod physics;
pub mod profile;
pub mod replay;
pub mod scenario;
pub mod scenario_history;
pub mod sens_finder;
pub mod sensitivity;
pub mod telemetry;
pub mod weapon;
