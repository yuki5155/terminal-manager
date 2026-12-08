//! 1 つのターミナル (疑似端末 + シェル + 画面状態) を表す。

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::{Context as _, Result};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

pub type SessionId = u64;

const SCROLLBACK_LINES: usize = 5000;

pub struct Session {
    pub id: SessionId,
    pub name: String,
    /// 一括送信の対象としてチェックされているか
    pub checked: bool,
    /// 日本語入力で変換中 (未確定) の文字。確定するとターミナルに送って空にする
    pub preedit: String,
    /// マウスで選んだ範囲 (コピー用)
    pub selection: Option<crate::selection::Selection>,
    parser: Arc<Mutex<vt100::Parser>>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    exited: Arc<AtomicBool>,
    size: (u16, u16),
}

impl Session {
    /// ユーザーのログインシェルを新しい疑似端末で起動する。`cwd` が None ならホームで開く。
    /// 出力は別スレッドで読み取り、届くたびに `ctx` へ再描画を要求する。
    pub fn spawn(
        id: SessionId,
        name: String,
        cwd: Option<&Path>,
        ctx: egui::Context,
    ) -> Result<Self> {
        let size = (24, 80);
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: size.0,
                cols: size.1,
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("疑似端末を開けませんでした")?;

        let default_shell = if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/bash"
        };
        let shell = std::env::var("SHELL").unwrap_or_else(|_| default_shell.into());
        let mut cmd = CommandBuilder::new(shell);
        cmd.arg("-l");
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        // Finder やデスクトップのショートカットから起動すると LANG が渡らないことがある。
        // そのままだと日本語が文字化けするので、なければ UTF-8 のロケールを補う
        if std::env::var_os("LANG").is_none() {
            let lang = if cfg!(target_os = "macos") {
                "en_US.UTF-8"
            } else {
                "C.UTF-8"
            };
            cmd.env("LANG", lang);
        }
        match cwd {
            Some(dir) => cmd.cwd(dir),
            None => {
                if let Some(home) = std::env::var_os("HOME") {
                    cmd.cwd(home);
                }
            }
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .context("シェルを起動できませんでした")?;
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;

        let parser = Arc::new(Mutex::new(vt100::Parser::new(
            nz(size.0),
            nz(size.1),
            SCROLLBACK_LINES,
        )));
        let exited = Arc::new(AtomicBool::new(false));

        {
            let parser = Arc::clone(&parser);
            let exited = Arc::clone(&exited);
            thread::spawn(move || {
                let mut buf = [0u8; 8192];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            parser.lock().unwrap().process(&buf[..n]);
                            ctx.request_repaint();
                        }
                    }
                }
                exited.store(true, Ordering::Relaxed);
                ctx.request_repaint();
            });
        }

        Ok(Self {
            id,
            name,
            checked: false,
            preedit: String::new(),
            selection: None,
            parser,
            writer,
            master: pair.master,
            child,
            exited,
            size,
        })
    }

    pub fn write(&mut self, bytes: &[u8]) {
        if self.exited() {
            return;
        }
        // 書き込み先が閉じていれば読み取りスレッド側で終了扱いになるので、ここでは無視する
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    /// テキストを送信する。`enter` が true なら末尾で Enter を押す。
    pub fn send_text(&mut self, text: &str, enter: bool) {
        let mut bytes = text.replace("\r\n", "\r").replace('\n', "\r").into_bytes();
        if enter {
            bytes.push(b'\r');
        }
        self.write(&bytes);
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(2), cols.max(2));
        if self.size == (rows, cols) {
            return;
        }
        self.size = (rows, cols);
        self.parser.lock().unwrap().set_size(nz(rows), nz(cols));
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
    }

    /// シェルの現在のディレクトリ (cd した後の場所)。
    pub fn cwd(&self) -> Result<PathBuf> {
        let pid = self
            .child
            .process_id()
            .context("シェルのプロセスが見つかりません")?;
        crate::startup::cwd_of_pid(pid)
    }

    pub fn exited(&self) -> bool {
        self.exited.load(Ordering::Relaxed)
    }

    pub fn with_screen<R>(&self, f: impl FnOnce(&vt100::Screen) -> R) -> R {
        f(self.parser.lock().unwrap().screen())
    }

    /// 選んだ範囲の文字 (選んでいなければ None)。
    pub fn selected_text(&self) -> Option<String> {
        let sel = self.selection?;
        let text = self.with_screen(|s| sel.text(s));
        (!text.is_empty()).then_some(text)
    }

    pub fn with_screen_mut<R>(&self, f: impl FnOnce(&mut vt100::Screen) -> R) -> R {
        f(self.parser.lock().unwrap().screen_mut())
    }

    /// 画面上で空でない最後の `n` 行 (一覧のプレビュー用)。
    pub fn preview_lines(&self, n: usize) -> Vec<String> {
        self.with_screen(|screen| {
            let (_, cols) = screen.size();
            let lines: Vec<String> = screen
                .rows(0, cols.get())
                .map(|l| l.trim_end().to_string())
                .collect();
            let last = lines.iter().rposition(|l| !l.is_empty());
            match last {
                Some(end) => {
                    let start = (end + 1).saturating_sub(n);
                    lines[start..=end].to_vec()
                }
                None => Vec::new(),
            }
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cwd_follows_cd() {
        let tmp = std::env::temp_dir().canonicalize().unwrap();
        let mut s = Session::spawn(1, "t".into(), Some(&tmp), egui::Context::default()).unwrap();
        // シェルの起動を待つ
        let wait = |s: &Session, want: &Path| {
            for _ in 0..150 {
                if s.cwd().ok().as_deref() == Some(want) {
                    return true;
                }
                thread::sleep(std::time::Duration::from_millis(100));
            }
            false
        };
        assert!(wait(&s, &tmp), "起動したディレクトリが取れること");
        let home = PathBuf::from(std::env::var("HOME").unwrap())
            .canonicalize()
            .unwrap();
        s.send_text("cd ~", true);
        assert!(wait(&s, &home), "cd した後のディレクトリが取れること");
    }
}
