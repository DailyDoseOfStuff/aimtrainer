//! Pure, zero-GPU deterministic aim-training core library.
//!
//! Clean-room Rust implementation of sensitivity conversions, first-person camera math,
//! analytical ray-collider hit detection, training scenarios, and fixed-capacity telemetry.
//! Aim Lab-aligned schemas and KovaaK's-inspired presets are clean-room implementations
//! documented in `docs/CLEAN_ROOM_PROVENANCE.md`.

pub mod camera;
pub mod hit;
pub mod scenario;
pub mod sens_finder;
pub mod sensitivity;
pub mod telemetry;
