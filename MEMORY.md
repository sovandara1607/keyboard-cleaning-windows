# MEMORY.md — Project Memory & Status

> Living record of decisions, current state, open questions, and hard-won lessons. Keep concise and up to date.

---

## Current Status

- **Phase:** v1 Scaffold Complete & Verified (macOS build, TypeScript/Vite build, `cleaner-core` unit tests, and strict Clippy all passing).
- **App Name:** CleanBoard
- **Tech Stack:** Rust (`windows-rs` 0.58) + Tauri v2 + React/TypeScript (Vite) + pnpm 11.
- **Workspace:** `/Users/dara/development/keyboard-cleaning-windows` (macOS dev host targeting Windows 10/11).

### Implemented Components
- `crates/cleaner-core/` — Pure-Rust lock state machine (`Idle` -> `Arming` -> `Locked` -> `Unlocking` -> `Idle`), stuck-modifier `Arming` pass-through, `Hold Esc` (3s) + `Ctrl+Alt+U` unlock chord + monotonic failsafe auto-unlock timer, anonymous 16-zone wipe hashing (zero keylogging), offline JSON settings persistence (`storage.rs`), `MockHookBackend` (non-Windows/tests), and `#[cfg(windows)]` `Win32HookBackend` (dedicated Win32 message-pump thread, `PeekMessageW` queue initialization, lock-free atomic `WH_KEYBOARD_LL`/`WH_MOUSE_LL` callbacks, RAII `UnhookWindowsHookEx` drop guard, `SetForegroundWindow` UIPI mitigation).
- `src-tauri/` — Tauri v2 desktop host with system tray menu, global hotkey (`CmdOrCtrl+Alt+K`), multi-monitor topmost borderless overlay orchestration, offline `settings.json` load/save, 50ms independent watchdog thread, non-Windows interactive preview command (`simulate_key_event`), and MSI/NSIS bundle metadata.
- `src/` — Control Panel UI + Fullscreen Cleaning Overlay UI (Keyboard Only, Keyboard + Mouse/Touchpad, Screen Clean Dust-Check mode, Hold-Esc circular progress ring, countdown + `+30s` extend, dim HUD toggle, and HTML5 `WipeRippleCanvas`).
- `.github/workflows/ci.yml` — Cross-platform CI (`macos-latest` + `windows-latest`) running typecheck, Vite build, `cleaner-core` tests, `cargo clippy -D warnings`, and Windows x64 MSI/NSIS builds with artifact upload.
- `README.md` — Step-by-step setup, macOS preview, Windows build, and CI usage guide.

---

## Locked-In Technical Findings & Lessons

- **Input Locking:** User-mode `SetWindowsHookExW` (`WH_KEYBOARD_LL` + optional `WH_MOUSE_LL`) on a dedicated Win32 message-pump thread. Call `PeekMessageW(..., PM_NOREMOVE)` before signaling the hook thread's TID so `PostThreadMessageW` never races queue creation.
- **Hook Callback Safety:** All state inside `low_level_keyboard_proc` / `low_level_mouse_proc` uses strictly lock-free atomics (zero heap allocations, zero mutex locks, zero I/O) to avoid `LowLevelHooksTimeout` silent unhooking.
- **Known Windows Limits:** `Ctrl+Alt+Del`, `Win+L`, and firmware `Fn`/power keys cannot be blocked in user-mode. UIPI hides elevated-window input from non-elevated hooks (mitigated by focusing our primary topmost overlay via `SetForegroundWindow`).
- **Tooling Notes:**
  - `pnpm` 11 requires `allowBuilds: { esbuild: true }` in `pnpm-workspace.yaml` (not `package.json`).
  - `cargo-platform` is pinned to `0.3.3` in `Cargo.lock` for compatibility with Rust `1.96.1` (`0.3.5` requires Rust `1.97`).

---

## Next Steps

1. Push the initialized git repository to GitHub to run the first `windows-latest` CI build and download the `cleanboard-windows-x64` artifacts (`.exe`, `.msi`, NSIS installer).
2. Smoke-test on a real Windows 10/11 machine/VM (test `KeyboardOnly`, `KeyboardAndPointer` Hold-`Esc` + `Ctrl+Alt+U`, `ScreenClean` Dust-Check, multi-monitor overlays, stuck-modifier release after `Ctrl+Alt+K`, and elevated window UIPI focus handoff).
3. Future v1.1 polish: customizable global hotkey, optional Admin elevation toggle, and Microsoft Store (MSIX) / Azure Trusted Signing setup.

---

## Session Log

- **2026-12-27:** Completed Windows keyboard cleaning research and authored `RESEARCH.md`, `ARCHITECTURE.md`, `AGENTS.md`, and `MEMORY.md`.
- **2026-12-27:** Scaffolded the full CleanBoard Rust + Tauri v2 workspace (`cleaner-core`, `src-tauri`, React/TS Control Panel + Multi-Monitor Cleaning Overlay with Dark Screen Dust-Check and anonymous Wipe Ripple Canvas, generated app icons, and GitHub Actions Windows CI).
- **2026-12-27:** Added atomic offline settings persistence (`crates/cleaner-core/src/storage.rs`), interactive macOS preview key simulation on overlay, `README.md`, and initialized git repository with clean initial commit. Verified all 9 unit tests, TypeScript/Vite build, and strict Clippy.
- **2026-12-27:** Redesigned UI to authentic Windows 11 Fluent Design 2 / WinUI 3 (auto Light/Dark system theme, native `SettingsCard` rows, WinUI 3 `RadioButton`/`ComboBox`/`ToggleSwitch`/`AccentButton`/`InfoBar`, `ContentDialog` cleaning overlay with WinUI 3 `ProgressBar`, crisp Fluent SVG icons). Added `.github/workflows/release.yml` to build and publish Windows x64 MSI, NSIS, portable EXE, and `SHA256SUMS.txt` on version tags (`v*`).
- **2026-12-27:** Hardened every lock/unlock lifecycle path: added monotonic `session_id` guarding against stale hook unlock signals, synchronous `SetWindowsHookExW` engage ack on Windows, `tauri-plugin-single-instance` (focuses existing window instead of spawning duplicates), flicker-free hidden-until-positioned shadowless overlays, external overlay close safety unlock, dynamic tray tooltip + mode sync, Screen Clean auto-dimming HUD, and optional Authenticode signing hook in `release.yml`.
- **2026-12-27:** Configured Microsoft Store MSIX packaging (`msix/AppxManifest.xml` + `msix/Assets/` + `makeappx pack` in `release.yml`) for `SovandaraRith.CleaningBoard` (`CN=90BEE677-AC36-4397-A00B-DCF82F118E73`, PublisherDisplayName `Sovandara Rith`) and bumped to `v0.1.1`.
- **2026-12-28:** Windows safety audit: prepare and verify every overlay off the UI thread before engaging hooks; serialize lock transitions and isolate late messages. Restrict arming key-up exceptions to activation keys and modifiers so Esc taps cancel and F1–F24/media releases stay blocked. Firmware Fn/ACPI actions remain outside the hook. Added portable and Windows callback regressions; real hardware smoke test pending.
