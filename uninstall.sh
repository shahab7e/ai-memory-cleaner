#!/usr/bin/env bash
set -euo pipefail

rm -f "$HOME/.local/bin/ai-memory-cleaner"
rm -f "$HOME/.local/share/applications/ai-memory-cleaner.desktop"
rm -f "$HOME/.local/share/icons/hicolor/scalable/apps/ai-memory-cleaner.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
fi

echo "Uninstalled AI Memory Cleaner from ~/.local."
