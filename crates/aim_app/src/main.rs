use aim_core::sensitivity::{APP_YAW_DEG_PER_COUNT, GameId, SensitivityConfig};
use aim_render::RendererConfig;
use std::env;

type EventLoopBuilderFn =
    fn() -> Result<winit::event_loop::EventLoop<()>, winit::error::EventLoopError>;

fn link_winit_type_anchor() -> Option<EventLoopBuilderFn> {
    Some(winit::event_loop::EventLoop::new)
}

fn print_games_summary() {
    println!("aimtrainer M1 scaffold (APP_YAW_DEG_PER_COUNT = {APP_YAW_DEG_PER_COUNT})");
    for game in GameId::ALL_PRESETS {
        println!(
            "  {:<10} {:<18} yaw={:.6} deg/count  factor={:.6}",
            game.cli_name(),
            game.display_name(),
            game.yaw_deg_per_count(),
            game.conversion_factor()
        );
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list-games") {
        print_games_summary();
        return;
    }

    let _winit_anchor = link_winit_type_anchor();
    let sens = SensitivityConfig::default();
    let render_cfg = RendererConfig::default();
    println!(
        "aimtrainer v{} (M1 foundation ready | default={} sens={} app_sens={:.4} cm/360={:.2} | backend={:?} present={:?})",
        env!("CARGO_PKG_VERSION"),
        sens.game.cli_name(),
        sens.in_game_sens,
        sens.app_sensitivity(),
        sens.cm_per_360(),
        render_cfg.backend,
        render_cfg.present_mode,
    );
}
