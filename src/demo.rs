//! 動作確認用のデモ。環境変数 `TM_DEMO_DIR` を指定して起動すると、
//! ターミナルを 3 つ開いてコマンドを送り、リスト / タイル両モードの画面を PNG で保存して終了する。

use std::path::PathBuf;
use std::sync::Arc;

pub struct Demo {
    pub dir: PathBuf,
    pub step: u32,
    pub step_started: f64,
    /// TM_DEMO_PREEDIT 用: ターミナルをクリックしたか / 変換中の文字を送ったか
    pub clicked: bool,
    pub preedit_sent: bool,
}

impl Demo {
    pub fn from_env() -> Option<Self> {
        let dir = std::env::var_os("TM_DEMO_DIR")?;
        Some(Self {
            dir: dir.into(),
            step: 0,
            step_started: 0.0,
            clicked: false,
            preedit_sent: false,
        })
    }
}

/// egui のスクリーンショットを PNG として保存するよう依頼する。
pub fn request_screenshot(ctx: &egui::Context, path: PathBuf) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
        egui::ScreenshotCallback::new(move |img: Arc<egui::ColorImage>| {
            if let Err(e) = save_png(&img, &path) {
                eprintln!("スクリーンショットの保存に失敗: {e}");
            }
        }),
    ));
}

fn save_png(img: &egui::ColorImage, path: &PathBuf) -> anyhow::Result<()> {
    let file = std::fs::File::create(path)?;
    let [w, h] = img.resolution();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    let data: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
    writer.write_image_data(&data)?;
    Ok(())
}
