# Architecture Spec: Windows Keyboard Cleaning App

> Status: **Draft / Proposed Default** (pending final confirmation of UI stack and MVP scope).
> Recommended Default Stack: **Rust (`windows-rs`) core + Tauri v2 UI shell** (designed so the core crate remains UI-agnostic if Pure Rust or another shell is chosen).

---

## 1. High-Level Design Goals

1. **Zero Input Bricking:** Process crash, panic, or force-kill must immediately restore normal keyboard/mouse input (guaranteed by Windows user-mode hook cleanup + explicit `Drop` guards).
2. **Zero Hook Timeouts:** Hook callbacks must execute in microseconds—no heap allocations, no mutex locks that contend with UI, no I/O, no GC pauses.
3. **Clear Visual Safety:** Always display unambiguous lock status and unlock instructions, with an optional auto-unlock failsafe timer.
4. **Portable Core Logic:** Separate the pure lock/unlock state machine from Win32 FFI so core logic can be unit-tested directly on macOS and CI.

---

## 2. Module Breakdown

```text
keyboard-cleaning-windows/
├── crates/
│   └── cleaner-core/          # Platform-independent state machine + Windows hook engine
│       ├── state.rs           # LockMode, LockState, HoldUnlockTracker, Timer logic (portable)
│       ├── win32_hook.rs      # #[cfg(windows)] WH_KEYBOARD_LL / WH_MOUSE_LL thread & message pump
│       └── tray_hotkey.rs     # #[cfg(windows)] Global hotkey registration (RegisterHotKey)
├── src-tauri/                 # Tauri v2 desktop host (tray icon, multi-monitor overlay windows, IPC)
├── src/                       # Frontend UI (settings popover + fullscreen cleaning overlay)
└── .github/workflows/         # Windows x64/ARM64 build + macOS/Windows test CI
```

*(Note: If we choose Pure Rust with `egui`/`Slint`/Win32 instead of Tauri v2, `crates/cleaner-core` stays identical and only the UI shell changes.)*

---

## 3. Lock & Unlock State Machine (`cleaner-core/state.rs`)

```text
          [Activate Lock]                  [Trigger keys released / delay elapsed]
  Idle ───────────────────► Arming ────────────────────────────────────────────────► Locked
   ▲                          │                                                       │  ▲
   │                          │ [Cancel]                                              │  │
   │                          ▼                                    [Hold Esc / Chord] │  │ [Released early]
   └──────────────────────────┴───────────────────────────────────────────────────────┼──┘
   ▲                                                                                  ▼
   │                         [Hold duration met OR Mouse Unlock OR Timer expired]  Unlocking
   └──────────────────────────────────────────────────────────────────────────────────┘
```

### Lock Modes
- `KeyboardOnly`: Swallows keyboard events; mouse/touchpad remains free so user can click **Unlock**.
- `KeyboardAndPointer`: Swallows keyboard + mouse/touchpad events; unlocks via deliberate key hold (e.g., hold `Esc` for 3.0s) or custom chord (e.g., `Ctrl + Alt + U`).
- `ScreenClean`: Same as `KeyboardAndPointer`, plus solid dark fullscreen backdrop across all monitors to expose dust/smudges and absorb touchscreen input.

### Stuck-Modifier Prevention (`Arming` State)
When activated via global hotkey (e.g., `Ctrl + Alt + K`):
1. Transition to `Arming` for ~300ms (or until all currently pressed keys emit `KEYUP`).
2. Only enter `Locked` once modifier keys are clear, or allow `WM_KEYUP` / `WM_SYSKEYUP` to pass through for virtual keys that were down at lock entry.

### Failsafe Auto-Unlock Timer
- Optional configurable duration (default e.g. `120s`, toggleable or presets `30s / 60s / 2m / 5m / Off`).
- Tracked using a monotonic clock (`Instant`), evaluated independently of UI freezes so it unlocks even if the webview/overlay stalls.

---

## 4. Threading & Hook Architecture (`win32_hook.rs`)

### Dedicated Hook Thread
Low-level Windows hooks must run on a thread with an active Win32 message loop (`GetMessageW`) that is never blocked by UI work.

```text
┌───────────────────────────────┐        Atomic flags / lock-free SPSC channel        ┌──────────────────────────────┐
│  UI & App Controller Thread   │ ◄─────────────────────────────────────────────────► │   Dedicated Hook Thread      │
│  - System Tray                │                                                     │   - SetWindowsHookExW(KB)    │
│  - Multi-Monitor Overlay(s)   │   Commands: Lock(mode), Unlock, Shutdown            │   - SetWindowsHookExW(Mouse) │
│  - Countdown & Progress UI    │   Events:   KeySwallowed(vk), UnlockProgress(0..1), │   - GetMessageW() loop       │
│  - Settings Persistence       │             Unlocked(reason)                        │   - UnhookWindowsHookEx on   │
└───────────────────────────────┘                                                     │     unlock / thread exit     │
                                                                                      └──────────────────────────────┘
```

### Callback Execution Rules
Inside `LowLevelKeyboardProc` / `LowLevelMouseProc`:
1. If `nCode < 0`, immediately return `CallNextHookEx`.
2. Check atomic `IS_LOCKED` flag (`Ordering::Acquire`). If `false`, pass through.
3. Update non-blocking hold-to-unlock tracker (using `KBDLLHOOKSTRUCT.time` or `Instant`, no heap allocation).
4. Push lightweight copy-type `HookEvent` (e.g., `{ vk_code, is_down }`) into a bounded try-send channel (drop if full—never block!).
5. Return `LRESULT(1)` to swallow the event.
6. Only install hooks while actively locked (or unhook immediately on return to `Idle`) so the app has **zero** global hook overhead when idle in the system tray.

---

## 5. Multi-Monitor Overlay & UIPI Handling

- **Overlay Creation:** Enumerate all active monitors (`EnumDisplayMonitors` / Tauri `available_monitors`) and spawn a borderless, `always_on_top`, `skip_taskbar` window per monitor.
- **UIPI Mitigation:** Call `SetForegroundWindow` on the primary overlay window upon entering `Locked` state so keyboard focus leaves any elevated Administrator window.
- **Touchscreen Support:** Fullscreen topmost overlay windows naturally capture touch/pen pointer input during cleaning.
- **Primary Overlay Controls:**
  - Clear status pill: *"Cleaning Mode Active — Keyboard Locked"* (or *"Keyboard & Mouse Locked"*).
  - Big **Unlock** button (in `KeyboardOnly` mode) or live circular progress bar (*"Hold Esc for 3s to unlock"*) in `KeyboardAndPointer` / `ScreenClean` mode.
  - Remaining auto-unlock countdown timer (with `+30s` button when mouse is unlocked).
  - Optional subtle keystroke ripple / counter showing blocked wipes in real time.
  - Toggle for **Dark Screen (Dust Check)** mode.
  - Subtle note on Windows limits (*"Note: Ctrl+Alt+Del and Win+L are reserved by Windows"*).

---

## 6. Build, Testing & Release Pipeline

- **Cross-Platform Dev Flow (macOS Host -> Windows Target):**
  - Run `cargo test` on macOS for all pure state machine, unlock-hold timing, stuck-modifier, and config logic.
  - Use GitHub Actions (`windows-latest`) to compile, lint (`cargo clippy`), run Windows-specific integration checks, and upload unsigned/signed `.exe`/`.msi` artifacts for testing.
- **Release Packaging (Future Phase):**
  - Portable `.exe` + MSI/NSIS installer via GitHub Releases & Winget.
  - Optional MSIX package for Microsoft Store (provides Microsoft signing to avoid SmartScreen prompts).
  - Complete Windows version resource metadata (`winres` / Tauri bundle metadata) and no binary packers (no UPX).
