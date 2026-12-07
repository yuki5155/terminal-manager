mod app;
mod demo;
mod external;
mod input;
mod session;
mod startup;
mod term_view;

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Terminal Manager")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Terminal Manager",
        options,
        Box::new(|cc| {
            setup_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(app::App::new(cc.egui_ctx.clone())))
        }),
    )
}

/// 端末用に Menlo、日本語用にヒラギノを読み込む (見つからなければ egui の標準フォントのまま)。
fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, path: &str, families: &[(FontFamily, bool)]| {
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
        for (family, first) in families {
            let list = fonts.families.entry(family.clone()).or_default();
            if *first {
                list.insert(0, name.to_owned());
            } else {
                list.push(name.to_owned());
            }
        }
    };
    add(
        "menlo",
        "/System/Library/Fonts/Menlo.ttc",
        &[(FontFamily::Monospace, true)],
    );
    add(
        "hiragino",
        "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
        &[(FontFamily::Proportional, false), (FontFamily::Monospace, false)],
    );
    ctx.set_fonts(fonts);
}
