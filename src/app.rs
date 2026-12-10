//! アプリ全体の画面: リストモード / タイルモードと送信バー。

use egui::{Color32, FontId, Frame, Margin, RichText, Stroke};

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use crate::demo::{self, Demo};
use crate::external::{self, ExternalTab};
use crate::session::{Session, SessionId};
use crate::startup::{self, StartupEntry};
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
    /// 既存の Terminal.app のタブ
    watcher: external::Watcher,
    show_external: bool,
    ext_tabs: Vec<ExternalTab>,
    ext_error: Option<String>,
    /// 一括送信の対象としてチェックされた外部タブ (tty)
    ext_checked: HashSet<String>,
    /// リストモードで選択中の外部タブ (tty)。`active` とどちらか一方だけが Some になる
    active_ext: Option<String>,
    /// 外部タブへの送信はスレッドで行うので、結果をここで受け取る
    ext_send_error: Arc<Mutex<Option<String>>>,
    /// 起動時に開くターミナル
    startup: Vec<StartupEntry>,
    /// 閉じる確認中の Terminal.app のタブ (tty)
    pending_close: Option<String>,
    /// 閉じる処理中の Terminal.app のタブ (一覧から先に消しておく)
    closing: Arc<Mutex<HashSet<String>>>,
}

impl App {
    pub fn new(ctx: egui::Context) -> Self {
        let ctx_for_watcher = ctx.clone();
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
            watcher: external::Watcher::start(ctx_for_watcher),
            show_external: external::SUPPORTED,
            ext_tabs: Vec::new(),
            ext_error: None,
            ext_checked: HashSet::new(),
            active_ext: None,
            ext_send_error: Arc::new(Mutex::new(None)),
            startup: Vec::new(),
            pending_close: None,
            closing: Arc::new(Mutex::new(HashSet::new())),
        };
        // デモのときは登録内容を使わず、毎回同じ状態から始める (TM_DEMO_LOAD_STARTUP で読み込む)
        // テストでは普段使いの登録ファイルを読まない
        if !cfg!(test) && (app.demo.is_none() || std::env::var_os("TM_DEMO_LOAD_STARTUP").is_some())
        {
            app.startup = startup::load();
        }
        if app.startup.is_empty() {
            app.new_session();
        } else {
            for e in app.startup.clone() {
                app.open_entry(&e);
            }
            if let Some(first) = app.sessions.first() {
                app.active = Some(first.id);
            }
        }
        app
    }

    fn new_session(&mut self) {
        self.open_session(None, None);
    }

    /// 登録したディレクトリでターミナルを開き、設定があれば Claude Code を起動する。
    fn open_entry(&mut self, e: &StartupEntry) {
        let before = self.sessions.len();
        self.open_session(Some(e.name.clone()), Some(&e.dir));
        if let (Some(cmd), true) = (e.startup_command(), self.sessions.len() > before)
            && let Some(s) = self.sessions.last_mut()
        {
            // シェルの起動前に書き込んでも、シェルが読み込める状態になってから実行される
            s.send_text(&cmd, true);
        }
    }

    fn open_session(&mut self, name: Option<String>, dir: Option<&std::path::Path>) {
        let id = self.next_id;
        self.next_id += 1;
        let name = name.unwrap_or_else(|| format!("ターミナル {id}"));
        let dir = dir.filter(|d| {
            let ok = d.is_dir();
            if !ok {
                self.status = Some(format!(
                    "{} が見つからないため、ホームで開きました",
                    d.display()
                ));
            }
            ok
        });
        match Session::spawn(id, name, dir, self.ctx.clone()) {
            Ok(s) => {
                self.sessions.push(s);
                self.select_internal(id);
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

    // ---------------------------------------------------------------- 起動時に開く登録

    fn add_startup(&mut self, entry: StartupEntry) {
        if self.startup.iter().any(|e| e.same_place(&entry)) {
            self.status = Some(format!("「{}」はすでに登録されています", entry.name));
            return;
        }
        let claude = if entry.claude.enabled {
            "。Claude Code も自動で起動します"
        } else {
            ""
        };
        self.status = Some(format!(
            "次回の起動時に開くよう登録しました: {} ({}){claude}",
            entry.name,
            entry.dir.display()
        ));
        self.startup.push(entry);
        self.save_startup();
    }

    fn save_startup(&mut self) {
        if let Err(e) = startup::save(&self.startup) {
            self.status = Some(format!("登録内容を保存できませんでした: {e:#}"));
        }
    }

    fn register_internal(&mut self, id: SessionId) {
        let Some(s) = self.sessions.iter().find(|s| s.id == id) else {
            return;
        };
        match s.cwd() {
            Ok(dir) => self.add_startup(StartupEntry::new(s.name.clone(), dir)),
            Err(e) => self.status = Some(format!("ディレクトリを取得できませんでした: {e:#}")),
        }
    }

    fn register_external(&mut self, tty: &str) {
        let Some(tab) = self.ext_tabs.iter().find(|t| t.tty == tty) else {
            return;
        };
        match startup::inspect_tty(tty) {
            Ok((dir, command)) => {
                let name = startup::name_from_title(&tab.title, &dir);
                let mut entry = StartupEntry::new(name, dir);
                // Claude Code が動いているタブなら、次回も Claude Code を auto モード・Remote Control 付きで起動する
                if command.contains("claude") {
                    entry.claude = startup::ClaudeOptions::all_on();
                }
                self.add_startup(entry);
            }
            Err(e) => self.status = Some(format!("ディレクトリを取得できませんでした: {e:#}")),
        }
    }

    fn startup_menu(&mut self, ui: &mut egui::Ui) {
        let action = startup_menu_button(ui, &mut self.startup);
        if action.removed || action.changed {
            self.save_startup();
        }
        if let Some(i) = action.open {
            let e = self.startup[i].clone();
            self.open_entry(&e);
        }
    }

    // ---------------------------------------------------------------- Terminal.app のタブを閉じる

    /// 閉じる前の確認ダイアログ。
    fn close_confirm(&mut self, ctx: &egui::Context) {
        let Some(tty) = self.pending_close.clone() else {
            return;
        };
        let Some(tab) = self.ext_tabs.iter().find(|t| t.tty == tty).cloned() else {
            self.pending_close = None;
            return;
        };
        let mut decided: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::unique("close_external")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.heading("Terminal.app のタブを閉じますか？");
            ui.add_space(8.0);
            ui.label(RichText::new(tab.display_name()).strong());
            ui.add_space(4.0);
            if tab.busy {
                ui.label(
                    RichText::new("このタブではコマンド (Claude Code など) が動いています。閉じると終了します。")
                        .color(Color32::from_rgb(0xe5, 0xc0, 0x7b)),
                );
            } else {
                ui.label("このタブのシェルを終了して、閉じます。");
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui
                    .button(RichText::new("閉じる").color(Color32::LIGHT_RED))
                    .clicked()
                {
                    decided = Some(true);
                }
                if ui.button("キャンセル").clicked() {
                    decided = Some(false);
                }
            });
        });
        if modal.should_close() && decided.is_none() {
            decided = Some(false);
        }
        match decided {
            Some(true) => {
                self.pending_close = None;
                self.close_external(tty);
            }
            Some(false) => self.pending_close = None,
            None => {}
        }
    }

    fn close_external(&mut self, tty: String) {
        self.closing.lock().unwrap().insert(tty.clone());
        if self.active_ext.as_ref() == Some(&tty) {
            self.active_ext = None;
            self.active = self.sessions.first().map(|s| s.id);
        }
        self.ext_checked.remove(&tty);
        *self.ext_send_error.lock().unwrap() = None;
        self.status = Some("Terminal.app のタブを閉じています…".into());
        let err = Arc::clone(&self.ext_send_error);
        let closing = Arc::clone(&self.closing);
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            if let Err(e) = external::close(&tty) {
                *err.lock().unwrap() = Some(format!("{e:#}"));
            }
            // 失敗したときは一覧に戻す (成功したときは次の取得でタブが消える)
            std::thread::sleep(std::time::Duration::from_secs(3));
            closing.lock().unwrap().remove(&tty);
            ctx.request_repaint();
        });
    }

    fn select_internal(&mut self, id: SessionId) {
        self.active = Some(id);
        self.active_ext = None;
        // 選んだターミナルに、そのままキーボードで入力できるようにする
        self.ctx
            .memory_mut(|m| m.request_focus(term_view::focus_id(id)));
    }

    fn select_external(&mut self, tty: String) {
        self.active_ext = Some(tty);
        self.active = None;
    }

    /// 送信先: (アプリ内のターミナル, 外部タブの tty)
    fn targets(&self) -> (Vec<SessionId>, Vec<String>) {
        let internal = self
            .sessions
            .iter()
            .filter(|s| match self.send_target {
                SendTarget::Active => Some(s.id) == self.active,
                SendTarget::Checked => s.checked,
                SendTarget::All => true,
            })
            .map(|s| s.id)
            .collect();
        let external = self
            .ext_tabs
            .iter()
            .filter(|t| match self.send_target {
                SendTarget::Active => self.active_ext.as_ref() == Some(&t.tty),
                SendTarget::Checked => self.ext_checked.contains(&t.tty),
                SendTarget::All => true,
            })
            .map(|t| t.tty.clone())
            .collect();
        (internal, external)
    }

    fn send(&mut self, bytes: Option<&[u8]>) {
        let (targets, ext_targets) = self.targets();
        if targets.is_empty() && ext_targets.is_empty() {
            self.status = Some("送信先がありません".into());
            return;
        }
        for s in self.sessions.iter_mut().filter(|s| targets.contains(&s.id)) {
            match bytes {
                Some(b) => s.write(b),
                None => s.send_text(&self.send_text, self.send_enter),
            }
        }
        // Terminal.app のタブには「Enter 付きのテキスト」しか送れない
        let mut skipped = 0;
        let mut ext_sent = 0;
        if !ext_targets.is_empty() {
            if bytes.is_some() || !self.send_enter {
                skipped = ext_targets.len();
            } else {
                *self.ext_send_error.lock().unwrap() = None;
                for tty in ext_targets {
                    let text = self.send_text.clone();
                    let err = Arc::clone(&self.ext_send_error);
                    let ctx = self.ctx.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = external::send(&tty, &text) {
                            *err.lock().unwrap() = Some(format!("{e:#}"));
                            ctx.request_repaint();
                        }
                    });
                    ext_sent += 1;
                }
            }
        }
        if bytes.is_none() {
            if !self.send_text.is_empty() && self.history.last() != Some(&self.send_text) {
                self.history.push(self.send_text.clone());
            }
            self.send_text.clear();
            self.history_pos = None;
        }
        let mut msg = format!("{} 個のターミナルに送信しました", targets.len() + ext_sent);
        if skipped > 0 {
            msg += &format!(
                " ({skipped} 個の Terminal.app のタブは、Enter 付きのテキストしか送れないため送っていません)"
            );
        }
        self.status = Some(msg);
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
            self.startup_menu(ui);
            ui.separator();
            ui.checkbox(&mut self.mono_green, "緑一色")
                .on_hover_text("Claude Code などが指定する色も含めて、すべて緑系で表示します");
            if external::SUPPORTED
                && ui
                .checkbox(&mut self.show_external, "Terminal.app のタブも表示")
                .on_hover_text("すでに開いている Terminal.app のタブを一覧に加え、送信先にできるようにします")
                .changed()
            {
                self.watcher
                    .enabled
                    .store(self.show_external, std::sync::atomic::Ordering::Relaxed);
            }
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
            let n = {
                let (a, b) = self.targets();
                a.len() + b.len()
            };
            ui.label(RichText::new(format!("({n} 個)")).color(ui.visuals().weak_text_color()));
            ui.checkbox(&mut self.send_enter, "末尾で Enter");
            if ui
                .button("Ctrl+C")
                .on_hover_text("送信先に割り込み (Ctrl+C) を送る")
                .clicked()
            {
                self.send(Some(&[0x03]));
            }
            if let Some(e) = self.ext_send_error.lock().unwrap().as_ref() {
                ui.label(RichText::new(e).color(Color32::LIGHT_RED));
            } else if let Some(msg) = &self.status {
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
            .default_size(
                std::env::var("TM_DEMO_LIST_WIDTH")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(300.0),
            )
            .size_range(220.0..=600.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label(RichText::new("このアプリのターミナル").small().weak());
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

                    if self.show_external {
                        ui.add_space(12.0);
                        ui.label(RichText::new("Terminal.app のタブ").small().weak());
                        if let Some(e) = &self.ext_error {
                            ui.label(RichText::new(e).small().color(Color32::LIGHT_RED));
                        } else if self.ext_tabs.is_empty() {
                            ui.label(RichText::new("開いているタブはありません").small().weak());
                        }
                        for i in 0..self.ext_tabs.len() {
                            self.external_card(ui, i);
                            ui.add_space(6.0);
                        }
                    }
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(tty) = self.active_ext.clone() {
                match self.ext_tabs.iter().find(|t| t.tty == tty) {
                    Some(tab) => {
                        let tab = tab.clone();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tab.display_name()).strong());
                            ui.label(
                                RichText::new("Terminal.app (表示のみ・送信バーから送れます)")
                                    .small()
                                    .weak(),
                            );
                            if ui.small_button("↗ Terminal.app で開く").clicked() {
                                let _ = external::focus(&tab.tty);
                            }
                        });
                        term_view::show_text(ui, &tab.contents, ("list", &tab.tty));
                    }
                    None => {
                        ui.centered_and_justified(|ui| {
                            ui.label("このタブは閉じられました。");
                        });
                    }
                }
                return;
            }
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
                        ui.label("左の一覧からターミナルを選んでください。");
                    });
                }
            }
        });
    }

    /// クリックで選択できる一覧の項目。
    /// クリック判定を中身より先に登録するので、中のボタン (★ や ×) のクリックは横取りしない。
    fn clickable_card(
        ui: &mut egui::Ui,
        is_active: bool,
        add_contents: impl FnOnce(&mut egui::Ui),
    ) -> egui::Response {
        ui.scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
            Self::card_frame(ui, is_active).show(ui, add_contents);
        })
        .response
    }

    fn card_frame(ui: &egui::Ui, is_active: bool) -> Frame {
        let stroke = if is_active {
            Stroke::new(1.5, ACCENT)
        } else {
            Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color)
        };
        Frame::group(ui.style())
            .stroke(stroke)
            .inner_margin(Margin::same(8))
            .fill(if is_active {
                ui.visuals().selection.bg_fill.gamma_multiply(0.25)
            } else {
                ui.visuals().faint_bg_color
            })
    }

    /// プレビュー。1 行ずつ、はみ出す分は「…」で切って表示する。
    fn preview_label(ui: &mut egui::Ui, lines: Vec<String>) {
        let lines = if lines.is_empty() {
            vec![" ".to_string()]
        } else {
            lines
        };
        for line in lines {
            // ラベル部品を置くとカード (選択) のクリックを妨げるので、部品を使わずに直接描く
            let galley = egui::WidgetText::from(
                RichText::new(line)
                    .font(FontId::monospace(11.0))
                    .color(ui.visuals().weak_text_color()),
            )
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                ui.available_width(),
                egui::TextStyle::Monospace,
            );
            let (_, rect) = ui.allocate_space(galley.size());
            ui.painter()
                .galley(rect.min, galley, ui.visuals().weak_text_color());
        }
    }

    /// 名前を、残りの幅に収まるよう「…」で切って表示する。
    /// 右側のボタン類を先に並べてから呼ぶこと (`header_title` 参照)。
    fn title_label(ui: &mut egui::Ui, text: String) -> egui::Response {
        ui.add(
            egui::Label::new(RichText::new(text).strong())
                .truncate()
                .sense(egui::Sense::click()),
        )
    }

    /// 状態を色付きの丸で示す (マウスを乗せると文字で出す)。名前の幅を広く取るため。
    fn status_dot(ui: &mut egui::Ui, text: &str, color: Color32) {
        ui.label(RichText::new("●").small().color(color))
            .on_hover_text(text);
    }

    /// 右から左へボタン類を並べたあとの残りの幅に、左詰めで名前などを置く。
    fn header_title<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), add)
            .inner
    }

    /// Terminal.app のタブの一覧項目。
    fn external_card(&mut self, ui: &mut egui::Ui, i: usize) {
        let tab = self.ext_tabs[i].clone();
        let is_active = self.active_ext.as_ref() == Some(&tab.tty);
        let mut register = false;
        let mut close = false;
        let resp = Self::clickable_card(ui, is_active, |ui| {
            ui.set_width(ui.available_width());
            let mut title_clicked = false;
            ui.horizontal(|ui| {
                self.ext_checkbox(ui, &tab.tty);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("×")
                        .on_hover_text("このタブを閉じる")
                        .clicked()
                    {
                        close = true;
                    }
                    if ui
                        .small_button("↗")
                        .on_hover_text("Terminal.app で開く")
                        .clicked()
                    {
                        let _ = external::focus(&tab.tty);
                    }
                    if ui
                        .small_button("★")
                        .on_hover_text("今いるディレクトリを、次回の起動時に開くよう登録します")
                        .clicked()
                    {
                        register = true;
                    }
                    let (txt, color) = if tab.busy {
                        ("実行中", Color32::from_rgb(0x98, 0xc3, 0x79))
                    } else {
                        ("待機中", ui.visuals().weak_text_color())
                    };
                    Self::status_dot(ui, txt, color);
                    Self::header_title(ui, |ui| {
                        title_clicked = Self::title_label(ui, tab.display_name())
                            .on_hover_text(tab.display_name())
                            .clicked();
                    });
                });
            });
            if title_clicked {
                self.select_external(tab.tty.clone());
            }
            Self::preview_label(ui, tab.preview_lines(3));
        });
        if register {
            self.register_external(&tab.tty);
        }
        if close {
            self.pending_close = Some(tab.tty.clone());
        }
        if resp.clicked() {
            self.select_external(tab.tty);
        }
    }

    fn ext_checkbox(&mut self, ui: &mut egui::Ui, tty: &str) {
        let mut checked = self.ext_checked.contains(tty);
        if ui
            .checkbox(&mut checked, "")
            .on_hover_text("チェックすると一括送信の対象になります")
            .changed()
        {
            if checked {
                self.ext_checked.insert(tty.to_string());
            } else {
                self.ext_checked.remove(tty);
            }
        }
    }

    /// 一覧の 1 項目。閉じるボタンが押されたら true。
    fn session_card(&mut self, ui: &mut egui::Ui, id: SessionId) -> bool {
        let is_active = self.active == Some(id);
        let mut close = false;
        let mut select = false;
        let mut register = false;
        let Some(idx) = self.sessions.iter().position(|s| s.id == id) else {
            return false;
        };
        let resp = Self::clickable_card(ui, is_active, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let s = &mut self.sessions[idx];
                ui.checkbox(&mut s.checked, "")
                    .on_hover_text("チェックすると一括送信の対象になります");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("閉じる").clicked() {
                        close = true;
                    }
                    if ui
                        .small_button("★")
                        .on_hover_text("今いるディレクトリを、次回の起動時に開くよう登録します")
                        .clicked()
                    {
                        register = true;
                    }
                    let s = &self.sessions[idx];
                    let (txt, color) = if s.exited() {
                        ("終了", Color32::LIGHT_RED)
                    } else {
                        ("実行中", Color32::from_rgb(0x98, 0xc3, 0x79))
                    };
                    Self::status_dot(ui, txt, color);
                    Self::header_title(ui, |ui| self.name_label(ui, idx));
                });
            });
            Self::preview_label(ui, self.sessions[idx].preview_lines(3));
        });

        if resp.clicked() {
            select = true;
        }
        if select {
            self.select_internal(id);
        }
        if register {
            self.register_internal(id);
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
                    .desired_width(ui.available_width()),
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
        let r = Self::title_label(ui, name.clone()).on_hover_text(format!(
            "{name}\nクリックで選択 / ダブルクリックで名前を変更"
        ));
        if r.clicked() {
            self.select_internal(id);
        }
        if r.double_clicked() {
            self.renaming = Some((id, name));
            ui.memory_mut(|m| m.request_focus(edit_id));
        }
    }

    // ---------------------------------------------------------------- タイルモード

    fn tile_mode(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            let n_int = self.sessions.len();
            let n_ext = if self.show_external { self.ext_tabs.len() } else { 0 };
            let n = n_int + n_ext;
            if n == 0 {
                ui.centered_and_justified(|ui| {
                    ui.label("ターミナルがありません。「＋ 新しいターミナル」で作成してください。");
                });
                return;
            }
            let gap = TILE_GAP;
            let area = ui.available_rect_before_wrap();
            let (cols, _rows, w, h) = tile_layout(n, area.size());

            let mut close = None;
            let mut zoom = None;
            let mut zoom_ext = None;
            let mut register = None;
            let mut register_ext = None;
            let mut close_ext = None;
            for i in 0..n {
                let (r, c) = (i / cols, i % cols);
                let min = area.min + egui::vec2(c as f32 * (w + gap), r as f32 * (h + gap));
                let cell = egui::Rect::from_min_size(min, egui::vec2(w, h));
                let is_active = if i < n_int {
                    self.active == Some(self.sessions[i].id)
                } else {
                    self.active_ext.as_ref() == Some(&self.ext_tabs[i - n_int].tty)
                };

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
                        if i >= n_int {
                            let tab = self.ext_tabs[i - n_int].clone();
                            ui.horizontal(|ui| {
                                self.ext_checkbox(ui, &tab.tty);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button("×")
                                            .on_hover_text("このタブを閉じる")
                                            .clicked()
                                        {
                                            close_ext = Some(tab.tty.clone());
                                        }
                                        if ui
                                            .small_button("↗")
                                            .on_hover_text("Terminal.app で開く")
                                            .clicked()
                                        {
                                            let _ = external::focus(&tab.tty);
                                        }
                                        if ui
                                            .small_button("拡大")
                                            .on_hover_text("リストモードで大きく表示")
                                            .clicked()
                                        {
                                            zoom_ext = Some(tab.tty.clone());
                                        }
                                        if ui.small_button("★").on_hover_text("今いるディレクトリを、次回の起動時に開くよう登録します").clicked() {
                                            register_ext = Some(tab.tty.clone());
                                        }
                                        Self::header_title(ui, |ui| {
                                            Self::title_label(ui, tab.display_name())
                                                .on_hover_text(tab.display_name());
                                        });
                                    },
                                );
                            });
                            if term_view::show_text(ui, &tab.contents, ("tile", &tab.tty)).clicked() {
                                self.active_ext = Some(tab.tty.clone());
                                self.active = None;
                            }
                            return;
                        }
                        let s = &mut self.sessions[i];
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut s.checked, "")
                                .on_hover_text("チェックすると一括送信の対象になります");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("×").on_hover_text("閉じる").clicked() {
                                        close = Some(s.id);
                                    }
                                    if ui
                                        .small_button("拡大")
                                        .on_hover_text("リストモードで大きく表示")
                                        .clicked()
                                    {
                                        zoom = Some(s.id);
                                    }
                                    if ui.small_button("★").on_hover_text("今いるディレクトリを、次回の起動時に開くよう登録します").clicked() {
                                        register = Some(s.id);
                                    }
                                    if s.exited() {
                                        ui.label(RichText::new("終了").small().color(Color32::LIGHT_RED));
                                    }
                                    Self::header_title(ui, |ui| {
                                        Self::title_label(ui, s.name.clone())
                                            .on_hover_text(s.name.clone());
                                    });
                                },
                            );
                        });
                        let resp = term_view::show(ui, s, self.mono_green);
                        if resp.clicked() || resp.has_focus() {
                            self.active = Some(s.id);
                            self.active_ext = None;
                        }
                    });
            }
            if let Some(id) = zoom {
                self.select_internal(id);
                self.mode = Mode::List;
            }
            if let Some(tty) = zoom_ext {
                self.select_external(tty);
                self.mode = Mode::List;
            }
            if let Some(id) = register {
                self.register_internal(id);
            }
            if let Some(tty) = register_ext {
                self.register_external(&tty);
            }
            if close_ext.is_some() {
                self.pending_close = close_ext;
            }
            if let Some(id) = close {
                self.close_session(id);
            }
        });
    }
}

const TILE_GAP: f32 = 6.0;
/// タイル 1 枚の縦横比の目安 (ターミナルは横長のほうが読みやすい)
const TILE_ASPECT: f32 = 1.6;

/// `n` 枚のタイルを、スクロールせずに `avail` の中に全部並べるときの (列数, 行数, 幅, 高さ)。
/// 列数は、目安の縦横比で比べたときにタイルが一番大きくなるものを選ぶ。
fn tile_layout(n: usize, avail: egui::Vec2) -> (usize, usize, f32, f32) {
    let n = n.max(1);
    let size = |cols: usize| {
        let rows = n.div_ceil(cols);
        let w = (avail.x - TILE_GAP * (cols as f32 - 1.0)) / cols as f32;
        let h = (avail.y - TILE_GAP * (rows as f32 - 1.0)) / rows as f32;
        (rows, w, h)
    };
    // 目安の縦横比に収めたときの面積 (横長すぎる・縦長すぎるタイルは、使いにくい分を割り引く)
    let score = |w: f32, h: f32| {
        let (w, h) = (w.max(0.0), h.max(0.0));
        let fitted_w = w.min(h * TILE_ASPECT);
        fitted_w * (fitted_w / TILE_ASPECT)
    };
    let cols = (1..=n)
        .max_by(|&a, &b| {
            let (_, wa, ha) = size(a);
            let (_, wb, hb) = size(b);
            // 同じくらいなら列の少ないほう (行が揃いやすい) を選ぶ
            score(wa, ha).total_cmp(&score(wb, hb)).then(b.cmp(&a))
        })
        .unwrap_or(1);
    let (rows, w, h) = size(cols);
    (cols, rows, w, h)
}

/// 「★ 起動時に開く」メニューで行われた操作。
#[derive(Default)]
struct StartupMenuAction {
    /// 「開く」を押した登録
    open: Option<usize>,
    /// 登録を外した
    removed: bool,
    /// オプションを変えた
    changed: bool,
}

/// 「★ 起動時に開く」メニュー。登録の削除とオプションの変更は `entries` に直接反映する。
fn startup_menu_button(ui: &mut egui::Ui, entries: &mut Vec<StartupEntry>) -> StartupMenuAction {
    let mut action = StartupMenuAction::default();
    let label = format!("★ 起動時に開く ({})", entries.len());
    // チェックボックスを押すたびに閉じないよう、メニューの外をクリックしたときだけ閉じる
    let config = egui::containers::menu::MenuConfig::new()
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    egui::containers::menu::MenuButton::new(label)
        .config(config)
        .ui(ui, |ui| {
            if entries.is_empty() {
                ui.label("まだ登録がありません。");
                ui.label(
                    RichText::new("各ターミナルの ★ ボタンで、今いるディレクトリを登録できます。")
                        .small()
                        .weak(),
                );
                return;
            }
            ui.label(
                RichText::new("次回の起動時に、この順で開きます")
                    .small()
                    .weak(),
            );
            let mut remove = None;
            for (i, e) in entries.iter_mut().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    if ui.small_button("×").on_hover_text("登録を外す").clicked() {
                        remove = Some(i);
                    }
                    if ui
                        .small_button("開く")
                        .on_hover_text("今すぐ開く")
                        .clicked()
                    {
                        action.open = Some(i);
                    }
                    ui.label(RichText::new(&e.name).strong());
                    ui.label(RichText::new(e.dir.display().to_string()).small().weak());
                });
                // Claude Code を自動で起動する設定
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    action.changed |= ui
                        .checkbox(&mut e.claude.enabled, "Claude Code を起動")
                        .on_hover_text("開いたターミナルで claude を実行します")
                        .changed();
                    ui.add_enabled_ui(e.claude.enabled, |ui| {
                        action.changed |= ui
                            .checkbox(&mut e.claude.auto_mode, "auto モード")
                            .on_hover_text("--permission-mode auto")
                            .changed();
                        action.changed |= ui
                            .checkbox(&mut e.claude.remote_control, "Remote Control")
                            .on_hover_text(format!("--remote-control '{}'", e.name))
                            .changed();
                        action.changed |= ui
                            .checkbox(&mut e.claude.continue_last, "前回の会話を続ける")
                            .on_hover_text("--continue (このディレクトリの最後の会話を再開)")
                            .changed();
                    });
                });
                if let Some(cmd) = e.startup_command() {
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.label(
                            RichText::new(format!("実行するコマンド: {cmd}"))
                                .small()
                                .monospace()
                                .weak(),
                        );
                    });
                }
            }
            if let Some(i) = remove {
                entries.remove(i);
                action.removed = true;
            }
            if action.open.is_some() {
                // 開いたターミナルが見えるよう、メニューは閉じる
                ui.close();
            }
        });
    action
}

impl App {
    /// `TM_DEMO_DIR` 指定時の自動操作 (動作確認用)。
    fn run_demo(&mut self, ui: &egui::Ui) {
        let Some(d) = &self.demo else { return };
        let now = ui.input(|i| i.time);
        let elapsed = now - d.step_started;
        let (step, dir) = (d.step, d.dir.clone());
        ui.ctx().request_repaint();
        // TM_DEMO_PREEDIT があれば、リストの画面を撮る前に、1 つ目のターミナルを選んで
        // 日本語入力の変換中の文字を送る (変換中の表示の確認用)
        if step == 2
            && let Ok(text) = std::env::var("TM_DEMO_PREEDIT")
        {
            let (clicked, sent) = (d.clicked, d.preedit_sent);
            if !clicked && elapsed > 0.3 {
                if let Some(id) = self.sessions.first().map(|s| s.id) {
                    self.select_internal(id);
                }
                if let Some(d) = &mut self.demo {
                    d.clicked = true;
                }
            } else if clicked && !sent && elapsed > 0.8 {
                ui.ctx().input_mut(|i| {
                    i.events.push(egui::Event::Ime(egui::ImeEvent::Preedit {
                        text,
                        active_range_chars: None,
                    }))
                });
                if let Some(d) = &mut self.demo {
                    d.preedit_sent = true;
                }
            }
        }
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
                // TM_DEMO_SELECT があれば、文字を選んだ状態で撮る (選択の色の確認用)
                if std::env::var_os("TM_DEMO_SELECT").is_some()
                    && let Some(s) = self.sessions.first_mut()
                {
                    s.selection = Some(crate::selection::Selection::new((1, 2), (3, 12)));
                }
                demo::request_screenshot(ui.ctx(), dir.join("list.png"));
                true
            }
            3 if elapsed > 0.5 => {
                self.mode = Mode::Tile;
                self.new_session();
                // TM_DEMO_CLOSE_DIALOG があれば、閉じる確認ダイアログを出した状態で撮る (閉じはしない)
                if std::env::var_os("TM_DEMO_CLOSE_DIALOG").is_some() {
                    self.pending_close = self.ext_tabs.last().map(|t| t.tty.clone());
                }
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
        if self.show_external {
            let snap = self.watcher.snapshot.lock().unwrap();
            let closing = self.closing.lock().unwrap();
            self.ext_tabs = snap
                .tabs
                .iter()
                .filter(|t| !closing.contains(&t.tty))
                .cloned()
                .collect();
            self.ext_error = snap.error.clone();
        } else {
            self.ext_tabs.clear();
            self.ext_error = None;
        }
        self.run_demo(ui);
        self.close_confirm(&ui.ctx().clone());
        egui::Panel::top("top_bar").show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("send_bar").show(ui, |ui| self.send_bar(ui));
        match self.mode {
            Mode::List => self.list_mode(ui),
            Mode::Tile => self.tile_mode(ui),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2, RawInput, Rect};

    /// 1 フレーム分の UI。実際のカードと同じく、ボタンとプレビューを置く。
    /// (カードのクリック, ボタンのクリック, ボタンの位置, プレビューの位置) を返す。
    fn frame(ctx: &egui::Context, events: Vec<Event>) -> (bool, bool, Rect, Rect) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0))),
            events,
            ..Default::default()
        };
        let mut out = (false, false, Rect::NOTHING, Rect::NOTHING);
        let mut full = ctx.run_ui(input, |ui| {
            let mut button_clicked = false;
            let mut button_rect = Rect::NOTHING;
            let mut preview_rect = Rect::NOTHING;
            let card = App::clickable_card(ui, false, |ui| {
                ui.set_width(ui.available_width());
                let b = ui.button("★");
                button_clicked = b.clicked();
                button_rect = b.rect;
                let top = ui.cursor().top();
                App::preview_label(ui, vec!["preview line".into()]);
                preview_rect =
                    Rect::from_x_y_ranges(ui.min_rect().x_range(), top..=ui.cursor().top());
            });
            out = (card.clicked(), button_clicked, button_rect, preview_rect);
        });
        // 描画しないので、フォントのテクスチャ更新は捨てる
        full.textures_delta.clear();
        out
    }

    fn click_at(ctx: &egui::Context, pos: Pos2) -> (bool, bool) {
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(ctx, vec![Event::PointerMoved(pos)]);
        frame(ctx, vec![press(true)]);
        let (card, button, _, _) = frame(ctx, vec![press(false)]);
        (card, button)
    }

    /// 「★ 起動時に開く」メニューを表示する 1 フレーム。メニューのボタンの位置を返す。
    fn menu_frame(
        ctx: &egui::Context,
        entries: &mut Vec<StartupEntry>,
        events: Vec<Event>,
    ) -> Rect {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        let mut button = Rect::NOTHING;
        let mut full = ctx.run_ui(input, |ui| {
            let before = ui.cursor().min;
            startup_menu_button(ui, entries);
            button = Rect::from_min_max(before, ui.min_rect().max);
        });
        full.textures_delta.clear();
        button
    }

    fn click(ctx: &egui::Context, entries: &mut Vec<StartupEntry>, pos: Pos2) {
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        menu_frame(ctx, entries, vec![Event::PointerMoved(pos)]);
        menu_frame(ctx, entries, vec![press(true)]);
        menu_frame(ctx, entries, vec![press(false)]);
        menu_frame(ctx, entries, vec![]);
    }

    /// 開いているメニュー (前面のレイヤー) の範囲。
    fn open_menu_rect(ctx: &egui::Context) -> Option<Rect> {
        ctx.memory(|m| {
            m.layer_ids()
                .filter(|l| l.order == egui::Order::Foreground)
                .find_map(|l| m.area_rect(l.id))
        })
    }

    #[test]
    fn startup_menu_stays_open_while_toggling_options() {
        let ctx = egui::Context::default();
        let mut entries = vec![StartupEntry::new("proj".into(), "/tmp".into())];
        let button = menu_frame(&ctx, &mut entries, vec![]);
        click(&ctx, &mut entries, button.center());
        assert!(egui::Popup::is_any_open(&ctx), "ボタンでメニューが開くこと");
        let menu = open_menu_rect(&ctx).unwrap();

        // 「Claude Code を起動」の文字の上を、上から順にクリックして探す
        // (左端は上の行の「×」「開く」ボタンと重なるので、少し右をクリックする)
        let mut y = menu.top() + 4.0;
        while !entries[0].claude.enabled && y < menu.bottom() {
            click(&ctx, &mut entries, Pos2::new(menu.left() + 80.0, y));
            assert!(
                egui::Popup::is_any_open(&ctx),
                "メニューの中をクリックしても閉じないこと"
            );
            y += 4.0;
        }
        assert!(entries[0].claude.enabled, "チェックボックスが押せること");

        // 続けて別のチェックボックス (auto モード) も押せる
        let mut y = menu.top() + 4.0;
        while !entries[0].claude.auto_mode && y < menu.bottom() {
            click(&ctx, &mut entries, Pos2::new(menu.left() + 190.0, y));
            y += 4.0;
        }
        assert!(
            entries[0].claude.auto_mode,
            "続けて別のオプションも押せること"
        );
        assert!(
            egui::Popup::is_any_open(&ctx),
            "押したあともメニューが開いたままのこと"
        );

        // メニューの外をクリックすると閉じる
        click(&ctx, &mut entries, Pos2::new(780.0, 580.0));
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "メニューの外をクリックすると閉じること"
        );
    }

    #[test]
    fn tiles_always_fit_on_one_screen() {
        let avail = egui::vec2(1600.0, 900.0);
        for n in 1..=12 {
            let (cols, rows, w, h) = tile_layout(n, avail);
            assert!(cols * rows >= n, "{n} 枚が全部入ること");
            let total_w = w * cols as f32 + TILE_GAP * (cols as f32 - 1.0);
            let total_h = h * rows as f32 + TILE_GAP * (rows as f32 - 1.0);
            assert!(
                total_w <= avail.x + 0.5 && total_h <= avail.y + 0.5,
                "{n} 枚が画面に収まること"
            );
            // 空きの行ができない
            assert!(cols * (rows - 1) < n, "{n} 枚で空の行ができないこと");
        }
        // 横長の画面で 2 枚なら横に並ぶ、4 枚なら 2×2
        assert_eq!(tile_layout(2, avail).0, 2);
        assert_eq!(tile_layout(4, avail).0, 2);
        // 縦長の画面で 2 枚なら縦に並ぶ
        assert_eq!(tile_layout(2, egui::vec2(800.0, 1400.0)).0, 1);
    }

    #[test]
    fn button_inside_card_receives_click() {
        let ctx = egui::Context::default();
        let (_, _, button_rect, _) = frame(&ctx, vec![]);
        let (card, button) = click_at(&ctx, button_rect.center());
        assert!(button, "カードの中のボタンが押せること");
        assert!(!card, "ボタンを押したときはカードの選択にならないこと");
    }

    #[test]
    fn clicking_card_outside_button_selects_card() {
        let ctx = egui::Context::default();
        let (_, _, button_rect, preview_rect) = frame(&ctx, vec![]);
        // ボタンの右側の余白
        let pos = Pos2::new(button_rect.right() + 40.0, button_rect.center().y);
        let (card, button) = click_at(&ctx, pos);
        assert!(card, "余白をクリックするとカードが選択されること");
        assert!(!button);
        // プレビューの文字の上 (前のクリックと続けてダブルクリック扱いにならないよう、新しい状態で試す)
        let ctx = egui::Context::default();
        frame(&ctx, vec![]);
        let pos = Pos2::new(preview_rect.left() + 10.0, preview_rect.center().y);
        let (card, _) = click_at(&ctx, pos);
        assert!(card, "プレビューをクリックしてもカードが選択されること");
    }
}

#[cfg(test)]
mod tile_scroll_tests {
    use super::*;
    use egui::{Event, Pos2, RawInput, Rect};

    fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.tile_mode(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn terminal_in_tile_scrolls_back_with_wheel() {
        let ctx = egui::Context::default();
        let mut app = App::new(ctx.clone());
        app.show_external = false;
        app.watcher
            .enabled
            .store(false, std::sync::atomic::Ordering::Relaxed);
        app.mode = Mode::Tile;
        // タイル全体がスクロールできるくらい (6 枚) 並べる
        for _ in 0..5 {
            app.new_session();
        }
        frame(&ctx, &mut app, vec![]);

        app.sessions[0].send_text("seq 1 300", true);
        for _ in 0..150 {
            frame(&ctx, &mut app, vec![]);
            if app.sessions[0].with_screen(|s| s.scrollback_len() > 50) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(app.sessions[0].with_screen(|s| s.scrollback_len() > 50));

        // 左上のタイル (1 つ目のターミナル) の真ん中でホイールを上に回す
        let pos = Pos2::new(300.0, 200.0);
        frame(&ctx, &mut app, vec![Event::PointerMoved(pos)]);
        frame(
            &ctx,
            &mut app,
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 200.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Default::default(),
            }],
        );
        for _ in 0..30 {
            frame(&ctx, &mut app, vec![]);
        }
        let pos_back = app.sessions[0].with_screen(|s| s.scrollback());
        assert!(pos_back > 0, "タイルの中のターミナルがさかのぼること");
    }

    fn wheel_up_on_first_tile(ctx: &egui::Context, app: &mut App) {
        let pos = Pos2::new(300.0, 200.0);
        frame(ctx, app, vec![Event::PointerMoved(pos)]);
        frame(
            ctx,
            app,
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 200.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Default::default(),
            }],
        );
        for _ in 0..30 {
            frame(ctx, app, vec![]);
        }
    }

    fn wait_for(ctx: &egui::Context, app: &mut App, text: &str) -> bool {
        for _ in 0..150 {
            frame(ctx, app, vec![]);
            if app.sessions[0].with_screen(|s| s.contents().contains(text)) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        false
    }

    fn tile_app(ctx: &egui::Context) -> App {
        let mut app = App::new(ctx.clone());
        app.show_external = false;
        app.watcher
            .enabled
            .store(false, std::sync::atomic::Ordering::Relaxed);
        app.mode = Mode::Tile;
        frame(ctx, &mut app, vec![]);
        app
    }

    /// Claude Code のように、マウス操作を受け取るアプリにはホイール操作がそのまま届く
    #[test]
    fn wheel_is_sent_to_app_using_mouse() {
        let ctx = egui::Context::default();
        let mut app = tile_app(&ctx);
        // マウス操作 (SGR 形式) を有効にして、届いた入力を見える形で表示する
        app.sessions[0].send_text(
            "printf '\\033[?1000h\\033[?1006h'; echo RE''ADY; cat -v",
            true,
        );
        assert!(wait_for(&ctx, &mut app, "READY"));
        assert!(
            app.sessions[0]
                .with_screen(|s| s.mouse_protocol_mode() != vt100::MouseProtocolMode::None)
        );
        wheel_up_on_first_tile(&ctx, &mut app);
        // cat -v は改行まで表示しないので Enter を送る
        app.sessions[0].write(b"\r");
        assert!(
            wait_for(&ctx, &mut app, "^[[<64;"),
            "ホイール (上) の操作がアプリに届くこと"
        );
        app.sessions[0].write(&[0x03]);
    }

    /// less のように画面全体を使うアプリには、上矢印キーとして届く
    #[test]
    fn wheel_is_sent_as_arrow_keys_on_alternate_screen() {
        let ctx = egui::Context::default();
        let mut app = tile_app(&ctx);
        app.sessions[0].send_text("printf '\\033[?1049h'; echo RE''ADY; cat -v", true);
        assert!(wait_for(&ctx, &mut app, "READY"));
        assert!(app.sessions[0].with_screen(|s| s.alternate_screen()));
        wheel_up_on_first_tile(&ctx, &mut app);
        app.sessions[0].write(b"\r");
        assert!(wait_for(&ctx, &mut app, "^[[A"), "上矢印キーとして届くこと");
        app.sessions[0].write(&[0x03]);
    }
}
