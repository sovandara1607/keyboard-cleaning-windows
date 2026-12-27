# Research: Windows Keyboard Cleaning App

> Date: 2026-12-27
> Goal: Research technical mechanisms, OS constraints, UX patterns, tech stacks, and distribution considerations for building a safe, polished Windows keyboard (and laptop) cleaning utility.

---

## 1. Market & UX Benchmarks

Existing Windows utilities validate clear user expectations and expose common pain points:

| App | Strengths | Weaknesses / Gaps |
| :--- | :--- | :--- |
| **KeyFreeze** (Jitbit) | Simple, lightweight, well-known pioneer; countdown before locking. | Dated UX; relies on `Ctrl+Alt+Del` to unlock (jarring and confusing for casual users); limited shortcut customization. |
| **Keyboard Cleaning Lock** (Microsoft Store) | Modern Fluent UI, global hotkey (`Ctrl+Alt+L`), selective keyboard vs. mouse/touchpad lock, full-screen indicator overlay, auto-unlock timer, offline/no telemetry. | Closed-source store utility. |
| **Keylock / OSS tools** | Transparent (important for hook-based apps), lightweight, configurable shortcuts, tray-based. | Often minimal visual feedback ("is it actually locked?"). |

### Key UX Pillars
1. **Unambiguous Lock State:** Users must instantly know cleaning mode is active (topmost translucent or blackout overlay + tray icon badge) so they never think the PC froze.
2. **Selective Peripheral Locking:**
   - **Keyboard Only:** Ideal for desktops—lets the user wipe a mechanical keyboard while still using the mouse to click **Unlock**.
   - **Keyboard + Mouse/Touchpad:** Essential for laptops when wiping the palm rest and trackpad.
   - **Screen Clean Mode (Optional):** Solid dark/black fullscreen backdrop makes dust and smudges easy to spot while absorbing touchscreen taps on 2-in-1s (e.g., Surface).
3. **Foolproof Unlock Safety Nets:** Never trap the user.
   - Mouse-only unlock button (when mouse is unlocked).
   - Deliberate key hold (e.g., **hold `Esc` for 3 seconds** with a visible progress ring) or multi-key chord (e.g., `Ctrl+Alt+U`) when both keyboard and mouse are locked.
   - Configurable **Auto-Unlock Failsafe Timer** (e.g., 30s / 1m / 2m / 5m) that guarantees input is restored even if the user forgets how to unlock.
4. **Delightful Feedback:** Optional subtle key-wipe counter or visual ripple/keyboard heatmap on the overlay so the user immediately sees stray cloth presses being safely swallowed.

---

## 2. Windows Input-Blocking Mechanisms

| Mechanism | How It Works | Pros | Cons / Verdict |
| :--- | :--- | :--- | :--- |
| **Low-Level Global Hooks (`SetWindowsHookEx` with `WH_KEYBOARD_LL` & `WH_MOUSE_LL`)** | Installs user-mode callbacks that receive raw input events before target windows. Returning a non-zero value (`1`) instead of calling `CallNextHookEx` swallows the event. | **Recommended.** No Administrator privileges needed by default; supports selective blocking and custom unlock sequences; Windows automatically cleans up hooks if the process crashes (cannot permanently brick input). | Cannot block `Ctrl+Alt+Del` or `Win+L`; subject to UIPI on elevated windows; strict callback timeout. |
| **`BlockInput(TRUE)` (Win32)** | Blocks all keyboard and mouse input simultaneously. | Single API call. | Requires Administrator elevation (UAC); cannot separate keyboard vs. mouse; immediately cancelled by `Ctrl+Alt+Del`. |
| **Raw Input API (`RegisterRawInputDevices` / `WM_INPUT`)** | Receives device-tagged HID events (with VID/PID / device path). | Can distinguish built-in touchpad vs. external USB mouse. | **Observational only**—cannot swallow/block events on its own. |
| **Kernel-Mode Filter Driver** (e.g., custom WDF upper filter or Interception) | Intercepts/drops raw scancodes inside the kernel driver stack (`kbdclass`/`mouclass`). | Can block even `Ctrl+Alt+Del` and `Win+L`. | Requires EV code signing + Microsoft WHQL/attestation signing, admin install, and **frequently conflicts with kernel anti-cheats** (Vanguard, Easy Anti-Cheat, BattlEye). Overkill for a cleaning app. |

---

## 3. Critical Windows Constraints & Edge Cases

### 3.1 Unblockable OS & Hardware Keys
- **`Ctrl + Alt + Del` (Secure Attention Sequence):** Enforced by the Windows kernel/Winlogon; `WH_KEYBOARD_LL` never receives or blocks it.
- **`Win + L` (Lock Workstation):** Handled by Windows at a higher security layer. Even with `WH_KEYBOARD_LL` active, accidental `Win + L` can trigger the Windows lock screen. This is harmless during cleaning (a locked screen also prevents stray typing), so the app should treat it gracefully and document it clearly.
- **Hardware / Firmware Keys:** Power button, Sleep key, and laptop `Fn` combos (brightness, keyboard backlight, airplane mode) are often handled by the embedded controller (EC) or ACPI before reaching Windows user-mode hooks.

### 3.2 UIPI (User Interface Privilege Isolation)
- A standard (medium-integrity) process's `WH_KEYBOARD_LL` / `WH_MOUSE_LL` hook **does not receive events while an elevated (Administrator) window has focus** (e.g., elevated Terminal, Task Manager, installers, UAC prompts).
- **Mitigation:**
  1. When entering Cleaning Mode, bring our own topmost overlay window to the foreground so focus moves away from any elevated window.
  2. Offer an optional **"Run as Administrator"** mode for power users who want hooks to work even if an elevated window somehow gains focus.

### 3.3 `LowLevelHooksTimeout` (Silent Unhooking)
- Because low-level hooks run synchronously in the system input path, Windows enforces a strict timeout (typically 300ms–1000ms max).
- If a hook callback stalls (due to UI rendering, synchronous I/O, lock contention, a managed runtime GC pause, or hitting a debugger breakpoint), **Windows silently removes the hook** with no error notification.
- **Mitigation:**
  - Install hooks on a **dedicated Win32 thread** running a clean `GetMessage` loop, completely decoupled from UI rendering.
  - Keep `LowLevelKeyboardProc` / `LowLevelMouseProc` tiny, non-blocking, and allocation-free (only read atomic state, update minimal state/post async message, and return `1`).

### 3.4 Stuck Modifier Keys on Lock Activation
- If the user activates cleaning mode with a hotkey like `Ctrl + Alt + L`, swallowing the subsequent `WM_KEYUP` / `WM_SYSKEYUP` events leaves Windows thinking `Ctrl`, `Alt`, or `L` is permanently held down.
- **Mitigation:**
  - Enter an **Arming** phase (wait for trigger keys to be released, or use a short 300ms–1s countdown) before swallowing events, and/or allow `KEYUP` events to pass through for any keys already pressed when the lock engaged.

### 3.5 Precision Touchpads (PTP) & Touchscreens
- `WH_MOUSE_LL` blocks standard pointer movement, clicks, and scrolling, while `WH_KEYBOARD_LL` catches Precision Touchpad multi-finger gestures that synthesize keyboard shortcuts (`Win+Tab`, `Alt+Tab`, `Win+Ctrl+Left/Right`).
- Pure `WH_MOUSE_LL` cannot natively tell an external USB mouse apart from an internal laptop touchpad (distinguishing devices requires combining Raw Input with driver/HID inspection, which adds complexity and fragility). Blocking all pointing devices in "Keyboard + Mouse/Touchpad" mode is standard and reliable.
- Covering all monitors with a topmost overlay window also intercepts touchscreen contact events (`WM_POINTER*` / `WM_TOUCH`) on laptops/tablets.

---

## 4. Tech Stack Comparison

Since development is currently happening on a **macOS host** targeting **Windows 10/11 (x64 & ARM64)**:

| Stack | Binary Size | Hook Safety | UI Polish | macOS Dev Experience |
| :--- | :--- | :--- | :--- | :--- |
| **Rust + Tauri v2** *(Recommended)* | ~5–10 MB (uses system WebView2) | **Excellent** — native `windows-rs`, zero GC pauses in hook callbacks. | High — modern HTML/CSS/TS UI, crisp animations (progress rings, key-wipe visualizer, Mica/acrylic effects). | Great — edit Rust + frontend locally, run unit tests on macOS, build Windows `.exe`/`.msi` in GitHub Actions or Windows VM. |
| **Pure Rust (`windows-rs` + `egui` / `Slint` / Win32)** | ~1–5 MB standalone `.exe` | **Excellent** — zero runtime/GC overhead. | Moderate — very fast, though native Fluent/Win11 polish takes more manual work. | Great — pure Cargo workspace; portable core tests run on macOS. |
| **C# / .NET 8+ (WPF or WinUI 3)** | ~60–80 MB self-contained (or small framework-dependent) | Good if careful — must avoid GC pauses/allocations in `WH_KEYBOARD_LL` (or use NativeAOT). | **Best** native Windows 11 Fluent / MSIX integration. | Harder to preview UI without a Windows machine/VM. |
| **C++ (Win32 / Direct2D)** | <500 KB | **Excellent** — smallest footprint, lowest AV heuristic noise. | Slower UI iteration. | Cross-compile possible (`mingw`/`clang-cl`), slower iteration than Tauri. |

---

## 5. Security, Code Signing & Windows Defender / SmartScreen

Because `WH_KEYBOARD_LL` is the primary Win32 API abused by keyloggers, **unsigned executables using it frequently trigger Windows Defender heuristic alerts (`!ml` / `Heur`) and SmartScreen "Unknown Publisher" blocks**.

### Practical Mitigation Strategy
1. **Clean Binary Hygiene:**
   - **Never** pack or obfuscate the executable (avoid UPX, custom packers, etc.).
   - Populate complete Windows PE version metadata (`CompanyName`, `FileDescription`, `ProductName`, `LegalCopyright`) and an explicit application manifest.
   - Keep the app 100% offline with zero network calls or telemetry.
   - Keep source code open and auditable if distributing publicly.
2. **Code Signing & Distribution Paths:**
   - **Microsoft Store (MSIX):** Best low-friction path for indie apps—Microsoft signs the MSIX package upon certification, eliminating SmartScreen warnings without buying a standalone CA certificate.
   - **Azure Trusted Signing (~$10/month):** Cloud-based signing integrated with GitHub Actions CI for direct `.exe` / `.msi` / **Winget** releases.
   - **Defender False Positive Portal:** Submit new release binaries to [Microsoft Defender Security Intelligence](https://www.microsoft.com/en-us/wdsi/filesubmission) as *Software developer / False positive* if a heuristic alert occurs.
