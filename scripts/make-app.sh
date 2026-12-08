#!/bin/sh
# macOS 用: ダブルクリックで起動できる「Terminal Manager.app」を作る。
#
#   scripts/make-app.sh [作る場所]      (省略時は target/)
#   例: scripts/make-app.sh ~/Desktop
#
# リリースビルドをしてから、実行ファイルをアプリの中にコピーする。
# アプリを更新したいときは、もう一度このスクリプトを実行する。
set -eu

cd "$(dirname "$0")/.."
dest="${1:-target}"
app="$dest/Terminal Manager.app"

cargo build --release

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/terminal-manager "$app/Contents/MacOS/terminal-manager"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Terminal Manager</string>
    <key>CFBundleDisplayName</key>
    <string>Terminal Manager</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.yuki5155.terminal-manager</string>
    <key>CFBundleExecutable</key>
    <string>terminal-manager</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSAppleEventsUsageDescription</key>
    <string>すでに開いている Terminal.app のタブを一覧に表示し、コマンドを送るために使います。</string>
</dict>
</plist>
PLIST

echo "作成しました: $app"
