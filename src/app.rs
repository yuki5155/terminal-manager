//! アプリ全体の画面: リストモード / タイルモードと送信バー。

use egui::{Color32, FontId, Frame, Margin, RichText, Stroke};

use crate::demo::{self, Demo};
use crate::session::{Session, SessionId};
use crate::term_view;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// ターミナルを縦に並べて選び、選んだものを大きく表示する
    List,
    /// すべてのターミナルを画面内にタイル状に並べる
    Tile,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SendTarget {
    /// いま選択しているターミナル
    Active,
    /// チェックを付けたターミナル
    Checked,
    /// 全部
    All,
}

impl SendTarget {
    fn label(self) -> &'static str {
        match self {
            SendTarget::Active => "選択中のターミナル",
            SendTarget::Checked => "チェックしたターミナル",
            SendTarget::All => "すべてのターミナル",
        }
    }
}

const ACCENT: Color32 = Color32::from_rgb(0x61, 0xaf, 0xef);

pub struct App {
    ctx: egui::Context,
    sessions: Vec<Session>,
    next_id: SessionId,
    mode: Mode,
    active: Option<SessionId>,
    send_text: String,
    send_enter: bool,
    send_target: SendTarget,
    history: Vec<String>,
    history_pos: Option<usize>,
    renaming: Option<(SessionId, String)>,
    status: Option<String>,
    demo: Option<Demo>,
    /// すべての色を緑系に変換する
    mono_green: bool,
}

impl App {
    pub fn new(ctx: egui::Context) -> Self {
        let mut app = Self {
            ctx,
            sessions: Vec::new(),
            next_id: 1,
            mode: Mode::List,
            active: None,
            send_text: String::new(),
            send_enter: true,
            send_target: SendTarget::Active,
            history: Vec::new(),
            history_pos: None,
            renaming: None,
            status: None,
            demo: Demo::from_env(),
            mono_green: true,
        };
        app.new_session();
        app
    }

    fn new_session(&mut self) {
        let id = self.next_id;
        self.next_id += 1;
        match Session::spawn(id, format!("ターミナル {id}"), self.ctx.clone()) {
            Ok(s) => {
                self.sessions.push(s);
                self.active = Some(id);
            }
            Err(e) => self.status = Some(format!("起動に失敗しました: {e:#}")),
        }
    }

    fn close_session(&mut self, id: SessionId) {
        let idx = self.sessions.iter().position(|s| s.id == id);
        if let Some(idx) = idx {
            self.sessions.remove(idx);
            if self.active == Some(id) {
                let next = idx.min(self.sessions.len().saturating_sub(1));
                self.active = self.sessions.get(next).map(|s| s.id);
            }
        }
    }

    fn targets(&self) -> Vec<SessionId> {
        self.sessions
            .iter()
            .filter(|s| match self.send_target {
                SendTarget::Active => Some(s.id) == self.active,
                SendTarget::Checked => s.checked,
                SendTarget::All => true,
            })
            .map(|s| s.id)
            .collect()
    }

    fn send(&mut self, bytes: Option<&[u8]>) {
        let targets = self.targets();
        if targets.is_empty() {
            self.status = Some("送信先がありません".into());
            return;
        }
        for s in self.sessions.iter_mut().filter(|s| targets.contains(&s.id)) {
            match bytes {
                Some(b) => s.write(b),
                None => s.send_text(&self.send_text, self.send_enter),
            }
        }
        if bytes.is_none() {
            if !self.send_text.is_empty() && self.history.last() != Some(&self.send_text) {
                self.history.push(self.send_text.clone());
            }
            self.send_text.clear();
            self.history_pos = None;
        }
        self.status = Some(format!("{} 個のターミナルに送信しました", targets.len()));
    }

    // ---------------------------------------------------------------- 上部バー

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Terminal Manager");
            ui.separator();
            ui.selectable_value(&mut self.mode, Mode::List, "☰ リスト");
            ui.selectable_value(&mut self.mode, Mode::Tile, "▦ タイル");
            ui.separator();
            if ui.button("＋ 新しいターミナル").clicked() {
                self.new_session();
            }
            ui.separator();
            ui.checkbox(&mut self.mono_green, "緑一色")
                .on_hover_text("Claude Code などが指定する色も含めて、すべて緑系で表示します");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} 個", self.sessions.len()))
                        .color(ui.visuals().weak_text_color()),
                );
            });
        });
    }

    // ---------------------------------------------------------------- 送信バー

    fn send_bar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("送信先:");
            egui::ComboBox::from_id_salt("send_target")
                .selected_text(self.send_target.label())
                .show_ui(ui, |ui| {
                    for t in [SendTarget::Active, SendTarget::Checked, SendTarget::All] {
                        ui.selectable_value(&mut self.send_target, t, t.label());
                    }
                });
            let n = self.targets().len();
            ui.label(RichText::new(format!("({n} 個)")).color(ui.visuals().weak_text_color()));
            ui.checkbox(&mut self.send_enter, "末尾で Enter");
            if ui.button("Ctrl+C").on_hover_text("送信先に割り込み (Ctrl+C) を送る").clicked() {
                self.send(Some(&[0x03]));
            }
            if let Some(msg) = &self.status {
                ui.label(RichText::new(msg).color(ui.visuals().weak_text_color()));
            }
        });

        ui.horizontal(|ui| {
            let edit = egui::TextEdit::singleline(&mut self.send_text)
                .hint_text("コマンドを入力して Enter で送信  (↑↓ で履歴)")
                .font(FontId::monospace(14.0))
                .desired_width(ui.available_width() - 70.0);
            let resp = ui.add(edit);
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if resp.has_focus() {
                self.history_nav(ui);
            }
            if ui.button("送信 ▶").clicked() || enter {
                self.send(None);
                resp.request_focus();
            }
        });
        ui.add_space(4.0);
    }

    fn history_nav(&mut self, ui: &egui::Ui) {
        if self.history.is_empty() {
            return;
        }
        let (up, down) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
            )
        });
        if up {
            let pos = match self.history_pos {
                None => self.history.len() - 1,
                Some(p) => p.saturating_sub(1),
            };
            self.history_pos = Some(pos);
            self.send_text = self.history[pos].clone();
        } else if down {
            match self.history_pos {
                Some(p) if p + 1 < self.history.len() => {
                    self.history_pos = Some(p + 1);
                    self.send_text = self.history[p + 1].clone();
                }
                _ => {
                    self.history_pos = None;
                    self.send_text.clear();
                }
            }
        }
    }

    // ---------------------------------------------------------------- リストモード

    fn list_mode(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("session_list")
            .default_size(300.0)
            .size_range(220.0..=600.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut close = None;
                    let ids: Vec<SessionId> = self.sessions.iter().map(|s| s.id).collect();
                    for id in ids {
                        if self.session_card(ui, id) {
                            close = Some(id);
                        }
                        ui.add_space(6.0);
                    }
                    if let Some(id) = close {
                        self.close_session(id);
                    }
                    if ui.button("＋ 新しいターミナル").clicked() {
                        self.new_session();
                    }
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            let active = self.active;
            match self.sessions.iter_mut().find(|s| Some(s.id) == active) {
                Some(s) => {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&s.name).strong());
                        if s.exited() {
                            ui.label(RichText::new("終了しました").color(Color32::LIGHT_RED));
                        }
                    });
                    term_view::show(ui, s, self.mono_green);
                }
                None => {
                    ui.centered_and_justified(|ui| {
                        ui.label("ターミナルがありません。「＋ 新しいターミナル」で作成してください。");
                    });
                }
            }
        });
    }

    /// 一覧の 1 項目。閉じるボタンが押されたら true。
    fn session_card(&mut self, ui: &mut egui::Ui, id: SessionId) -> bool {
        let is_active = self.active == Some(id);
        let mut close = false;
        let mut select = false;
        let Some(idx) = self.sessions.iter().position(|s| s.id == id) else {
            return false;
        };

        let stroke = if is_active {
            Stroke::new(1.5, ACCENT)
        } else {
            Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color)
        };
        let frame = Frame::group(ui.style())
            .stroke(stroke)
            .inner_margin(Margin::same(8))
            .fill(if is_active {
                ui.visuals().selection.bg_fill.gamma_multiply(0.25)
            } else {
                ui.visuals().faint_bg_color
            });

        let resp = frame
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let s = &mut self.sessions[idx];
                    ui.checkbox(&mut s.checked, "")
                        .on_hover_text("チェックすると一括送信の対象になります");
                    self.name_label(ui, idx);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").on_hover_text("閉じる").clicked() {
                            close = true;
                        }
                        let s = &self.sessions[idx];
                        let (txt, color) = if s.exited() {
                            ("終了", Color32::LIGHT_RED)
                        } else {
                            ("実行中", Color32::from_rgb(0x98, 0xc3, 0x79))
                        };
                        ui.label(RichText::new(txt).small().color(color));
                    });
                });
                let preview = self.sessions[idx].preview_lines(3);
                let text = if preview.is_empty() {
                    " ".to_string()
                } else {
                    preview.join("\n")
                };
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(FontId::monospace(11.0))
                            .color(ui.visuals().weak_text_color()),
                    )
                    .truncate(),
                );
            })
            .response;

        if resp.interact(egui::Sense::click()).clicked() {
            select = true;
        }
        if select {
            self.active = Some(id);
        }
        close
    }

    /// 名前の表示。ダブルクリックで名前を変更できる。
    fn name_label(&mut self, ui: &mut egui::Ui, idx: usize) {
        let id = self.sessions[idx].id;
        let edit_id = ui.scope_id().with(("rename", id));
        if let Some((rid, buf)) = &mut self.renaming
            && *rid == id
        {
            let r = ui.add(
                egui::TextEdit::singleline(buf)
                    .id(edit_id)
                    .desired_width(140.0),
            );
            if r.lost_focus() {
                let name = buf.trim().to_string();
                if !name.is_empty() {
                    self.sessions[idx].name = name;
                }
                self.renaming = None;
            }
            return;
        }
        let name = self.sessions[idx].name.clone();
        let r = ui
            .add(egui::Label::new(RichText::new(&name).strong()).sense(egui::Sense::click()))
            .on_hover_text("クリックで選択 / ダブルクリックで名前を変更");
        if r.clicked() {
            self.active = Some(id);
        }
        if r.double_clicked() {
            self.renaming = Some((id, name));
            ui.memory_mut(|m| m.request_focus(edit_id));
        }
    }

    // ---------------------------------------------------------------- タイルモード

    fn tile_mode(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            let n = self.sessions.len();
            if n == 0 {
                ui.centered_and_justified(|ui| {
                    ui.label("ターミナルがありません。「＋ 新しいターミナル」で作成してください。");
                });
                return;
            }
            let cols = (n as f32).sqrt().ceil() as usize;
            let rows = n.div_ceil(cols);
            let gap = 6.0;
            let area = ui.available_rect_before_wrap();
            let w = (area.width() - gap * (cols as f32 - 1.0)) / cols as f32;
            let h = (area.height() - gap * (rows as f32 - 1.0)) / rows as f32;

            let mut close = None;
            let mut zoom = None;
            for i in 0..n {
                let (r, c) = (i / cols, i % cols);
                let min = area.min + egui::vec2(c as f32 * (w + gap), r as f32 * (h + gap));
                let cell = egui::Rect::from_min_size(min, egui::vec2(w, h));
                let is_active = self.active == Some(self.sessions[i].id);

                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(cell));
                let stroke = if is_active {
                    Stroke::new(2.0, ACCENT)
                } else {
                    Stroke::new(1.0, child.visuals().widgets.noninteractive.bg_stroke.color)
                };
                Frame::new()
                    .stroke(stroke)
                    .inner_margin(Margin::same(2))
                    .show(&mut child, |ui| {
                        ui.set_min_size(ui.available_size());
                        let s = &mut self.sessions[i];
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut s.checked, "")
                                .on_hover_text("チェックすると一括送信の対象になります");
                            ui.label(RichText::new(&s.name).strong());
                            if s.exited() {
                                ui.label(RichText::new("終了").small().color(Color32::LIGHT_RED));
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("×").on_hover_text("閉じる").clicked() {
                                        close = Some(s.id);
                                    }
                                    if ui
                                        .small_button("⛶")
                                        .on_hover_text("リストモードで大きく表示")
                                        .clicked()
                                    {
                                        zoom = Some(s.id);
                                    }
                                },
                            );
                        });
                        let resp = term_view::show(ui, s, self.mono_green);
                        if resp.clicked() || resp.has_focus() {
                            self.active = Some(s.id);
                        }
                    });
            }
            if let Some(id) = zoom {
                self.active = Some(id);
                self.mode = Mode::List;
            }
            if let Some(id) = close {
                self.close_session(id);
            }
        });
    }
}

impl App {
    /// `TM_DEMO_DIR` 指定時の自動操作 (動作確認用)。
    fn run_demo(&mut self, ui: &egui::Ui) {
        let Some(d) = &self.demo else { return };
        let now = ui.input(|i| i.time);
        let elapsed = now - d.step_started;
        let (step, dir) = (d.step, d.dir.clone());
        ui.ctx().request_repaint();
        let next = match step {
            0 => {
                self.new_session();
                self.new_session();
                true
            }
            1 if elapsed > 1.5 => {
                let cmds = [
                    "ls ~",
                    "echo こんにちは、日本語の表示テスト",
                    "printf '\\e[31m赤 \\e[32m緑 \\e[34m青\\e[0m\\n'; uname -a",
                ];
                for (s, c) in self.sessions.iter_mut().zip(cmds) {
                    s.send_text(c, true);
                }
                // TM_DEMO_CMD があれば、1 つ目のターミナルではそのコマンドを実行する
                if let Ok(cmd) = std::env::var("TM_DEMO_CMD") {
                    self.sessions[0].send_text(&cmd, true);
                }
                self.sessions[0].checked = true;
                self.sessions[2].checked = true;
                self.send_target = SendTarget::Checked;
                self.send_text = "echo 一括送信".into();
                self.send(None);
                self.send_text = "git status".into();
                self.active = Some(self.sessions[0].id);
                true
            }
            2 if elapsed > demo_wait() => {
                demo::request_screenshot(ui.ctx(), dir.join("list.png"));
                true
            }
            3 if elapsed > 0.5 => {
                self.mode = Mode::Tile;
                self.new_session();
                true
            }
            4 if elapsed > demo_wait() => {
                demo::request_screenshot(ui.ctx(), dir.join("tile.png"));
                true
            }
            5 if elapsed > 0.5 => {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                false
            }
            _ => false,
        };
        if next && let Some(d) = &mut self.demo {
            d.step += 1;
            d.step_started = now;
        }
    }
}

/// TM_DEMO_CMD 指定時は起動に時間がかかるので長めに待つ
fn demo_wait() -> f64 {
    if std::env::var_os("TM_DEMO_CMD").is_some() {
        6.0
    } else {
        1.5
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.run_demo(ui);
        egui::Panel::top("top_bar").show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("send_bar").show(ui, |ui| self.send_bar(ui));
        match self.mode {
            Mode::List => self.list_mode(ui),
            Mode::Tile => self.tile_mode(ui),
        }
    }
}
