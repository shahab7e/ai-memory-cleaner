# AI Memory Cleaner (Zorin OS / Linux)

A fast, ultra-low-memory **Rust** desktop app with a **CleanMyMac-inspired** interface for Zorin OS and Ubuntu/Debian Linux to monitor **VRAM, Shared GTT, System RAM, GPU Load/Temp, and CPU** in real time, gracefully **dump AI models** from ComfyUI, Ollama, A1111/Forge, and LM Studio, flush Linux kernel RAM caches, and safely clean system caches & temp files.

## Highlights

- **Pure Rust + native GTK3/Cairo** — single ~830 KB stripped binary, ~0 VRAM overhead (CPU-rendered Cairo), ~27 MiB RSS in panel tray mode (~56 MiB full GUI), single-instance activation (`~5 ms`).
- **CleanMyMac-inspired Velvet Twilight UI** — 5 focused modules:
  1. **Smart Clean**: Glowing animated dual-ring orb (VRAM + RAM), 4 clickable live summary tiles, and 1-click **Smart Clean**, **Dump AI Models**, **Clear RAM Cache**, and **Clean Junk**.
  2. **Live Monitor**: Real-time 1-second 60s Bezier sparkline graphs for **GPU VRAM + Shared GTT** and **System RAM + Kernel Cache**, peak tracking, GPU temp/load, CPU load, and Swap status.
  3. **AI Models**: Non-destructive model unloading for **ComfyUI** (`POST /free` without closing your canvas, queue busy detection + **Interrupt & Unload**, and optional `~/ComfyUI/comfyui_app.sh --restart/--stop`), **Ollama** (`keep_alive=0` for chat & embedding models + `ollama stop` / systemd stop), **A1111 / Forge**, and **LM Studio**.
  4. **System Junk & Caches**: Fast Rust scanner and safe cleaner for ComfyUI temp/cache (never touches `ComfyUI/output` or models), ROCm/Mesa GPU shader caches, browser caches (`~/.cache` only — never logins/cookies), desktop thumbnails/app caches, stale user `/tmp` files (protects locks, sockets, dotfiles & active browser/AI temp dirs), Trash (opt-in), and APT/systemd journals (admin opt-in).
  5. **Processes**: Live per-process VRAM, GTT, and RAM attribution via AMD `/proc/*/fdinfo`, ROCm `/sys/class/kfd`, and NVIDIA `nvidia-smi` fallback — with automatic protection for desktop/compositor processes (`gnome-shell`, `Xwayland`, `xdg-desktop-portal`, etc.).
- **Mini Monitor HUD** (`--mini`) — CleanMyMac Menu-style compact floating live widget.
- **Zorin Panel Monitor** — Built-in Ayatana indicator displaying live `VRAM · RAM` directly in your panel with 1-click cleanup actions.

## Prerequisites (Zorin OS / Ubuntu / Debian)

```bash
sudo apt install build-essential pkg-config libgtk-3-dev libayatana-appindicator3-dev
```

Requires the [Rust toolchain](https://rustup.rs/) (`cargo` & `rustc`).

## Build & Install

```bash
git clone https://github.com/shahab7e/ai-memory-cleaner.git
cd ai-memory-cleaner
./install.sh
```

This builds the LTO-optimized release binary and installs:
- `~/.local/bin/ai-memory-cleaner`
- `~/.local/share/applications/ai-memory-cleaner.desktop`
- `~/.local/share/icons/hicolor/scalable/apps/ai-memory-cleaner.svg`

To uninstall:

```bash
./uninstall.sh
```

## CLI & Keyboard Shortcuts

```bash
ai-memory-cleaner               # Full GUI + Zorin Panel Monitor
ai-memory-cleaner --mini        # Compact Mini Monitor HUD
ai-memory-cleaner --tray        # Start quietly in the Zorin panel
ai-memory-cleaner --status      # Live telemetry & junk summary in terminal
ai-memory-cleaner --dump        # Unload all AI models (no password)
ai-memory-cleaner --clear-cache # Flush Linux RAM caches (uses pkexec/sudo)
ai-memory-cleaner --clean-junk  # Clean default safe caches & temp files
ai-memory-cleaner --full        # Dump AI models + flush Linux RAM caches
```

## License

MIT — see [LICENSE](LICENSE).
