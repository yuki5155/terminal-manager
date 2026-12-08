mod app;
mod demo;
mod external;
mod input;
mod selection;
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
            // OS がライトモードでも、黒背景・緑文字に合わせて常にダークで表示する
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            Ok(Box::new(app::App::new(cc.egui_ctx.clone())))
        }),
    )
}

/// 端末用の等幅フォントと日本語フォントを OS ごとの候補から読み込む
/// (見つからなければ egui の標準フォントのまま)。
fn setup_fonts(ctx: &egui::Context) {
    #[cfg(target_os = "macos")]
    const MONO: &[&str] = &["/System/Library/Fonts/Menlo.ttc"];
    #[cfg(target_os = "macos")]
    const CJK: &[&str] = &["/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc"];

    #[cfg(not(target_os = "macos"))]
    const MONO: &[&str] = &[
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    ];
    #[cfg(not(target_os = "macos"))]
    const CJK: &[&str] = &[
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/takao-gothic/TakaoGothic.ttf",
        "/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf",
    ];

    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, candidates: &[&str], families: &[(FontFamily, bool)]| {
        let Some(bytes) = candidates.iter().find_map(|p| std::fs::read(p).ok()) else {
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
    add("mono", MONO, &[(FontFamily::Monospace, true)]);
    add(
        "cjk",
        CJK,
        &[
            (FontFamily::Proportional, false),
            (FontFamily::Monospace, false),
        ],
    );
    ctx.set_fonts(fonts);
}
