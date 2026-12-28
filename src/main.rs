// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use eframe::egui::ViewportBuilder;
use phoenix_packer::{app::App, desktop};

const TITLE: &str = "Phoenix Packer";

fn main() -> eframe::Result {
    let Some(_lock) = desktop::claim_single_instance() else {
        eprintln!("{TITLE} is already running.");
        return Ok(());
    };
    let viewport = ViewportBuilder::default()
        .with_app_id("phoenix-packer")
        .with_inner_size([520.0, 490.0])
        .with_min_inner_size([460.0, 460.0])
        .with_maximize_button(false);
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    eframe::run_native(TITLE, options, Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))))
}
