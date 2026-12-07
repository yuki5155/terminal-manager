//! すでに開いている Terminal.app のタブを AppleScript (osascript) で扱う。
//!
//! - 一覧と画面の中身は、バックグラウンドのスレッドで定期的に取得する
//! - 送信は `do script` を使うので、必ず末尾で Enter が押される (Terminal.app の仕様)

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Result, bail};

/// Terminal.app 連携は macOS だけで使える
pub const SUPPORTED: bool = cfg!(target_os = "macos");

const POLL_INTERVAL: Duration = Duration::from_millis(1500);
const RS: char = '\u{1e}';
const US: char = '\u{1f}';

#[derive(Clone, Debug, PartialEq)]
pub struct ExternalTab {
    /// 例: "/dev/ttys003"。タブを特定するキーとして使う
    pub tty: String,
    pub title: String,
    /// シェル以外のコマンド (Claude Code など) が動いているか
    pub busy: bool,
    /// 画面に表示されている文字 (末尾の空行は除く)
    pub contents: String,
}

impl ExternalTab {
    pub fn display_name(&self) -> String {
        let tty = self.tty.trim_start_matches("/dev/");
        if self.title.is_empty() || self.title == "Terminal" {
            format!("Terminal.app ({tty})")
        } else {
            format!("{} ({tty})", self.title)
        }
    }

    /// プレビュー用の最後の `n` 行。空行や、罫線・プロンプト記号だけの行 (Claude Code の入力欄など) は飛ばす。
    pub fn preview_lines(&self, n: usize) -> Vec<String> {
        let lines: Vec<&str> = self.contents.lines().filter(|l| is_meaningful(l)).collect();
        let start = lines.len().saturating_sub(n);
        lines[start..]
            .iter()
            .map(|l| l.trim_end().to_string())
            .collect()
    }
}

fn is_meaningful(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || t.contains("auto mode") || t.contains("shift+tab") {
        return false;
    }
    !t.chars().all(|c| {
        c.is_whitespace() || matches!(c, '─' | '━' | '═' | '│' | '❯' | '>' | '╭' | '╮' | '╰' | '╯')
    })
}

#[derive(Default)]
pub struct Snapshot {
    pub tabs: Vec<ExternalTab>,
    pub error: Option<String>,
}

/// Terminal.app のタブを定期的に取得する。`enabled` が false の間は取得しない。
pub struct Watcher {
    pub snapshot: Arc<Mutex<Snapshot>>,
    pub enabled: Arc<std::sync::atomic::AtomicBool>,
}

impl Watcher {
    pub fn start(ctx: egui::Context) -> Self {
        let snapshot = Arc::new(Mutex::new(Snapshot::default()));
        let enabled = Arc::new(std::sync::atomic::AtomicBool::new(SUPPORTED));
        if SUPPORTED {
            let snapshot = Arc::clone(&snapshot);
            let enabled = Arc::clone(&enabled);
            thread::spawn(move || {
                loop {
                    if enabled.load(std::sync::atomic::Ordering::Relaxed) {
                        let next = match list_tabs() {
                            Ok(tabs) => Snapshot { tabs, error: None },
                            Err(e) => Snapshot {
                                tabs: Vec::new(),
                                error: Some(format!("{e:#}")),
                            },
                        };
                        let mut cur = snapshot.lock().unwrap();
                        if cur.tabs != next.tabs || cur.error != next.error {
                            *cur = next;
                            ctx.request_repaint();
                        }
                    }
                    thread::sleep(POLL_INTERVAL);
                }
            });
        }
        Self { snapshot, enabled }
    }
}

const LIST_SCRIPT: &str = r#"
set RS to (character id 30)
set US to (character id 31)
set out to ""
if application "Terminal" is running then
    tell application "Terminal"
        repeat with w in windows
            try
                repeat with t in tabs of w
                    -- `contents of t` だとループ変数の参照を外すだけになるので、2 回重ねてタブの中身を取る
                    set out to out & (tty of t) & US & (custom title of t) & US & (busy of t) & US & (contents of (contents of t)) & RS
                end repeat
            end try
        end repeat
    end tell
end if
return out
"#;

fn list_tabs() -> Result<Vec<ExternalTab>> {
    let out = osascript(LIST_SCRIPT, &[])?;
    Ok(parse_tabs(&out))
}

fn parse_tabs(out: &str) -> Vec<ExternalTab> {
    out.split(RS)
        .filter_map(|rec| {
            let rec = rec.trim_start_matches('\n');
            let mut f = rec.splitn(4, US);
            let tty = f.next()?.trim().to_string();
            if tty.is_empty() {
                return None;
            }
            let title = f.next()?.trim().to_string();
            let busy = f.next()?.trim() == "true";
            let contents = f.next().unwrap_or("").trim_end().to_string();
            Some(ExternalTab {
                tty,
                title,
                busy,
                contents,
            })
        })
        .collect()
}

const SEND_SCRIPT: &str = r#"
on run argv
    set target to item 1 of argv
    tell application "Terminal"
        repeat with w in windows
            try
                repeat with t in tabs of w
                    if tty of t is target then
                        do script (item 2 of argv) in t
                        return "ok"
                    end if
                end repeat
            end try
        end repeat
    end tell
    return "notfound"
end run
"#;

const FOCUS_SCRIPT: &str = r#"
on run argv
    set target to item 1 of argv
    tell application "Terminal"
        repeat with w in windows
            try
                repeat with t in tabs of w
                    if tty of t is target then
                        set selected of t to true
                        set index of w to 1
                        activate
                        return "ok"
                    end if
                end repeat
            end try
        end repeat
    end tell
    return "notfound"
end run
"#;

/// `tty` のタブで `text` を実行する (末尾で Enter が押される)。
pub fn send(tty: &str, text: &str) -> Result<()> {
    let r = osascript(SEND_SCRIPT, &[tty, text])?;
    if r.trim() != "ok" {
        bail!("{tty} のタブが見つかりません");
    }
    Ok(())
}

/// `tty` のタブを Terminal.app で手前に表示する。
pub fn focus(tty: &str) -> Result<()> {
    osascript(FOCUS_SCRIPT, &[tty])?;
    Ok(())
}

fn osascript(script: &str, args: &[&str]) -> Result<String> {
    let out = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .args(args)
        .output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("-1743") {
            bail!(
                "Terminal.app を操作する許可がありません (システム設定 → プライバシーとセキュリティ → オートメーション で許可してください)"
            );
        }
        bail!("osascript の実行に失敗しました: {}", err.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_records() {
        let out = format!(
            "/dev/ttys001{US}✳ 作業中{US}true{US}line1\nline2\n\n{RS}/dev/ttys002{US}{US}false{US}{RS}\n"
        );
        let tabs = parse_tabs(&out);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].tty, "/dev/ttys001");
        assert_eq!(tabs[0].title, "✳ 作業中");
        assert!(tabs[0].busy);
        assert_eq!(tabs[0].contents, "line1\nline2");
        assert!(!tabs[1].busy);
        assert_eq!(tabs[1].display_name(), "Terminal.app (ttys002)");
    }

    #[test]
    fn contents_may_contain_newlines_and_separators_order() {
        let out = format!("/dev/ttys009{US}t{US}false{US}a{US}b{RS}");
        let tabs = parse_tabs(&out);
        assert_eq!(tabs[0].contents, format!("a{US}b"));
    }

    #[test]
    fn preview_skips_blank_lines() {
        let tab = ExternalTab {
            tty: "/dev/ttys001".into(),
            title: String::new(),
            busy: false,
            contents: "a\n\nb\n  \nc".into(),
        };
        assert_eq!(tab.preview_lines(2), vec!["b", "c"]);
    }

    #[test]
    fn preview_skips_claude_code_input_box() {
        let tab = ExternalTab {
            tty: "/dev/ttys001".into(),
            title: String::new(),
            busy: true,
            contents:
                "✻ Worked for 39s\n────────\n❯ \n────────\n  ⏵⏵ auto mode on (shift+tab to cycle)"
                    .into(),
        };
        assert_eq!(tab.preview_lines(3), vec!["✻ Worked for 39s"]);
    }
}
