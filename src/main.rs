// no console window in release builds
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod detect;
mod opgg;
mod riot;
mod storage;
mod win;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

/// Use Segoe UI (present on every Windows) when available, plus a bold family.
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = std::path::Path::new(r"C:\Windows\Fonts");
    let mut bold = Vec::new();
    if let Ok(bytes) = std::fs::read(dir.join("segoeui.ttf")) {
        fonts.font_data.insert("segoe".into(), FontData::from_owned(bytes));
        if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
            list.insert(0, "segoe".into());
        }
    }
    if let Ok(bytes) = std::fs::read(dir.join("segoeuib.ttf")) {
        fonts.font_data.insert("segoe-bold".into(), FontData::from_owned(bytes));
        bold.push("segoe-bold".to_string());
    }
    // fall back on the regular fonts for any missing glyph / missing file
    bold.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Riot account manager")
            .with_inner_size(app::WINDOW_SIZE)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default()),
        ..Default::default()
    };
    eframe::run_native(
        "Riot account manager",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(app::App::new(cc)))
        }),
    )
}
