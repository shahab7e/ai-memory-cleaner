#!/usr/bin/env bash
set -euo pipefail

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"

echo "Building optimized release binary (Rust)..."
cd "$PROJECT_DIR"
cargo build --release

BIN_SRC="$PROJECT_DIR/target/release/ai-memory-cleaner"
BIN_DST="$HOME/.local/bin/ai-memory-cleaner"
ICON_DIR="$HOME/.local/share/icons/hicolor/scalable/apps"
APP_DIR="$HOME/.local/share/applications"

mkdir -p "$HOME/.local/bin" "$ICON_DIR" "$APP_DIR"

cp -f "$BIN_SRC" "$BIN_DST"
chmod +x "$BIN_DST"

cp -f "$PROJECT_DIR/assets/ai-memory-cleaner.svg" "$ICON_DIR/ai-memory-cleaner.svg"

sed "s|%HOME%|$HOME|g" "$PROJECT_DIR/ai-memory-cleaner.desktop" > "$APP_DIR/ai-memory-cleaner.desktop"
chmod +x "$APP_DIR/ai-memory-cleaner.desktop"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" 2>/dev/null || true
fi

echo "Installed!"
echo "  Binary : $BIN_DST"
echo "  Menu   : AI Memory Cleaner (Zorin Start Menu -> System / Utilities)"
echo "  CLI    : ai-memory-cleaner [--mini | --tray | --status | --dump | --clear-cache | --clean-junk | --full]"
