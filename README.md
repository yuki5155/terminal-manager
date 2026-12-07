# Terminal Manager

A Rust desktop app (egui + portable-pty + vt100) for managing many terminals in one window.
List view / tile view, broadcast commands to selected terminals, a green-on-black theme,
startup directories, and (on macOS) existing Terminal.app tabs. Works on macOS and Linux.

---

複数のターミナルを 1 つのウィンドウでまとめて扱う、Rust 製のデスクトップアプリです (egui + portable-pty + vt100)。

## モード

- **☰ リスト**: 左側にターミナルを縦に並べて表示します。各項目には最後の数行がプレビューされます。クリックで選ぶと、右側に大きく表示されて操作できます。名前はダブルクリックで変更できます。
- **▦ タイル**: すべてのターミナルをウィンドウ内にタイル状に並べて表示します。各タイルでそのまま操作できます。「拡大」でリストモードの拡大表示に切り替わります。

ターミナルは黒背景・緑文字です。上部の「緑一色」をオンにすると (最初からオン)、Claude Code などのアプリが指定する色も明るさだけ残して緑系に変換します。

ターミナルの画面をクリックすると、キーボード入力がそのターミナルに送られます (日本語入力・貼り付け・Ctrl+C なども使えます)。マウスホイールで過去の出力をさかのぼれます。

## 既存の Terminal.app のタブ

上部の「Terminal.app のタブも表示」がオン (最初からオン) だと、すでに開いている Terminal.app のタブも、リストとタイルの両方に並びます。

- 画面の中身は約 1.5 秒ごとに取得して、読み取り専用で表示します
- 送信バーから、アプリ内のターミナルと同じようにコマンドを送れます (AppleScript の `do script` を使用)
- 「↗」で、そのタブを Terminal.app で手前に表示します
- Terminal.app の仕組み上、外部のタブには **Enter 付きのテキストしか送れません**。「末尾で Enter」がオフのときや Ctrl+C は、外部のタブには送りません
- 初回は macOS が「Terminal.app の操作を許可するか」を確認してきます。拒否した場合は、システム設定 → プライバシーとセキュリティ → オートメーション で許可してください

## 起動時に開くターミナルの登録

各ターミナル (アプリ内・Terminal.app のタブとも) の **★** ボタンで、そのターミナルが今いるディレクトリを登録できます。次にアプリを起動すると、登録したディレクトリでアプリ内のターミナルが開きます。

- Terminal.app のタブを登録しても、次回は**アプリ内のターミナル**として開きます (遅延なしで操作できます)。引き継ぐのはディレクトリと名前だけで、動いていたコマンドや画面の履歴は引き継ぎません
- Claude Code などが動いているタブは、そのコマンドのディレクトリを登録します
- 上部の「★ 起動時に開く (N)」で、登録の一覧の確認・削除、今すぐ開くことができます
- 登録内容は macOS では `~/Library/Application Support/terminal-manager/startup.tsv`、Linux では `~/.config/terminal-manager/startup.tsv` に保存されます (1 行に「名前<TAB>ディレクトリ」)
- 登録がなければ、これまでどおりホームでターミナルを 1 つ開きます

## 送信バー (画面下部)

入力したコマンドを、まとめて複数のターミナルに送れます。

- 送信先は 3 種類から選べます: **選択中のターミナル** / **チェックしたターミナル** (各項目のチェックボックス) / **すべてのターミナル**
- 「末尾で Enter」をオンにすると、送信後にコマンドが実行されます
- ↑↓ キーで送信履歴を呼び出せます
- 「Ctrl+C」ボタンで、送信先にまとめて割り込みを送れます

## 対応 OS

- **macOS**: すべての機能が使えます
- **Linux** (X11 / Wayland): Terminal.app 連携以外のすべての機能が使えます

## ビルドと起動

```sh
cargo run --release
```

Linux では、ビルドに次のパッケージが必要です (Debian / Ubuntu の場合):

```sh
sudo apt install build-essential libxkbcommon-dev libwayland-dev libx11-dev
# 日本語の表示用 (おすすめ)
sudo apt install fonts-noto-cjk fonts-dejavu-core
```

フォントは、macOS では Menlo とヒラギノ角ゴシック、Linux では DejaVu Sans Mono と Noto Sans CJK などを探して読み込みます (見つからない場合は egui の標準フォントを使います)。

Linux では Ctrl+C / Ctrl+X はそのままターミナルに送られます。Ctrl+V は貼り付けになります。

### Linux 版の確認 (Docker)

```sh
docker build -f Dockerfile.linux -t terminal-manager-linux .
docker run --rm -v "$PWD":/app -v "$PWD/out":/out terminal-manager-linux \
  bash -c 'cargo test && TM_DEMO_DIR=/out xvfb-run -a ./target/debug/terminal-manager'
```

仮想ディスプレイ (Xvfb) の上でデモを動かし、`out/list.png` と `out/tile.png` に画面を保存します。

## 動作確認用デモ

```sh
TM_DEMO_DIR=/tmp/tm cargo run
```

`TM_DEMO_CMD="claude"` を付けると 1 つ目のターミナルでそのコマンドを実行します。ターミナルを開いてコマンドを送り、リスト / タイル両モードの画面を `list.png` / `tile.png` に保存して終了します。

## テスト

```sh
cargo test
```

## ライセンス

[MIT](LICENSE)
