//! 起動時に開くターミナルの登録と、ターミナルの現在のディレクトリの取得。
//!
//! 登録内容は「名前<TAB>ディレクトリ<TAB>オプション」の形で 1 行ずつ、次のファイルに保存する。
//! オプションは Claude Code を自動で起動するかどうかなどを、カンマ区切りで書く (例: `claude,auto,remote`)。
//! - macOS: `~/Library/Application Support/terminal-manager/startup.tsv`
//! - Linux: `$XDG_CONFIG_HOME/terminal-manager/startup.tsv` (未設定なら `~/.config/...`)

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupEntry {
    pub name: String,
    pub dir: PathBuf,
    pub claude: ClaudeOptions,
}

impl StartupEntry {
    pub fn new(name: String, dir: PathBuf) -> Self {
        Self {
            name,
            dir,
            claude: ClaudeOptions::default(),
        }
    }

    /// 同じ名前・同じディレクトリの登録か (オプションの違いは問わない)。
    pub fn same_place(&self, other: &Self) -> bool {
        self.name == other.name && self.dir == other.dir
    }

    /// ターミナルを開いたあとに実行するコマンド (Claude Code を起動しない設定なら None)。
    pub fn startup_command(&self) -> Option<String> {
        self.claude.command(&self.name)
    }
}

/// 起動時に Claude Code を自動で起動するときの設定。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClaudeOptions {
    /// Claude Code を起動する
    pub enabled: bool,
    /// auto モード (`--permission-mode auto`)
    pub auto_mode: bool,
    /// Remote Control を有効にする (`--remote-control <名前>`)
    pub remote_control: bool,
    /// そのディレクトリの前回の会話を続ける (`--continue`)
    pub continue_last: bool,
}

impl ClaudeOptions {
    /// 「Claude Code・auto モード・Remote Control」をすべてオンにした設定。
    pub fn all_on() -> Self {
        Self {
            enabled: true,
            auto_mode: true,
            remote_control: true,
            continue_last: false,
        }
    }

    pub fn command(&self, name: &str) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let mut cmd = String::from("claude");
        if self.continue_last {
            cmd.push_str(" --continue");
        }
        if self.auto_mode {
            cmd.push_str(" --permission-mode auto");
        }
        if self.remote_control {
            cmd.push_str(" --remote-control ");
            cmd.push_str(&shell_quote(name));
        }
        Some(cmd)
    }

    fn to_field(self) -> String {
        let mut flags = Vec::new();
        for (on, name) in [
            (self.enabled, "claude"),
            (self.auto_mode, "auto"),
            (self.remote_control, "remote"),
            (self.continue_last, "continue"),
        ] {
            if on {
                flags.push(name);
            }
        }
        flags.join(",")
    }

    fn from_field(field: &str) -> Self {
        let has = |name: &str| field.split(',').any(|f| f.trim() == name);
        Self {
            enabled: has("claude"),
            auto_mode: has("auto"),
            remote_control: has("remote"),
            continue_last: has("continue"),
        }
    }
}

/// シェルで 1 つの引数として扱われるよう、シングルクォートで囲む。
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn config_path() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"))
    };
    Some(base.join("terminal-manager/startup.tsv"))
}

pub fn load() -> Vec<StartupEntry> {
    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|s| parse(&s))
        .unwrap_or_default()
}

pub fn save(entries: &[StartupEntry]) -> Result<()> {
    let path = config_path().context("HOME が分かりません")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, serialize(entries))?;
    Ok(())
}

fn parse(s: &str) -> Vec<StartupEntry> {
    s.lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let name = fields.next()?.trim();
            let dir = fields.next()?.trim();
            if dir.is_empty() {
                return None;
            }
            // 3 列目 (オプション) は古い登録ファイルにはないので、なければ既定値
            let claude = fields
                .next()
                .map(ClaudeOptions::from_field)
                .unwrap_or_default();
            Some(StartupEntry {
                name: name.to_string(),
                dir: PathBuf::from(dir),
                claude,
            })
        })
        .collect()
}

fn serialize(entries: &[StartupEntry]) -> String {
    entries
        .iter()
        .map(|e| {
            let name = e.name.replace(['\t', '\n'], " ");
            format!("{name}\t{}\t{}\n", e.dir.display(), e.claude.to_field())
        })
        .collect()
}

/// Terminal.app のタイトル (例: "✳ 進める") から、先頭の記号を除いた名前を作る。
/// 名前にならなければディレクトリ名を使う。
pub fn name_from_title(title: &str, dir: &Path) -> String {
    let t = title
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim();
    if t.is_empty() || t == "Terminal" {
        dir.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.display().to_string())
    } else {
        t.to_string()
    }
}

/// プロセスの現在のディレクトリ。Linux は /proc から、macOS は lsof で調べる。
pub fn cwd_of_pid(pid: u32) -> Result<PathBuf> {
    if cfg!(target_os = "linux") {
        return std::fs::read_link(format!("/proc/{pid}/cwd"))
            .with_context(|| format!("プロセス {pid} のディレクトリが分かりませんでした"));
    }
    let out = Command::new("lsof")
        .args(["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"])
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    match parse_lsof_cwd(&text) {
        Some(p) => Ok(p),
        None => bail!("プロセス {pid} のディレクトリが分かりませんでした"),
    }
}

fn parse_lsof_cwd(text: &str) -> Option<PathBuf> {
    text.lines()
        .find_map(|l| l.strip_prefix('n'))
        .map(PathBuf::from)
}

/// Terminal.app のタブ (tty) で動いているプロセスの、現在のディレクトリとコマンド名。
/// シェルの上でコマンド (Claude Code など) が動いていれば、そちらを調べる。
pub fn inspect_tty(tty: &str) -> Result<(PathBuf, String)> {
    let name = tty.trim_start_matches("/dev/");
    let out = Command::new("ps")
        .args(["-t", name, "-o", "pid=,ppid=,comm="])
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    match pick_process(&text) {
        Some((pid, comm)) => Ok((cwd_of_pid(pid)?, comm)),
        None => bail!("{name} のシェルが見つかりませんでした"),
    }
}

/// `ps -o pid=,ppid=,comm=` の出力から、ディレクトリを調べるプロセス (pid とコマンド名) を選ぶ。
fn pick_process(ps: &str) -> Option<(u32, String)> {
    let procs: Vec<(u32, u32, &str)> = ps
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let pid = f.next()?.parse().ok()?;
            let ppid = f.next()?.parse().ok()?;
            let comm = f.next()?;
            Some((pid, ppid, comm))
        })
        .collect();
    // ログインシェルは名前が "-" で始まる (例: "-zsh")
    let shell = procs.iter().find(|p| p.2.starts_with('-'))?;
    let picked = procs.iter().find(|p| p.1 == shell.0).unwrap_or(shell);
    Some((picked.0, picked.2.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let entries = vec![
            StartupEntry {
                name: "進める".into(),
                dir: "/Users/me/Desktop/note".into(),
                claude: ClaudeOptions::all_on(),
            },
            StartupEntry::new("tab\tname".into(), "/tmp/with space".into()),
        ];
        let parsed = parse(&serialize(&entries));
        assert_eq!(parsed[0], entries[0]);
        assert_eq!(parsed[1].name, "tab name");
        assert_eq!(parsed[1].dir, PathBuf::from("/tmp/with space"));
    }

    #[test]
    fn old_files_without_options_still_load() {
        let parsed = parse("名前\t/tmp/a\n");
        assert_eq!(
            parsed,
            vec![StartupEntry::new("名前".into(), "/tmp/a".into())]
        );
    }

    #[test]
    fn claude_commands() {
        let mut o = ClaudeOptions::default();
        assert_eq!(o.command("x"), None);
        o.enabled = true;
        assert_eq!(o.command("x").as_deref(), Some("claude"));
        let o = ClaudeOptions::all_on();
        assert_eq!(
            o.command("進める").as_deref(),
            Some("claude --permission-mode auto --remote-control '進める'")
        );
        let o = ClaudeOptions {
            continue_last: true,
            ..ClaudeOptions::all_on()
        };
        assert_eq!(
            o.command("it's").as_deref(),
            Some("claude --continue --permission-mode auto --remote-control 'it'\\''s'")
        );
    }

    #[test]
    fn parse_skips_broken_lines() {
        assert_eq!(parse("no-tab\nname\t\n\n").len(), 0);
    }

    #[test]
    fn picks_child_of_login_shell() {
        let ps = "85266  2128 login\n85270 85266 -zsh\n85589 85270 claude\n";
        assert_eq!(pick_process(ps), Some((85589, "claude".to_string())));
        let ps = "1 0 login\n2 1 -zsh\n";
        assert_eq!(pick_process(ps), Some((2, "-zsh".to_string())));
        assert_eq!(pick_process(""), None);
    }

    #[test]
    fn lsof_output() {
        let out = "p85270\nfcwd\nn/Users/me/Desktop\n";
        assert_eq!(
            parse_lsof_cwd(out),
            Some(PathBuf::from("/Users/me/Desktop"))
        );
    }

    #[test]
    fn names() {
        let dir = Path::new("/Users/me/Desktop/proj");
        assert_eq!(name_from_title("✳ 進める", dir), "進める");
        assert_eq!(name_from_title("Terminal", dir), "proj");
        assert_eq!(name_from_title("", dir), "proj");
    }
}
