use aim_core::scenario::{ScenarioConfig, ScenarioKind};
use aim_core::sensitivity::{GameId, R6S_DEFAULT_MULTIPLIER, SensitivityConfig};
use aim_render::{BackendPreference, PresentModePreference, RendererConfig};
use serde::Deserialize;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CliMode {
    #[default]
    Run,
    ListGames,
    EvalSensJson,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScriptedProfile {
    #[default]
    AimHits,
    Mixed,
    MissOnly,
    SensSweep,
    RapidTurn,
}

impl ScriptedProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AimHits => "aim-hits",
            Self::Mixed => "mixed",
            Self::MissOnly => "miss-only",
            Self::SensSweep => "sens-sweep",
            Self::RapidTurn => "rapid-turn",
        }
    }
}

impl fmt::Display for ScriptedProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ScriptedProfile {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "aim-hits" | "aim_hits" => Ok(Self::AimHits),
            "mixed" => Ok(Self::Mixed),
            "miss-only" | "miss_only" => Ok(Self::MissOnly),
            "sens-sweep" | "sens_sweep" => Ok(Self::SensSweep),
            "rapid-turn" | "rapid_turn" => Ok(Self::RapidTurn),
            _ => Err(format!("unknown scripted profile: '{s}'")),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileConfig {
    pub game: Option<String>,
    pub in_game_sens: Option<f64>,
    pub dpi: Option<f64>,
    pub r6_multiplier: Option<f64>,
    pub fov_deg: Option<f64>,
    pub invert_y: Option<bool>,
    pub scenario: Option<String>,
    pub duration_secs: Option<f64>,
    pub seed: Option<u64>,
    pub present_mode: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct CliOverrides {
    mode: CliMode,
    game: Option<String>,
    in_game_sens: Option<f64>,
    dpi: Option<f64>,
    r6_multiplier: Option<f64>,
    fov_deg: Option<f64>,
    invert_y: Option<bool>,
    scenario: Option<String>,
    duration_secs: Option<f64>,
    seed: Option<u64>,
    present_mode: Option<String>,
    backend: Option<BackendPreference>,
    force_warp: bool,
    width: Option<u32>,
    height: Option<u32>,
    config_path: Option<PathBuf>,
    telemetry_json: Option<PathBuf>,
    scripted_run: bool,
    scripted_profile: Option<ScriptedProfile>,
    dx: Option<f64>,
    dy: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub mode: CliMode,
    pub sensitivity: SensitivityConfig,
    pub r6_multiplier: f64,
    pub scenario: ScenarioConfig,
    pub renderer: RendererConfig,
    pub window_width: u32,
    pub window_height: u32,
    pub scripted_run: bool,
    pub scripted_profile: ScriptedProfile,
    pub telemetry_json: Option<PathBuf>,
    pub dx: f64,
    pub dy: f64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            mode: CliMode::Run,
            sensitivity: SensitivityConfig::default(),
            r6_multiplier: R6S_DEFAULT_MULTIPLIER,
            scenario: ScenarioConfig::default(),
            renderer: RendererConfig::default(),
            window_width: 1280,
            window_height: 720,
            scripted_run: false,
            scripted_profile: ScriptedProfile::AimHits,
            telemetry_json: None,
            dx: 0.0,
            dy: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl From<String> for ConfigError {
    fn from(value: String) -> Self {
        Self(value)
    }
}

pub fn parse_present_mode(s: &str) -> Result<PresentModePreference, ConfigError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "immediate" => Ok(PresentModePreference::Immediate),
        "mailbox" => Ok(PresentModePreference::Mailbox),
        "fifo" => Ok(PresentModePreference::Fifo),
        _ => Err(ConfigError(format!(
            "unknown present mode '{s}': expected immediate, mailbox, or fifo"
        ))),
    }
}

pub fn parse_backend(s: &str) -> Result<BackendPreference, ConfigError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(BackendPreference::Auto),
        "dx12" => Ok(BackendPreference::Dx12),
        "vulkan" | "vk" => Ok(BackendPreference::Vulkan),
        _ => Err(ConfigError(format!(
            "unknown backend '{s}': expected auto, dx12, or vulkan"
        ))),
    }
}

pub fn present_mode_str(mode: wgpu::PresentMode) -> &'static str {
    match mode {
        wgpu::PresentMode::Immediate => "immediate",
        wgpu::PresentMode::Mailbox => "mailbox",
        wgpu::PresentMode::Fifo => "fifo",
        wgpu::PresentMode::FifoRelaxed => "fifo_relaxed",
        wgpu::PresentMode::AutoVsync => "auto_vsync",
        wgpu::PresentMode::AutoNoVsync => "auto_no_vsync",
    }
}

pub fn help_text() -> &'static str {
    "aimtrainer - Low-latency 3D first-person aim trainer\n\
     \n\
     USAGE:\n\
       aimtrainer [OPTIONS]\n\
     \n\
     OPTIONS:\n\
       --game <valorant|overwatch|cs2|apex|quake|cod|fortnite|r6s|raw>  Game sensitivity preset (default: valorant)\n\
       --sens <f64>                  In-game sensitivity (default: 0.35)\n\
       --dpi <f64>                   Mouse DPI (default: 800.0)\n\
       --r6-multiplier <f64>         R6 Siege MouseSensitivityMultiplierUnit (default: 0.02)\n\
       --fov <f64>                   Horizontal 16:9 FOV in degrees (default: 103.0)\n\
       --invert-y                    Invert vertical mouse pitch\n\
       --scenario <gridshot|flick|microshot|tracking>  Training scenario (default: gridshot)\n\
       --duration <f64>              Scenario duration in seconds (default: 30.0)\n\
       --seed <u64>                  Deterministic RNG seed (default: 42)\n\
       --present-mode <immediate|mailbox|fifo>         Swapchain present mode (default: immediate)\n\
       --backend <auto|dx12|vulkan>  Graphics backend preference (default: auto)\n\
       --force-warp                  Force WARP software adapter fallback\n\
       --width <u32>                 Window width (default: 1280)\n\
       --height <u32>                Window height (default: 720)\n\
       --config <path>               Optional JSON configuration file\n\
       --telemetry-json <path>       Write run stats and latency/memory telemetry JSON on exit\n\
       --scripted-run                Run real GPU window with deterministic scripted input\n\
       --scripted-profile <aim-hits|mixed|miss-only|sens-sweep|rapid-turn>  Scripted profile (default: aim-hits)\n\
       --list-games                  Print supported game presets and conversion factors as JSON\n\
       --eval-sens-json              Evaluate sensitivity + camera delta and print JSON\n\
       --dx <f64>                    Mouse X counts for --eval-sens-json (default: 0.0)\n\
       --dy <f64>                    Mouse Y counts for --eval-sens-json (default: 0.0)\n\
       -h, --help                    Print this help message"
}

fn take_flag_value<'a>(
    flag: &str,
    inline_val: Option<&'a str>,
    args: &'a [String],
    idx: &mut usize,
) -> Result<&'a str, ConfigError> {
    if let Some(v) = inline_val {
        if v.is_empty() {
            return Err(ConfigError(format!("missing value for '{flag}'")));
        }
        return Ok(v);
    }
    if *idx + 1 >= args.len() {
        return Err(ConfigError(format!("missing value for '{flag}'")));
    }
    *idx += 1;
    Ok(args[*idx].as_str())
}

fn parse_f64_arg(flag: &str, val: &str) -> Result<f64, ConfigError> {
    val.trim()
        .parse::<f64>()
        .map_err(|_| ConfigError(format!("invalid numeric value '{val}' for '{flag}'")))
}

fn parse_u64_arg(flag: &str, val: &str) -> Result<u64, ConfigError> {
    val.trim()
        .parse::<u64>()
        .map_err(|_| ConfigError(format!("invalid integer value '{val}' for '{flag}'")))
}

fn parse_u32_arg(flag: &str, val: &str) -> Result<u32, ConfigError> {
    val.trim()
        .parse::<u32>()
        .map_err(|_| ConfigError(format!("invalid integer value '{val}' for '{flag}'")))
}

fn parse_cli_args(args: &[String]) -> Result<CliOverrides, ConfigError> {
    let mut out = CliOverrides::default();
    let mut i = 0_usize;
    while i < args.len() {
        let raw = &args[i];
        if raw == "-h" || raw == "--help" {
            out.mode = CliMode::Help;
            i += 1;
            continue;
        }
        if !raw.starts_with("--") {
            return Err(ConfigError(format!(
                "unexpected argument '{raw}' (expected --flag)"
            )));
        }
        let (flag, inline_val) = match raw.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (raw.as_str(), None),
        };

        match flag {
            "--list-games" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                if out.mode == CliMode::Run {
                    out.mode = CliMode::ListGames;
                }
            }
            "--eval-sens-json" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                if out.mode == CliMode::Run {
                    out.mode = CliMode::EvalSensJson;
                }
            }
            "--scripted-run" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                out.scripted_run = true;
            }
            "--force-warp" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                out.force_warp = true;
            }
            "--invert-y" => match inline_val {
                None => out.invert_y = Some(true),
                Some(v) => {
                    let b = match v.trim().to_ascii_lowercase().as_str() {
                        "true" | "1" => true,
                        "false" | "0" => false,
                        _ => {
                            return Err(ConfigError(format!(
                                "invalid boolean value '{v}' for '--invert-y'"
                            )));
                        }
                    };
                    out.invert_y = Some(b);
                }
            },
            "--game" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.game = Some(v.to_string());
            }
            "--sens" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.in_game_sens = Some(parse_f64_arg(flag, v)?);
            }
            "--dpi" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.dpi = Some(parse_f64_arg(flag, v)?);
            }
            "--r6-multiplier" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.r6_multiplier = Some(parse_f64_arg(flag, v)?);
            }
            "--fov" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.fov_deg = Some(parse_f64_arg(flag, v)?);
            }
            "--scenario" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.scenario = Some(v.to_string());
            }
            "--duration" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.duration_secs = Some(parse_f64_arg(flag, v)?);
            }
            "--seed" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.seed = Some(parse_u64_arg(flag, v)?);
            }
            "--present-mode" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.present_mode = Some(v.to_string());
            }
            "--backend" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.backend = Some(parse_backend(v)?);
            }
            "--width" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.width = Some(parse_u32_arg(flag, v)?);
            }
            "--height" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.height = Some(parse_u32_arg(flag, v)?);
            }
            "--config" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.config_path = Some(PathBuf::from(v));
            }
            "--telemetry-json" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.telemetry_json = Some(PathBuf::from(v));
            }
            "--scripted-profile" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                let profile = ScriptedProfile::from_str(v).map_err(ConfigError)?;
                out.scripted_profile = Some(profile);
            }
            "--dx" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.dx = Some(parse_f64_arg(flag, v)?);
            }
            "--dy" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.dy = Some(parse_f64_arg(flag, v)?);
            }
            _ => return Err(ConfigError(format!("unknown flag '{flag}'"))),
        }

        i += 1;
    }
    Ok(out)
}

pub fn parse_file_config_str(raw: &str, source_label: &str) -> Result<FileConfig, ConfigError> {
    if raw.trim().is_empty() {
        return Err(ConfigError(format!("config file '{source_label}' is empty")));
    }
    let val: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| ConfigError(format!("invalid JSON in '{source_label}': {e}")))?;
    let Some(obj) = val.as_object() else {
        return Err(ConfigError(format!(
            "config file '{source_label}' must contain a JSON object"
        )));
    };
    if obj.is_empty() {
        return Err(ConfigError(format!(
            "config file '{source_label}' is an empty JSON object ({{}})"
        )));
    }
    serde_json::from_value::<FileConfig>(val)
        .map_err(|e| ConfigError(format!("invalid config fields in '{source_label}': {e}")))
}

pub fn load_file_config(path: &Path) -> Result<FileConfig, ConfigError> {
    let raw = fs::read_to_string(path)
        .map_err(|e| ConfigError(format!("failed to read config '{}': {e}", path.display())))?;
    parse_file_config_str(&raw, &path.display().to_string())
}

pub fn parse_and_load(args: &[String]) -> Result<AppConfig, ConfigError> {
    parse_and_load_with_loader(args, load_file_config)
}

fn parse_and_load_with_loader(
    args: &[String],
    load_cfg: impl FnOnce(&Path) -> Result<FileConfig, ConfigError>,
) -> Result<AppConfig, ConfigError> {
    let cli = parse_cli_args(args)?;
    if cli.mode == CliMode::Help || cli.mode == CliMode::ListGames {
        return Ok(AppConfig {
            mode: cli.mode,
            ..AppConfig::default()
        });
    }

    let file = match cli.config_path.as_deref() {
        Some(path) => load_cfg(path)?,
        None => FileConfig::default(),
    };

    let default_sens = SensitivityConfig::default();
    let default_scenario = ScenarioConfig::default();

    let game_str = cli
        .game
        .or(file.game)
        .unwrap_or_else(|| default_sens.game.cli_name().to_string());
    let in_game_sens = cli
        .in_game_sens
        .or(file.in_game_sens)
        .unwrap_or(default_sens.in_game_sens);
    let dpi = cli.dpi.or(file.dpi).unwrap_or(default_sens.dpi);
    let r6_multiplier = cli
        .r6_multiplier
        .or(file.r6_multiplier)
        .unwrap_or(R6S_DEFAULT_MULTIPLIER);
    let fov_deg = cli.fov_deg.or(file.fov_deg).unwrap_or(default_sens.fov_deg);
    let invert_y = cli
        .invert_y
        .or(file.invert_y)
        .unwrap_or(default_sens.invert_y);

    if !r6_multiplier.is_finite() || r6_multiplier <= 0.0 {
        return Err(ConfigError(format!(
            "invalid R6S multiplier {r6_multiplier}: must be finite and > 0"
        )));
    }

    let game = GameId::parse_cli(&game_str, Some(r6_multiplier))
        .map_err(|e| ConfigError(e.to_string()))?;
    let sensitivity = SensitivityConfig::try_new(game, in_game_sens, dpi, fov_deg, invert_y)
        .map_err(|e| ConfigError(e.to_string()))?;

    let scenario_kind = match cli.scenario.or(file.scenario) {
        Some(s) => ScenarioKind::from_str(&s).map_err(ConfigError)?,
        None => default_scenario.kind,
    };
    let duration_secs = cli
        .duration_secs
        .or(file.duration_secs)
        .unwrap_or(default_scenario.duration_secs);
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return Err(ConfigError(format!(
            "invalid duration {duration_secs}: must be finite and > 0"
        )));
    }
    let seed = cli.seed.or(file.seed).unwrap_or(default_scenario.seed);

    let present_mode = match cli.present_mode.or(file.present_mode) {
        Some(s) => parse_present_mode(&s)?,
        None => PresentModePreference::Immediate,
    };

    let dx = cli.dx.unwrap_or(0.0);
    let dy = cli.dy.unwrap_or(0.0);
    if !dx.is_finite() || !dy.is_finite() {
        return Err(ConfigError(format!(
            "invalid mouse delta ({dx}, {dy}): must be finite"
        )));
    }

    let window_width = cli.width.unwrap_or(1280);
    let window_height = cli.height.unwrap_or(720);
    if window_width == 0 || window_height == 0 {
        return Err(ConfigError(format!(
            "invalid window dimensions {window_width}x{window_height}: must be > 0"
        )));
    }

    let renderer = RendererConfig {
        backend: cli.backend.unwrap_or(BackendPreference::Auto),
        present_mode,
        max_frame_latency: 1,
        force_fallback_adapter: cli.force_warp,
    };

    Ok(AppConfig {
        mode: cli.mode,
        sensitivity,
        r6_multiplier,
        scenario: ScenarioConfig {
            kind: scenario_kind,
            duration_secs,
            seed,
        },
        renderer,
        window_width,
        window_height,
        scripted_run: cli.scripted_run,
        scripted_profile: cli.scripted_profile.unwrap_or(ScriptedProfile::AimHits),
        telemetry_json: cli.telemetry_json,
        dx,
        dy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn defaults_and_equals_syntax_and_negative_numbers() {
        let def = parse_and_load(&[]).unwrap();
        assert_eq!(def.mode, CliMode::Run);
        assert_eq!(def.sensitivity.game, GameId::Valorant);
        assert_eq!(def.sensitivity.in_game_sens, 0.35);
        assert_eq!(def.sensitivity.dpi, 800.0);
        assert_eq!(def.sensitivity.fov_deg, 103.0);
        assert!(!def.sensitivity.invert_y);
        assert_eq!(def.scenario.kind, ScenarioKind::Gridshot);
        assert_eq!(def.scenario.duration_secs, 30.0);
        assert_eq!(def.scenario.seed, 42);
        assert_eq!(def.renderer.present_mode, PresentModePreference::Immediate);
        assert_eq!(def.scripted_profile, ScriptedProfile::AimHits);

        let neg = parse_and_load(&args(&[
            "--eval-sens-json",
            "--game=overwatch",
            "--sens",
            "4.25",
            "--dpi=1600",
            "--dx",
            "-500",
            "--dy=-50.5",
            "--invert-y",
        ]))
        .unwrap();
        assert_eq!(neg.mode, CliMode::EvalSensJson);
        assert_eq!(neg.sensitivity.game, GameId::Overwatch);
        assert_eq!(neg.sensitivity.in_game_sens, 4.25);
        assert_eq!(neg.sensitivity.dpi, 1600.0);
        assert!(neg.sensitivity.invert_y);
        assert_eq!(neg.dx, -500.0);
        assert_eq!(neg.dy, -50.5);
    }

    #[test]
    fn config_precedence_and_r6_multiplier_cross_merge() {
        let json = r#"{
            "game": "r6s",
            "in_game_sens": 36.0,
            "dpi": 400.0,
            "r6_multiplier": 0.02,
            "fov_deg": 90.0,
            "invert_y": true,
            "scenario": "microshot",
            "duration_secs": 5.0,
            "seed": 99,
            "present_mode": "fifo"
        }"#;

        // File config + CLI override of --r6-multiplier and --present-mode
        let cfg = parse_and_load_with_loader(
            &args(&[
                "--config",
                "virtual_cfg.json",
                "--r6-multiplier",
                "0.00223",
                "--present-mode",
                "mailbox",
                "--duration",
                "2.5",
            ]),
            |p| parse_file_config_str(json, &p.display().to_string()),
        )
        .unwrap();

        assert_eq!(
            cfg.sensitivity.game,
            GameId::RainbowSixSiege { multiplier: 0.00223 }
        );
        assert_eq!(cfg.sensitivity.in_game_sens, 36.0);
        assert_eq!(cfg.sensitivity.dpi, 400.0);
        assert_eq!(cfg.sensitivity.fov_deg, 90.0);
        assert!(cfg.sensitivity.invert_y);
        assert_eq!(cfg.scenario.kind, ScenarioKind::Microshot);
        assert_eq!(cfg.scenario.duration_secs, 2.5);
        assert_eq!(cfg.scenario.seed, 99);
        assert_eq!(cfg.renderer.present_mode, PresentModePreference::Mailbox);
    }

    #[test]
    fn rejects_invalid_inputs_and_bad_configs_loudly() {
        // Missing / empty / {} / malformed / non-object config files
        assert!(parse_and_load(&args(&["--config", "Z:\\nonexistent_aim_cfg_12345.json"])).is_err());
        assert!(parse_file_config_str("   \n\t ", "empty.json").is_err());
        assert!(parse_file_config_str("{}", "empty_obj.json").is_err());
        assert!(parse_file_config_str("[]", "array.json").is_err());
        assert!(parse_file_config_str("{game: valorant", "bad.json").is_err());

        // Unknown flags, missing flag values, unknown enum values
        assert!(parse_and_load(&args(&["--unknown-flag"])).is_err());
        assert!(parse_and_load(&args(&["--sens"])).is_err());
        assert!(parse_and_load(&args(&["--sens="])).is_err());
        assert!(parse_and_load(&args(&["--game", "halflife3"])).is_err());
        assert!(parse_and_load(&args(&["--scenario", "unknown"])).is_err());
        assert!(parse_and_load(&args(&["--present-mode", "vsync"])).is_err());
        assert!(parse_and_load(&args(&["--scripted-profile", "aimbot"])).is_err());

        // Invalid numeric domains (including negative numbers passed cleanly through parser)
        assert!(parse_and_load(&args(&["--sens", "-1"])).is_err());
        assert!(parse_and_load(&args(&["--sens", "0"])).is_err());
        assert!(parse_and_load(&args(&["--sens", "NaN"])).is_err());
        assert!(parse_and_load(&args(&["--dpi", "-800"])).is_err());
        assert!(parse_and_load(&args(&["--r6-multiplier", "0"])).is_err());
        assert!(parse_and_load(&args(&["--r6-multiplier", "-0.02"])).is_err());
        assert!(parse_and_load(&args(&["--fov", "0"])).is_err());
        assert!(parse_and_load(&args(&["--fov", "180"])).is_err());
        assert!(parse_and_load(&args(&["--duration", "0"])).is_err());
        assert!(parse_and_load(&args(&["--duration", "-5"])).is_err());
        assert!(parse_and_load(&args(&["--dx", "inf"])).is_err());
    }
}
