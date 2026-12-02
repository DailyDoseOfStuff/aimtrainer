use std::env;
use std::path::{Path, PathBuf};

/// Resolves the target binary path given an optional `AIMTRAINER_BIN` value.
pub fn resolve_binary_path_with_env(override_bin: Option<&str>) -> PathBuf {
    if let Some(val) = override_bin {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("target")
        .join("release")
        .join("aimtrainer.exe")
}

/// Resolves `AIMTRAINER_BIN` (if non-empty) or `<CARGO_MANIFEST_DIR>/../target/release/aimtrainer.exe`.
pub fn resolve_binary_path() -> PathBuf {
    let env_val = env::var("AIMTRAINER_BIN").ok();
    resolve_binary_path_with_env(env_val.as_deref())
}

/// Validates that `path` points to an existing regular binary file.
pub fn require_binary_at(path: &Path) -> Result<PathBuf, String> {
    if path.is_file() {
        Ok(path.to_path_buf())
    } else {
        Err(format!(
            "E2E binary missing at {}. Run 'cargo build --release' in the repo root or set AIMTRAINER_BIN.",
            path.display()
        ))
    }
}

/// Resolves `aimtrainer.exe` and panics loudly if it does not exist.
/// Never silently skips tests when the binary is absent.
pub fn require_binary() -> PathBuf {
    let path = resolve_binary_path();
    match require_binary_at(&path) {
        Ok(p) => p,
        Err(msg) => panic!("{msg}"),
    }
}
