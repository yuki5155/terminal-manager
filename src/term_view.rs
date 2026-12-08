//! ターミナル画面の描画とキーボード入力の処理。

use egui::{
    Color32, CornerRadius, Event, EventFilter, FontFamily, FontId, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

use crate::input;
use crate::session::Session;

pub const FONT_SIZE: f32 = 13.0;
pub const DEFAULT_FG: Color32 = Color32::from_rgb(0x33, 0xff, 0x33);
pub const DEFAULT_BG: Color32 = Color32::BLACK;
const CURSOR: Color32 = Color32::from_rgb(0x33, 0xff, 0x33);
const PREEDIT_FG: Color32 = Color32::from_rgb(0xcc, 0xff, 0xcc);
const PREEDIT_BG: Color32 = Color32::from_rgb(0x10, 0x3a, 0x10);

/// ターミナルのキーボード入力の受け先を示す ID。`request_focus` で入力先をこのターミナルに移せる。
/// リストとタイルのどちらで表示していても同じ ID になる。
pub fn focus_id(session: crate::session::SessionId) -> egui::Id {
    egui::Id::unique(("terminal", session))
}

/// `session` を `ui` の残りの領域いっぱいに描く。クリックするとキーボード入力を受け付ける。
/// `mono` が true なら、すべての色を明るさだけ残して緑系に変換する。
pub fn show(ui: &mut Ui, session: &mut Session, mono: bool) -> Response {
    let rect = ui.available_rect_before_wrap();
    let id = focus_id(session.id);
    let response = ui.interact(rect, id, Sense::click());
    ui.advance_cursor_after_rect(rect);

    if response.clicked() {
        response.request_focus();
    }
    let focused = response.has_focus();
    if focused {
        // Tab・矢印・Esc を egui のフォーカス移動に使わず、端末に渡す
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
    }

    let font = FontId::new(FONT_SIZE, FontFamily::Monospace);
    let (cw, ch) = ui.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
    let pad = 4.0;
    let inner = rect.shrink(pad);
    let cols = (inner.width() / cw).floor().max(2.0) as u16;
    let rows = (inner.height() / ch).floor().max(2.0) as u16;
    session.resize(rows, cols);

    if response.hovered() {
        // 少しずつ届くスクロール量を貯めて、1 行分を超えたらスクロールする
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        let acc_id = id.with("scroll_acc");
        let acc = ui.data_mut(|d| {
            let acc = d.get_temp_mut_or_default::<f32>(acc_id);
            *acc += dy;
            *acc
        });
        let lines = (acc / ch).trunc() as i64;
        if lines != 0 {
            ui.data_mut(|d| d.insert_temp(acc_id, acc - lines as f32 * ch));
            session.with_screen_mut(|s| {
                let cur = s.scrollback() as i64;
                s.set_scrollback((cur + lines).max(0) as usize);
            });
        }
    }

    if focused {
        handle_input(ui, session, rect, inner.min, cw, ch);
    } else {
        // フォーカスが外れたら変換も終わる
        session.preedit.clear();
    }

    paint(ui, session, rect, inner.min, cw, ch, &font, focused, mono);
    response
}

fn handle_input(ui: &mut Ui, session: &mut Session, rect: Rect, origin: Pos2, cw: f32, ch: f32) {
    let (app_cursor, bracketed) =
        session.with_screen(|s| (s.application_cursor(), s.bracketed_paste()));
    let events = ui.input(|i| i.events.clone());
    let mut out: Vec<u8> = Vec::new();
    for ev in events {
        match ev {
            Event::Text(t) => out.extend_from_slice(t.as_bytes()),
            Event::Paste(t) => out.extend(input::paste_bytes(&t, bracketed)),
            // Linux / Windows では Ctrl+C・Ctrl+X が egui の「コピー」「切り取り」になるので、端末の制御コードに戻す
            Event::Copy if !cfg!(target_os = "macos") => out.push(0x03),
            Event::Cut if !cfg!(target_os = "macos") => out.push(0x18),
            Event::Ime(egui::ImeEvent::Preedit { text, .. }) => session.preedit = text,
            Event::Ime(egui::ImeEvent::Commit(t)) => {
                session.preedit.clear();
                out.extend_from_slice(t.as_bytes());
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if modifiers.command && !modifiers.ctrl {
                    continue; // Cmd+V などは egui 側のイベント (Paste 等) に任せる
                }
                if let Some(b) = input::key_to_bytes(key, modifiers, app_cursor) {
                    out.extend(b);
                }
            }
            _ => {}
        }
    }
    if !out.is_empty() {
        // 入力したら最新の画面に戻す
        session.with_screen_mut(|s| s.set_scrollback(0));
        session.write(&out);
    }

    // 日本語入力 (IME) を有効にする
    let (crow, ccol) = session.with_screen(|s| s.cursor_position());
    let cursor_min = origin + Vec2::new(ccol as f32 * cw, crow as f32 * ch);
    ui.output_mut(|o| {
        o.ime = Some(egui::output::IMEOutput {
            rect,
            cursor_rect: Rect::from_min_size(cursor_min, Vec2::new(1.0, ch)),
            purpose: egui::IMEPurpose::Terminal,
            should_interrupt_composition: false,
        })
    });
}

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &Ui,
    session: &Session,
    rect: Rect,
    origin: Pos2,
    cw: f32,
    ch: f32,
    font: &FontId,
    focused: bool,
    mono: bool,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, DEFAULT_BG);

    session.with_screen(|screen| {
        let (rows, cols) = screen.size();
        let (rows, cols) = (rows.get(), cols.get());

        for row in 0..rows {
            let y = origin.y + row as f32 * ch;
            // 同じ見た目の ASCII 文字をまとめて 1 回で描く
            let mut run = String::new();
            let mut run_start = 0u16;
            let mut run_color = DEFAULT_FG;

            let flush = |run: &mut String, start: u16, color: Color32| {
                if !run.is_empty() {
                    let pos = Pos2::new(origin.x + start as f32 * cw, y);
                    painter.text(
                        pos,
                        egui::Align2::LEFT_TOP,
                        run.as_str(),
                        font.clone(),
                        color,
                    );
                    run.clear();
                }
            };

            for col in 0..cols {
                let Some(cell) = screen.cell(row, col) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let (fg, bg) = cell_colors(cell, mono);
                let width = if cell.is_wide() { 2.0 } else { 1.0 };
                if bg != DEFAULT_BG {
                    let r = Rect::from_min_size(
                        Pos2::new(origin.x + col as f32 * cw, y),
                        Vec2::new(cw * width, ch),
                    );
                    painter.rect_filled(r, CornerRadius::ZERO, bg);
                }

                let text = cell.contents();
                let simple = text.len() == 1 && text.is_ascii() && !cell.is_wide();
                if simple && fg == run_color && !run.is_empty() {
                    run.push_str(text);
                    continue;
                }
                flush(&mut run, run_start, run_color);
                if simple {
                    run.push_str(text);
                    run_start = col;
                    run_color = fg;
                } else if !text.is_empty() {
                    // 全角文字などは幅がずれないように 1 文字ずつ位置を決めて描く
                    let pos = Pos2::new(origin.x + col as f32 * cw, y);
                    painter.text(pos, egui::Align2::LEFT_TOP, text, font.clone(), fg);
                }
                if cell.underline() {
                    let uy = y + ch - 1.0;
                    let x = origin.x + col as f32 * cw;
                    painter.line_segment(
                        [Pos2::new(x, uy), Pos2::new(x + cw * width, uy)],
                        Stroke::new(1.0, fg),
                    );
                }
            }
            flush(&mut run, run_start, run_color);
        }

        if screen.scrollback() == 0 && !screen.hide_cursor() {
            let (crow, ccol) = screen.cursor_position();
            let r = Rect::from_min_size(
                Pos2::new(origin.x + ccol as f32 * cw, origin.y + crow as f32 * ch),
                Vec2::new(cw, ch),
            );
            if focused {
                painter.rect_filled(r, CornerRadius::ZERO, CURSOR.gamma_multiply(0.7));
            } else {
                painter.rect_stroke(
                    r,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, CURSOR),
                    StrokeKind::Inside,
                );
            }
        }

        if focused && !session.preedit.is_empty() {
            paint_preedit(
                &painter,
                rect,
                screen,
                &session.preedit,
                origin,
                cw,
                ch,
                font,
            );
        }

        if screen.scrollback() > 0 {
            painter.text(
                rect.right_top() + Vec2::new(-8.0, 6.0),
                egui::Align2::RIGHT_TOP,
                format!("↑ {} 行前", screen.scrollback()),
                FontId::proportional(11.0),
                Color32::from_rgb(0xe5, 0xc0, 0x7b),
            );
        }
    });
}

/// 日本語入力で変換中の文字を、カーソル位置に下線付きで重ねて描く。
#[allow(clippy::too_many_arguments)]
fn paint_preedit(
    painter: &egui::Painter,
    rect: Rect,
    screen: &vt100::Screen,
    text: &str,
    origin: Pos2,
    cw: f32,
    ch: f32,
    font: &FontId,
) {
    let (crow, ccol) = screen.cursor_position();
    let galley = painter.layout_no_wrap(text.to_string(), font.clone(), PREEDIT_FG);
    let width = galley.size().x.max(cw);
    // 右端からはみ出す場合は左にずらして、全部見えるようにする
    let x = (origin.x + ccol as f32 * cw)
        .min(rect.right() - width - 2.0)
        .max(rect.left());
    let y = origin.y + crow as f32 * ch;
    let bg = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, ch));
    painter.rect_filled(bg.expand(1.0), CornerRadius::ZERO, PREEDIT_BG);
    painter.galley(bg.min, galley, PREEDIT_FG);
    painter.line_segment(
        [bg.left_bottom(), bg.right_bottom()],
        Stroke::new(1.5, PREEDIT_FG),
    );
}

/// 外部ターミナル (Terminal.app) の画面の文字を、読み取り専用で表示する。下端に合わせて収まる行だけ描く。
pub fn show_text(ui: &mut Ui, text: &str) -> Response {
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, DEFAULT_BG);

    let font = FontId::new(FONT_SIZE, FontFamily::Monospace);
    let ch = ui.fonts_mut(|f| f.row_height(&font));
    let inner = rect.shrink(4.0);
    let max_rows = (inner.height() / ch).floor().max(1.0) as usize;
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_rows);
    for (i, line) in lines[start..].iter().enumerate() {
        let pos = Pos2::new(inner.min.x, inner.min.y + i as f32 * ch);
        painter.text(pos, egui::Align2::LEFT_TOP, *line, font.clone(), DEFAULT_FG);
    }
    response
}

fn cell_colors(cell: &vt100::Cell, mono: bool) -> (Color32, Color32) {
    let mut fg = to_color32(cell.fgcolor(), DEFAULT_FG, cell.bold());
    let mut bg = to_color32(cell.bgcolor(), DEFAULT_BG, false);
    if mono {
        // 文字は暗い色でも読めるように下限を設け、背景は明るさに応じた濃さの緑にする
        fg = green_shade(fg, 90.0, 255.0);
        if bg != DEFAULT_BG {
            bg = green_shade(bg, 0.0, 220.0);
        }
    }
    if cell.inverse() {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.dim() {
        fg = fg.gamma_multiply(0.6);
    }
    (fg, bg)
}

/// 色の明るさを保ったまま緑系に変換する。明るさ 0〜1 を緑の強さ `min`〜`max` に割り当てる。
fn green_shade(c: Color32, min: f32, max: f32) -> Color32 {
    let l = (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0;
    let g = min + (max - min) * l;
    Color32::from_rgb((g * 0.2) as u8, g as u8, (g * 0.2) as u8)
}

fn to_color32(c: vt100::Color, default: Color32, bold: bool) -> Color32 {
    match c {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(i) => {
            // 太字の基本 8 色は明るい色で表示する (多くの端末と同じ挙動)
            let i = if bold && i < 8 { i + 8 } else { i };
            indexed(i)
        }
    }
}

const BASE16: [(u8, u8, u8); 16] = [
    (0x00, 0x00, 0x00),
    (0xe0, 0x6c, 0x75),
    (0x98, 0xc3, 0x79),
    (0xe5, 0xc0, 0x7b),
    (0x61, 0xaf, 0xef),
    (0xc6, 0x78, 0xdd),
    (0x56, 0xb6, 0xc2),
    (0xd4, 0xd4, 0xd4),
    (0x5c, 0x63, 0x70),
    (0xff, 0x7b, 0x86),
    (0xb5, 0xe8, 0x90),
    (0xff, 0xd8, 0x8a),
    (0x82, 0xc4, 0xff),
    (0xe0, 0x9a, 0xf5),
    (0x7f, 0xdb, 0xe6),
    (0xff, 0xff, 0xff),
];

fn indexed(i: u8) -> Color32 {
    match i {
        0..=15 => {
            let (r, g, b) = BASE16[i as usize];
            Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        232..=255 => {
            let v = 8 + (i - 232) * 10;
            Color32::from_rgb(v, v, v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn green_shade_keeps_brightness_order() {
        let dark = green_shade(Color32::from_rgb(0x20, 0x20, 0x20), 90.0, 255.0);
        let light = green_shade(Color32::WHITE, 90.0, 255.0);
        assert!(dark.g() < light.g());
        assert_eq!(light.g(), 255);
        assert!(dark.r() < dark.g() && dark.b() < dark.g());
    }

    #[test]
    fn green_shade_maps_orange_to_green() {
        let c = green_shade(Color32::from_rgb(0xff, 0x99, 0x33), 90.0, 255.0);
        assert!(c.g() > c.r() && c.g() > c.b());
    }
}

#[cfg(test)]
mod ime_tests {
    use super::*;
    use egui::{PointerButton, RawInput};

    fn frame(ctx: &egui::Context, session: &mut Session, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            show(ui, session, true);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn preedit_is_kept_until_commit() {
        let ctx = egui::Context::default();
        let mut s = Session::spawn(1, "t".into(), None, ctx.clone()).unwrap();
        let pos = Pos2::new(300.0, 200.0);
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        // クリックしてキーボード入力を受け付ける状態にする
        frame(&ctx, &mut s, vec![]);
        frame(&ctx, &mut s, vec![Event::PointerMoved(pos), click(true)]);
        frame(&ctx, &mut s, vec![click(false)]);
        frame(&ctx, &mut s, vec![]);

        let preedit = |text: &str| {
            Event::Ime(egui::ImeEvent::Preedit {
                text: text.into(),
                active_range_chars: None,
            })
        };
        frame(&ctx, &mut s, vec![preedit("にほんご")]);
        assert_eq!(s.preedit, "にほんご", "変換中の文字を保持すること");

        frame(&ctx, &mut s, vec![preedit("")]);
        assert!(s.preedit.is_empty(), "変換を取り消したら消えること");

        frame(&ctx, &mut s, vec![preedit("にほんご")]);
        frame(
            &ctx,
            &mut s,
            vec![Event::Ime(egui::ImeEvent::Commit("日本語".into()))],
        );
        assert!(s.preedit.is_empty(), "確定したら変換中の文字は消えること");

        // 確定した文字がシェルに届き、画面に出ること
        let mut shown = false;
        for _ in 0..50 {
            if s.with_screen(|scr| scr.contents().contains("日本語")) {
                shown = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(shown, "確定した文字がターミナルに送られること");
    }
}
