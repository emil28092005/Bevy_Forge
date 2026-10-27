use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let initial = std::env::args_os().nth(1).map(PathBuf::from);
    let size = std::env::var("BEVY_FORGE_WINDOW_SIZE")
        .ok()
        .and_then(|value| {
            let (width, height) = value.split_once('x')?;
            Some([
                width.trim().parse::<f32>().ok()?,
                height.trim().parse::<f32>().ok()?,
            ])
        })
        .unwrap_or([1440.0, 900.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size([1000.0_f32, 640.0_f32])
            .with_title("Bevy Forge")
            .with_app_id("bevy-forge"),
        ..Default::default()
    };

    eframe::run_native(
        "Bevy Forge",
        options,
        Box::new(move |cc| {
            bevy_forge_editor::theme::apply(&cc.egui_ctx);
            Ok(Box::new(bevy_forge_editor::ForgeApp::new(cc, initial)))
        }),
    )
}
