# A1: build, lint and test baseline (Windows, Dec 13 2026)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: fails on one lint, `crates/aim_render/src/renderer.rs:4481` (`chunks_exact_to_as_chunks`). Re-run after fixing: a failing crate can hide later errors.
- Workspace tests (excluding e2e): aim_core 153/153, aim_app 81/82, aim_render 31/31.
  - `raw_input::tests::raw_input_manager_disabled_spawns_nothing_and_enabled_drops_cleanly` fails at `raw_input.rs:719`. Known; cloud runs skipped it.
  - `scene_core_zero_cpu_mesh_mirrors...` failed once in a parallel run and passes alone (GPU contention, not a bug).
- e2e: 138/138 (17 lib, 53 tier1, 39 tier2, 16 tier3, 9 tier4, 4 tier5).
- Release build succeeds.
