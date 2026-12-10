//! ターミナル画面の描画とキーボード入力の処理。

use egui::{
    Color32, CornerRadius, Event, EventFilter, FontFamily, FontId, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

use crate::input;
use crate::selection::{self, Selection};
use crate::session::Session;

pub const FONT_SIZE: f32 = 13.0;
pub const DEFAULT_FG: Color32 = Color32::from_rgb(0x33, 0xff, 0x33);
pub const DEFAULT_BG: Color32 = Color32::BLACK;
const CURSOR: Color32 = Color32::from_rgb(0x33, 0xff, 0x33);
const PREEDIT_FG: Color32 = Color32::from_rgb(0xcc, 0xff, 0xcc);
const PREEDIT_BG: Color32 = Color32::from_rgb(0x10, 0x3a, 0x10);
const SELECTION_BG: Color32 = Color32::from_rgb(0x1f, 0x5f, 0x1f);

/// ターミナルのキーボード入力の受け先を示す ID。`request_focus` で入力先をこのターミナルに移せる。
/// リストとタイルのどちらで表示していても同じ ID になる。
pub fn focus_id(session: crate::session::SessionId) -> egui::Id {
    egui::Id::unique(("terminal", session))
}

/// `session` を `ui` の残りの領域いっぱいに描く。クリックするとキーボード入力を受け付ける。
/// ドラッグで文字を選び、Cmd+C (Linux は Ctrl+C / Ctrl+Shift+C) や右クリックのメニューでコピーできる。
/// `mono` が true なら、すべての色を明るさだけ残して緑系に変換する。
pub fn show(ui: &mut Ui, session: &mut Session, mono: bool) -> Response {
    let rect = ui.available_rect_before_wrap();
    let id = focus_id(session.id);
    let response = ui.interact(rect, id, Sense::click_and_drag());
    ui.advance_cursor_after_rect(rect);

    if response.clicked() || response.drag_started() {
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

    // マウスの位置を画面のセル (行, 列) にする。画面の外は端のセルにそろえる
    let cell_at = |pos: Pos2| -> selection::Cell {
        let col = ((pos.x - inner.min.x) / cw)
            .floor()
            .clamp(0.0, (cols - 1) as f32) as u16;
        let row = ((pos.y - inner.min.y) / ch)
            .floor()
            .clamp(0.0, (rows - 1) as f32) as u16;
        (row, col)
    };
    handle_mouse_selection(ui, session, &response, cell_at);
    selection_menu(ui, session, &response);

    if response.hovered() {
        handle_wheel(ui, session, id, ch, response.hover_pos().map(&cell_at));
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

/// ターミナルの上でのホイール操作。
///
/// - 端末のアプリがマウスを使う設定 (Claude Code など) なら、ホイール操作をそのアプリに送る
/// - 画面全体を使うアプリ (less など、代替画面) なら、上下の矢印キーとして送る
/// - 普通のシェルなら、過去の出力をさかのぼる。さかのぼれないときは、外側 (タイル全体) のスクロールに回す
fn handle_wheel(
    ui: &Ui,
    session: &mut Session,
    id: egui::Id,
    ch: f32,
    pointer_cell: Option<selection::Cell>,
) {
    let dy = ui.input(|i| i.smooth_scroll_delta.y);
    let acc_id = id.with("scroll_acc");
    let (pos, len, alt, mouse, encoding, app_cursor) = session.with_screen(|s| {
        (
            s.scrollback(),
            s.scrollback_len(),
            s.alternate_screen(),
            s.mouse_protocol_mode() != vt100::MouseProtocolMode::None,
            s.mouse_protocol_encoding(),
            s.application_cursor(),
        )
    });
    let to_app = mouse || alt;
    // 上に回して過去の出力がまだある、または下に回して過去を表示中なら、ターミナルをスクロールする
    let terminal_scrolls = (dy > 0.0 && pos < len) || (dy < 0.0 && pos > 0);
    if !to_app && !terminal_scrolls {
        if dy != 0.0 {
            ui.data_mut(|d| d.insert_temp(acc_id, 0.0f32));
        }
        return;
    }
    if dy == 0.0 {
        return;
    }
    // 外側 (タイル全体) が一緒にスクロールしないよう、ここで使い切る
    ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);

    // 少しずつ届くスクロール量を貯めて、1 行分を超えたらスクロールする
    let acc = ui.data_mut(|d| {
        let acc = d.get_temp_mut_or_default::<f32>(acc_id);
        *acc += dy;
        *acc
    });
    let lines = (acc / ch).trunc() as i64;
    if lines == 0 {
        return;
    }
    ui.data_mut(|d| d.insert_temp(acc_id, acc - lines as f32 * ch));
    let up = lines > 0;
    let count = lines.unsigned_abs().min(20) as usize;

    if to_app {
        let bytes: Vec<u8> = if mouse {
            let (row, col) = pointer_cell.unwrap_or((0, 0));
            input::wheel_bytes(up, row, col, encoding)
        } else {
            let key = if up {
                egui::Key::ArrowUp
            } else {
                egui::Key::ArrowDown
            };
            input::key_to_bytes(key, egui::Modifiers::default(), app_cursor).unwrap_or_default()
        };
        session.write(&bytes.repeat(count));
    } else {
        session.with_screen_mut(|s| {
            let cur = s.scrollback() as i64;
            s.set_scrollback((cur + lines).max(0) as usize);
        });
        // 表示がずれるので、選択は解除する
        session.selection = None;
    }
}

/// ドラッグで範囲を選び、ダブルクリックで単語を選ぶ。クリックだけなら選択を解除する。
fn handle_mouse_selection(
    ui: &Ui,
    session: &mut Session,
    response: &Response,
    cell_at: impl Fn(Pos2) -> selection::Cell,
) {
    if response.double_clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let (row, col) = cell_at(pos);
            session.selection = Some(session.with_screen(|s| selection::word_at(s, row, col)));
        }
    } else if response.clicked() {
        session.selection = None;
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
            let start = cell_at(origin);
            session.selection = Some(Selection::new(start, start));
        }
    } else if response.dragged_by(egui::PointerButton::Primary)
        && let (Some(sel), Some(pos)) = (&mut session.selection, response.interact_pointer_pos())
    {
        sel.head = cell_at(pos);
    }
}

/// 右クリックのメニュー (コピー)。
fn selection_menu(ui: &Ui, session: &mut Session, response: &Response) {
    response.context_menu(|menu| {
        let text = session.selected_text();
        if menu
            .add_enabled(text.is_some(), egui::Button::new("コピー"))
            .clicked()
        {
            if let Some(t) = text {
                ui.ctx().copy_text(t);
            }
            menu.close();
        }
        if menu.button("選択を解除").clicked() {
            session.selection = None;
            menu.close();
        }
    });
}

/// 選んだ文字をクリップボードにコピーする。選んでいなければ false。
fn copy_selection(ui: &Ui, session: &Session) -> bool {
    match session.selected_text() {
        Some(text) => {
            ui.ctx().copy_text(text);
            true
        }
        None => false,
    }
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
            // macOS の Cmd+C、Linux の Ctrl+C は egui の「コピー」になる。
            // 文字を選んでいればコピーし、Linux で選んでいなければ割り込み (Ctrl+C) をターミナルに送る
            Event::Copy => {
                if !copy_selection(ui, session) && !cfg!(target_os = "macos") {
                    out.push(0x03);
                }
            }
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
                // Linux の Ctrl+Shift+C はコピー (一般的な Linux のターミナルと同じ)
                if !cfg!(target_os = "macos")
                    && modifiers.ctrl
                    && modifiers.shift
                    && key == egui::Key::C
                {
                    copy_selection(ui, session);
                    continue;
                }
                if let Some(b) = input::key_to_bytes(key, modifiers, app_cursor) {
                    out.extend(b);
                }
            }
            _ => {}
        }
    }
    if !out.is_empty() {
        // 入力したら最新の画面に戻し、選択も解除する
        session.with_screen_mut(|s| s.set_scrollback(0));
        session.selection = None;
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
                let (fg, mut bg) = cell_colors(cell, mono);
                if session.selection.is_some_and(|sel| sel.contains(row, col)) {
                    bg = SELECTION_BG;
                }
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

/// 外部ターミナル (Terminal.app) の画面の文字を、読み取り専用で表示する。
/// タイルより長いときはホイールでスクロールできる。普段は一番下 (最新) を表示し、
/// 上にスクロールして読んでいる間はその位置を保つ。`id_salt` はタブごとに変える (スクロール位置の保存用)。
pub fn show_text(
    ui: &mut Ui,
    text: &str,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
) -> Response {
    let rect = ui.available_rect_before_wrap();
    let response = ui.allocate_rect(rect, Sense::click());
    ui.painter_at(rect)
        .rect_filled(rect, CornerRadius::ZERO, DEFAULT_BG);

    let font = FontId::new(FONT_SIZE, FontFamily::Monospace);
    let inner = rect.shrink(4.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    // 外側の表示範囲からはみ出して描かないよう、狭めるだけにする
    child.shrink_clip_rect(inner);
    let label = egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink(false)
        .stick_to_bottom(true)
        .show(&mut child, |ui| {
            // 選択できるラベルで表示して、ドラッグで選んで Cmd+C (Linux は Ctrl+C) でコピーできるようにする
            ui.add(
                egui::Label::new(egui::RichText::new(text).font(font).color(DEFAULT_FG))
                    .extend()
                    .selectable(true),
            )
        })
        .inner;
    if label.clicked() {
        response.clone().union(label)
    } else {
        response
    }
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

    fn frame(ctx: &egui::Context, session: &mut Session, events: Vec<Event>) -> egui::FullOutput {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            show(ui, session, true);
        });
        out.textures_delta.clear();
        out
    }

    /// 縦にスクロールする領域の一番上にターミナル (高さ 300) を置き、その下に余白を足した 1 フレーム。
    /// スクロール量 (外側がどれだけ下に動いたか) を返す。
    fn scroll_frame(ctx: &egui::Context, session: &mut Session, events: Vec<Event>) -> f32 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
            events,
            ..Default::default()
        };
        let mut offset = 0.0;
        let mut out = ctx.run_ui(input, |ui| {
            let o = egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.allocate_ui(Vec2::new(600.0, 300.0), |ui| {
                        ui.set_min_size(Vec2::new(600.0, 300.0));
                        show(ui, session, true);
                    });
                    ui.allocate_space(Vec2::new(600.0, 1000.0));
                });
            offset = o.state.offset().y;
        });
        out.textures_delta.clear();
        offset
    }

    /// ターミナルの上でホイールを回して、何フレームか進める (スクロールは数フレームかけて滑らかに動く)。
    fn wheel(ctx: &egui::Context, session: &mut Session, dy: f32) -> f32 {
        let pos = Pos2::new(300.0, 150.0);
        scroll_frame(ctx, session, vec![Event::PointerMoved(pos)]);
        scroll_frame(
            ctx,
            session,
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: Vec2::new(0.0, dy),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Default::default(),
            }],
        );
        let mut offset = 0.0;
        for _ in 0..30 {
            offset = scroll_frame(ctx, session, vec![]);
        }
        offset
    }

    #[test]
    fn wheel_goes_to_outer_scroll_unless_terminal_has_history() {
        let ctx = egui::Context::default();
        let mut s = Session::spawn(1, "t".into(), None, ctx.clone()).unwrap();
        scroll_frame(&ctx, &mut s, vec![]);

        // 過去の出力がないので、下に回すと外側がスクロールする
        let offset = wheel(&ctx, &mut s, -200.0);
        assert!(offset > 0.0, "外側がスクロールすること (offset={offset})");
        // 外側を一番上に戻す
        let back = wheel(&ctx, &mut s, 2000.0);
        assert_eq!(back, 0.0);

        // 画面からあふれるほど出力して、過去の出力を作る
        s.send_text("seq 1 300", true);
        for _ in 0..150 {
            scroll_frame(&ctx, &mut s, vec![]);
            if s.with_screen(|scr| scr.scrollback_len() > 50) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(
            s.with_screen(|scr| scr.scrollback_len() > 50),
            "過去の出力ができること"
        );

        // 上に回すとターミナルがさかのぼり、外側は動かない
        let offset = wheel(&ctx, &mut s, 200.0);
        assert!(
            s.with_screen(|scr| scr.scrollback()) > 0,
            "ターミナルがさかのぼること"
        );
        assert_eq!(offset, 0.0, "外側は動かないこと");
    }

    fn copied_text(out: &egui::FullOutput) -> Option<String> {
        out.platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
    }

    #[test]
    fn drag_selects_and_copy_puts_text_on_clipboard() {
        let ctx = egui::Context::default();
        let mut s = Session::spawn(1, "t".into(), None, ctx.clone()).unwrap();
        frame(&ctx, &mut s, vec![]);
        s.send_text("echo SELECTME", true);

        // 出力の行 ("SELECTME" だけの行) を探す
        let mut row = None;
        for _ in 0..150 {
            frame(&ctx, &mut s, vec![]);
            row = s.with_screen(|scr| {
                let (_, cols) = scr.size();
                scr.rows(0, cols.get())
                    .position(|l| l.trim_end() == "SELECTME")
            });
            if row.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let row = row.expect("echo の出力が画面に出ること") as f32;

        // セルの位置 (画面の左上 + 余白 4px)
        let font = FontId::new(FONT_SIZE, FontFamily::Monospace);
        let (cw, ch) = ctx.fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        let at = |col: f32| Pos2::new(4.0 + (col + 0.5) * cw, 4.0 + (row + 0.5) * ch);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };

        // "S" から "E" (8 文字目) までドラッグする
        frame(&ctx, &mut s, vec![Event::PointerMoved(at(0.0))]);
        frame(&ctx, &mut s, vec![button(at(0.0), true)]);
        for col in 1..=7 {
            frame(&ctx, &mut s, vec![Event::PointerMoved(at(col as f32))]);
        }
        frame(&ctx, &mut s, vec![button(at(7.0), false)]);
        assert_eq!(
            s.selected_text().as_deref(),
            Some("SELECTME"),
            "ドラッグで選べること"
        );

        let out = frame(&ctx, &mut s, vec![Event::Copy]);
        assert_eq!(
            copied_text(&out).as_deref(),
            Some("SELECTME"),
            "コピーでクリップボードに入ること"
        );

        // クリックすると選択が解除される
        frame(&ctx, &mut s, vec![button(at(3.0), true)]);
        frame(&ctx, &mut s, vec![button(at(3.0), false)]);
        assert!(s.selection.is_none(), "クリックで選択が解除されること");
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
        for _ in 0..150 {
            if s.with_screen(|scr| scr.contents().contains("日本語")) {
                shown = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(shown, "確定した文字がターミナルに送られること");
    }
}
