# AGENTS.md — Repository Guide for AI Agents

This file defines the project context, non-negotiable engineering invariants, and workflow conventions for working in `keyboard-cleaning-windows`.

---

## 1. Project Overview

A lightweight, safe, offline Windows 10/11 utility for temporarily locking keyboard, mouse/touchpad, and touchscreen input during physical cleaning.

- Key docs:
  - `RESEARCH.md` — Windows input-blocking research, OS constraints, competitor UX, stack trade-offs, and Defender/SmartScreen guidance.
  - `ARCHITECTURE.md` — System architecture, lock state machine, threading model, and multi-monitor overlay spec.
  - `MEMORY.md` — Living project state, resolved/open decisions, and session log.

---

## 2. Non-Negotiable Win32 & Safety Invariants

Any agent writing or modifying input-blocking code **must** follow these rules:

1. **User-Mode Hooks Only:** Use `SetWindowsHookExW` (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`). Do **not** introduce kernel drivers, `BlockInput()` as the primary mechanism, or DLL injection.
2. **Never Block or Allocate in Hook Callbacks:** `LowLevelKeyboardProc` and `LowLevelMouseProc` must stay trivial and non-blocking (no I/O, no UI calls, no blocking mutexes, no heavy allocations). Violations trigger Windows `LowLevelHooksTimeout` and silent hook removal.
3. **Dedicated Hook Thread:** Always install low-level hooks on a dedicated thread running a Win32 message loop (`GetMessageW`), never on a slow UI/render thread.
4. **Hook Only When Locked:** Install hooks when entering `Arming`/`Locked` and call `UnhookWindowsHookEx` immediately upon returning to `Idle` (plus via RAII/`Drop` cleanup on exit or panic).
5. **Prevent Stuck Modifiers:** Account for hotkey key-up events when entering lock mode (arming delay or pass-through of initial key-ups) so `Ctrl`/`Alt`/`Shift`/`Win` never get stuck down.
6. **Always Provide a Safe Exit:** Never lock mouse + keyboard without both a deliberate keyboard unlock path (e.g., hold `Esc` for 3s or chord) and an optional auto-unlock failsafe timer.
7. **Respect Windows Boundaries:** Do not attempt hacky registry edits (like `DisableLockWorkstation`) to defeat `Win+L` or `Ctrl+Alt+Del`. Focus our overlay window on lock to mitigate UIPI with elevated windows.

---

## 3. Security & Antivirus Hygiene

Global keyboard hooks are heavily scrutinized by Windows Defender and SmartScreen:

- **Zero Telemetry / Zero Network:** Keep the app strictly offline (unless an explicit opt-in update check is later requested).
- **No Packers / Obfuscators:** Never add UPX or binary obfuscation to build scripts.
- **Complete Metadata:** Always configure Windows PE version info (`ProductName`, `FileDescription`, `CompanyName`) and proper manifests.
- **No Key Logging:** Never persist, log to disk, or transmit intercepted keystrokes. Only emit transient in-memory signals (e.g., unlock progress or anonymous wipe ripple events).

---

## 4. Development & Verification Rules

- **Host Environment Note:** Development may occur on **macOS** while targeting **Windows 10/11**.
  - Keep pure logic (lock state machine, hold-to-unlock timing, failsafe timer, settings schema) platform-independent so unit tests run locally on macOS via `cargo test` (or the chosen runtime's test runner).
  - Gate Win32 API calls cleanly behind `#[cfg(windows)]` (or platform modules) with a mock/noop backend for non-Windows test runs.
  - Validate Windows compilation and packaging via GitHub Actions (`windows-latest`) or a Windows VM/machine.
- **Update `MEMORY.md`:** Whenever a major architectural decision is finalized, a milestone completes, or a Windows-specific bug/lesson is discovered, update `MEMORY.md` concisely.
