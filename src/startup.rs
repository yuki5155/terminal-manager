//! 起動時に開くターミナルの登録と、ターミナルの現在のディレクトリの取得。
//!
//! 登録内容は「名前<TAB>ディレクトリ」の形で 1 行ずつ、次のファイルに保存する。
//! - macOS: `~/Library/Application Support/terminal-manager/startup.tsv`
//! - Linux: `$XDG_CONFIG_HOME/terminal-manager/startup.tsv` (未設定なら `~/.config/...`)

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupEntry {
    pub name: String,
    pub dir: PathBuf,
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
            let (name, dir) = line.split_once('\t')?;
            let dir = dir.trim();
            if dir.is_empty() {
                return None;
            }
            Some(StartupEntry {
                name: name.trim().to_string(),
                dir: PathBuf::from(dir),
            })
        })
        .collect()
}

fn serialize(entries: &[StartupEntry]) -> String {
    entries
        .iter()
        .map(|e| {
            let name = e.name.replace(['\t', '\n'], " ");
            format!("{name}\t{}\n", e.dir.display())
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

/// Terminal.app のタブ (tty) で動いているプロセスの現在のディレクトリ。
/// シェルの上でコマンド (Claude Code など) が動いていれば、そちらのディレクトリを使う。
pub fn cwd_of_tty(tty: &str) -> Result<PathBuf> {
    let name = tty.trim_start_matches("/dev/");
    let out = Command::new("ps")
        .args(["-t", name, "-o", "pid=,ppid=,comm="])
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    match pick_process(&text) {
        Some(pid) => cwd_of_pid(pid),
        None => bail!("{name} のシェルが見つかりませんでした"),
    }
}

/// `ps -o pid=,ppid=,comm=` の出力から、ディレクトリを調べるプロセスを選ぶ。
fn pick_process(ps: &str) -> Option<u32> {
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
    let shell = procs.iter().find(|p| p.2.starts_with('-'))?.0;
    let child = procs.iter().find(|p| p.1 == shell).map(|p| p.0);
    Some(child.unwrap_or(shell))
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
            },
            StartupEntry {
                name: "tab\tname".into(),
                dir: "/tmp/with space".into(),
            },
        ];
        let parsed = parse(&serialize(&entries));
        assert_eq!(parsed[0], entries[0]);
        assert_eq!(parsed[1].name, "tab name");
        assert_eq!(parsed[1].dir, PathBuf::from("/tmp/with space"));
    }

    #[test]
    fn parse_skips_broken_lines() {
        assert_eq!(parse("no-tab\nname\t\n\n").len(), 0);
    }

    #[test]
    fn picks_child_of_login_shell() {
        let ps = "85266  2128 login\n85270 85266 -zsh\n85589 85270 claude\n";
        assert_eq!(pick_process(ps), Some(85589));
        let ps = "1 0 login\n2 1 -zsh\n";
        assert_eq!(pick_process(ps), Some(2));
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
