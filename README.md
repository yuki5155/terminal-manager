# Terminal Manager

[![CI](https://github.com/yuki5155/terminal-manager/actions/workflows/ci.yml/badge.svg)](https://github.com/yuki5155/terminal-manager/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

複数のターミナルを 1 つのウィンドウでまとめて扱う、Rust 製のデスクトップアプリです。
ターミナルを一覧から選んで操作したり、タイル状に並べて同時に眺めたり、選んだターミナルにまとめてコマンドを送ったりできます。macOS と Linux で動きます。

A Rust desktop app for managing many terminals in one window: a list view and a tile view,
broadcast commands to selected terminals, a green-on-black theme, and startup directories.
On macOS it can also show and send to your existing Terminal.app tabs.

![タイルモード](docs/tile.png)

## 特長

- **2 つの表示モード**: 一覧から選んで大きく表示する「リスト」と、全部を並べる「タイル」
- **一括送信**: 選択中・チェックしたもの・すべてのターミナルに、まとめてコマンドを送れる
- **遅延なし**: アプリ内のターミナルは、出力が届いた瞬間に描き直す
- **黒背景・緑文字**: 「緑一色」モードなら、アプリ (Claude Code など) が指定する色も緑系にそろえる
- **起動時に開くディレクトリ**: ★ で登録したディレクトリで、次回の起動時にターミナルを開く
- **Terminal.app 連携 (macOS)**: すでに開いている Terminal.app のタブも一覧に並べて、そこへ送れる
- 日本語の表示と入力、256 色 / トゥルーカラー、スクロールバック (5000 行)

## インストール

Rust 1.88 以降が必要です ([rustup](https://rustup.rs/) で入れられます)。

```sh
git clone https://github.com/yuki5155/terminal-manager.git
cd terminal-manager
cargo run --release
```

### macOS: ダブルクリックで起動できるアプリにする

```sh
scripts/make-app.sh ~/Desktop   # デスクトップに「Terminal Manager.app」を作る
```

作る場所を省略すると `target/` に作ります。アプリを更新したいときは、もう一度実行してください。初めて起動したときは、Terminal.app の操作を許可するかを macOS が確認してきます。

### Linux

ビルドに次のパッケージが必要です (Debian / Ubuntu の場合)。

```sh
sudo apt install build-essential libxkbcommon-dev libwayland-dev libx11-dev
# 日本語を表示する場合 (おすすめ)
sudo apt install fonts-noto-cjk fonts-dejavu-core
```

X11 と Wayland のどちらでも動きます。

## 使い方

### リストモード

![リストモード](docs/list.png)

左側にターミナルが縦に並び、各項目には最後の数行が表示されます。クリックで選ぶと右側に大きく表示され、そのまま操作できます。名前はダブルクリックで変更できます。

### タイルモード

すべてのターミナルをウィンドウ内に並べて表示します。各タイルでそのまま操作でき、「拡大」でリストモードの大きな表示に切り替わります。

タイルは、何枚あっても全部が 1 画面に収まるように並べます (画面の縦横比に合わせて、1 枚が一番大きくなる列数を選びます)。

ターミナルの上でホイールを回したときは、次のように動きます。

- Claude Code や vim など、マウスを使うアプリが動いているときは、ホイールの操作をそのアプリに送ります (アプリ自身がスクロールします)
- less など画面全体を使うアプリには、上下の矢印キーとして送ります
- 普通のシェルでは過去の出力をさかのぼります

### ターミナルの操作

- 画面をクリックするか一覧で選ぶと、キーボード入力がそのターミナルに送られます (日本語入力・貼り付け・Ctrl+C なども使えます。日本語の変換中の文字はカーソル位置に下線付きで表示されます)
- マウスでドラッグすると文字を選べます (ダブルクリックで単語を選択)。Cmd+C (Linux は選択中の Ctrl+C か Ctrl+Shift+C) や右クリックのメニューでコピーできます。Terminal.app のタブの表示も選んでコピーできます
- マウスホイールで過去の出力をさかのぼれます。何か入力すると最新の画面に戻ります
- 上部の「＋ 新しいターミナル」で増やし、各ターミナルの「×」で閉じます

### 送信バー (画面下部)

入力したコマンドを、まとめて複数のターミナルに送れます。

- 送信先は 3 種類: **選択中のターミナル** / **チェックしたターミナル** (各項目のチェックボックス) / **すべてのターミナル**
- 「末尾で Enter」をオンにすると、送ったコマンドがそのまま実行されます
- ↑↓ キーで送信履歴を呼び出せます
- 「Ctrl+C」ボタンで、送信先にまとめて割り込みを送れます

### 起動時に開くディレクトリ

各ターミナルの **★** を押すと、そのターミナルが今いるディレクトリを登録します。次にアプリを起動すると、登録した順に、そのディレクトリでターミナルが開きます。

- 上部の「★ 起動時に開く (N)」で、登録の確認・削除と、今すぐ開くことができます
- 登録ごとに **Claude Code を自動で起動** できます。「★ 起動時に開く」のメニューで、次のオプションを選べます
  - **Claude Code を起動**: 開いたターミナルで `claude` を実行
  - **auto モード**: `--permission-mode auto`
  - **Remote Control**: `--remote-control <登録名>` (別の端末からこのセッションを操作できます)
  - **前回の会話を続ける**: `--continue`
- Claude Code が動いている Terminal.app のタブを ★ で登録すると、最初から「Claude Code・auto モード・Remote Control」がオンになります
- 登録がなければ、ホームでターミナルを 1 つ開きます
- Terminal.app のタブを登録すると、次回はアプリ内のターミナルとして開きます。引き継ぐのはディレクトリと名前だけで、動いていたコマンドや画面の履歴は引き継ぎません

### 緑一色モード

ターミナルは黒背景・緑文字です。上部の「緑一色」がオン (最初からオン) だと、アプリが指定する色も、明るさだけ残して緑系に変換します。オフにすると、アプリが指定した色のまま表示します。

### Terminal.app 連携 (macOS のみ)

上部の「Terminal.app のタブも表示」がオン (最初からオン) だと、すでに開いている Terminal.app のタブも、リストとタイルの両方に並びます。

- 画面の中身は約 1.5 秒ごとに取得して、読み取り専用で表示します。タイルより長いときはホイールでスクロールできます (普段は一番下の最新を表示し、上にスクロールして読んでいる間はその位置を保ちます)
- 送信バーから、アプリ内のターミナルと同じようにコマンドを送れます (AppleScript の `do script` を使用)
- 「↗」で、そのタブを Terminal.app で手前に表示します
- 「×」で、そのタブを閉じます。確認のあと、動いているコマンド (Claude Code など) を終了させてから閉じます。1 つのウィンドウに複数のタブがある場合は Cmd+W を送って閉じるので、アクセシビリティの許可が必要です (許可がないときは、コマンドだけ終了させて、閉じ方を案内します)
- Terminal.app の仕組み上、**Enter 付きのテキストしか送れません**。「末尾で Enter」がオフのときと Ctrl+C は、Terminal.app のタブには送りません
- 初回は macOS が「Terminal.app の操作を許可するか」を確認してきます。拒否した場合は、システム設定 → プライバシーとセキュリティ → オートメーション で許可してください

## 設定ファイル

起動時に開くディレクトリは、1 行に「名前<TAB>ディレクトリ<TAB>オプション」の形で保存されます。オプションは `claude,auto,remote,continue` のうち、オンのものをカンマ区切りで書きます。

| OS | 場所 |
| --- | --- |
| macOS | `~/Library/Application Support/terminal-manager/startup.tsv` |
| Linux | `$XDG_CONFIG_HOME/terminal-manager/startup.tsv` (未設定なら `~/.config/terminal-manager/startup.tsv`) |

## OS ごとの違い

| | macOS | Linux |
| --- | --- | --- |
| シェル | `$SHELL` (なければ zsh) | `$SHELL` (なければ bash) |
| フォント | Menlo、ヒラギノ角ゴシック | DejaVu Sans Mono、Noto Sans CJK など |
| コピー | Cmd+C | 文字を選んでいるときの Ctrl+C、または Ctrl+Shift+C (選んでいなければ Ctrl+C は割り込みとしてターミナルに送られます) |
| 貼り付け | Cmd+V | Ctrl+V |
| Terminal.app 連携 | ○ | なし |

フォントが見つからない場合は、egui の標準フォントで表示します。

## 制限事項

- マウスのクリックやドラッグは、ターミナル内のアプリ (vim など) には送りません (文字の選択に使います)。ホイールは送ります
- Windows には対応していません

## 開発

```sh
cargo test                   # テスト
cargo clippy -- -D warnings  # lint
cargo fmt                    # 整形
cargo test -- --ignored      # Terminal.app を実際に操作するテスト (macOS、ウィンドウが開きます)
```

push と pull request のたびに、GitHub Actions が macOS と Linux で最初の 3 つ (テスト・lint・整形チェック) を実行します。

### 動作確認用デモ

```sh
TM_DEMO_DIR=/tmp/tm cargo run
```

ターミナルを開いてコマンドを送り、リスト / タイル両モードの画面を `/tmp/tm/list.png`、`/tmp/tm/tile.png` に保存して終了します。`TM_DEMO_CMD="コマンド"` を付けると、1 つ目のターミナルでそのコマンドも実行します。`TM_DEMO_LIST_WIDTH=230` で一覧の幅を、`TM_DEMO_PREEDIT="にほんご"` で日本語入力の変換中の表示を確認できます。

### Linux 版の確認 (Docker)

```sh
docker build -f Dockerfile.linux -t terminal-manager-linux .
docker run --rm -v "$PWD":/app -v "$PWD/out":/out terminal-manager-linux \
  bash -c 'cargo test && cargo build && TM_DEMO_DIR=/out xvfb-run -a ./target/debug/terminal-manager'
```

仮想ディスプレイ (Xvfb) の上でデモを動かし、`out/list.png` と `out/tile.png` に画面を保存します。

### 構成

| ファイル | 内容 |
| --- | --- |
| `src/app.rs` | 画面全体 (リスト / タイル、送信バー、登録メニュー) |
| `src/session.rs` | 疑似端末とシェル、画面の状態 |
| `src/term_view.rs` | ターミナル画面の描画とキー入力 |
| `src/input.rs` | キー入力を端末に送るバイト列に変換 |
| `src/selection.rs` | マウスで選んだ範囲 (コピー用) |
| `src/external.rs` | Terminal.app との連携 (AppleScript) |
| `src/startup.rs` | 起動時に開くディレクトリの保存、現在のディレクトリの取得 |
| `src/demo.rs` | 動作確認用のデモとスクリーンショット |

[egui](https://github.com/emilk/egui) (GUI)、[portable-pty](https://github.com/wezterm/wezterm/tree/main/pty) (疑似端末)、[vt100](https://github.com/doy/vt100-rust) (端末エミュレーション) を使っています。

## ライセンス

[MIT](LICENSE)
