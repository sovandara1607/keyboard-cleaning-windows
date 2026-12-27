# CleanBoard

A lightweight, 100% offline Windows 10/11 utility for safely locking keyboard, mouse/touchpad, and touchscreen input while cleaning your device.

## Download for Windows (x64)

Download the latest installer (`.exe` / `.msi`) or portable executable directly from **[GitHub Releases](https://github.com/sovandara1607/keyboard-cleaning-windows/releases/latest)**:
- **`CleanBoard_*_x64-setup.exe`** — Standard Windows installer (recommended)
- **`CleanBoard_*_x64_en-US.msi`** — Windows MSI package
- **`CleanBoard_*_x64-portable.exe`** — Single-file portable app (no installation required)
- **`SHA256SUMS.txt`** — SHA-256 checksums for every file

> **SmartScreen note:** Releases are currently unsigned open-source builds. If Windows SmartScreen warns on first launch, click **More info → Run anyway** (or verify against `SHA256SUMS.txt`).

## Features

- **Selective Lock Modes:**
  - **Keyboard Only** — locks all typing while keeping your mouse free to click **Unlock**.
  - **Keyboard + Mouse / Touchpad** — full laptop wipe mode; unlocks by **holding `Esc` for 3 seconds** (with live progress ring) or pressing `Ctrl + Alt + U`.
  - **Screen Clean (Dust Check)** — locks all input and turns every display matte black so dust and smudges are easy to see.
- **Safety Failsafes:**
  - User-mode Win32 low-level hooks (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`) on a dedicated message-pump thread — zero kernel drivers, and Windows automatically restores input if the app exits or crashes.
  - Configurable **Auto-Unlock Timer** (`30s / 1m / 2m / 5m / Off`) with `+30s` extension.
  - Arming grace period prevents stuck modifier keys after triggering the global hotkey (`Ctrl + Alt + K`).
- **Privacy-First Feedback:** Optional **Wipe Ripple** canvas visualizes swallowed wipes across 16 anonymous spatial zones — zero key logging, zero telemetry, zero network calls.
- **Persistent Settings:** Automatically saves your last mode, timer, and ripple preference offline in your OS app config directory (`settings.json`).

---

## Quick Start

### Prerequisites
- [Rust](https://rustup.rs/) (stable)
- [Node.js](https://nodejs.org/) (v22+) & [pnpm](https://pnpm.io/) (v11+)

### 1. Install Dependencies
```bash
pnpm install
```

### 2. Run Locally (macOS Interactive Preview or Native Windows)
```bash
pnpm tauri dev
```
- **On Windows 10/11:** Installs real user-mode `WH_KEYBOARD_LL` / `WH_MOUSE_LL` hooks when locked.
- **On macOS:** Uses a safe in-memory mock backend so you can preview the Control Panel, System Tray, Multi-Monitor Overlays, Dark Screen Dust-Check, Wipe Ripples, Hold-`Esc` (3s), and `Ctrl + Alt + U` unlock flow right on your Mac.

### 3. Run Tests & Lints
```bash
pnpm run typecheck
pnpm run build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

### 4. Build Windows Installers (`.exe`, `.msi`, NSIS)
- **On a Windows machine:**
  ```bash
  pnpm tauri build
  ```
  Outputs are generated in `target/release/bundle/msi/` and `target/release/bundle/nsis/`.
- **From macOS via GitHub Actions:**
  Push this repository to GitHub. The workflow in `.github/workflows/ci.yml` automatically tests on macOS + Windows and uploads a `cleanboard-windows-x64` artifact containing `cleanboard.exe`, `.msi`, and NSIS installers.

---

## Known Windows OS Boundaries
- `Ctrl + Alt + Del` (Secure Attention Sequence) and `Win + L` (Lock Workstation) are reserved by Windows at the OS/kernel level and cannot be blocked by user-mode hooks.
- Firmware/ACPI keys (Power, Sleep, laptop `Fn` brightness/airplane keys) are handled by hardware before reaching Windows.

## Documentation
- [RESEARCH.md](./RESEARCH.md) — Windows input-blocking research, UX benchmarks, and Defender/SmartScreen guidance.
- [ARCHITECTURE.md](./ARCHITECTURE.md) — Lock state machine, hook threading model, and multi-monitor overlay spec.
- [AGENTS.md](./AGENTS.md) — Engineering invariants and repo rules.
- [MEMORY.md](./MEMORY.md) — Project status and decision log.
