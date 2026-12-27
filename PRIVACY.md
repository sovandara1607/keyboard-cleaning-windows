# Privacy Policy — CleaningBoard (CleanBoard)

**Effective Date:** December 27, 2026  
**Publisher:** Sovandara Rith  
**Repository:** https://github.com/sovandara1607/keyboard-cleaning-windows  

## 1. Summary

CleaningBoard is a 100% offline Windows utility designed to temporarily block keyboard, mouse, touchpad, and touchscreen input while you physically clean your device.

**We do not collect, store, log, sell, or transmit any personal data or keystrokes.**

## 2. How Input Blocking Works (No Keystroke Logging)

While Cleaning Mode is active, CleaningBoard uses standard Windows user-mode low-level hooks (`SetWindowsHookExW` with `WH_KEYBOARD_LL` and, when selected, `WH_MOUSE_LL`) solely to discard accidental input events and detect your unlock shortcut (holding `Esc` for 3 seconds or pressing `Ctrl + Alt + U`).

- Hooks are installed **only** while Cleaning Mode is active and are uninstalled immediately when you unlock or close the app.
- Intercepted keystrokes and pointer events are **never logged to disk, never saved to memory buffers, and never transmitted over any network**.
- When optional visual wipe feedback is enabled, the app only uses a transient, non-reversible numeric zone hash in memory to animate anonymous ripples on screen.

## 3. Data Stored Locally on Your Device

CleaningBoard stores a single local configuration file (`settings.json`) in your Windows user profile (`%APPDATA%\dev.cleanboard.app\`) containing only your app preferences:
- Selected input lock mode (`keyboardOnly`, `keyboardAndPointer`, or `screenClean`)
- Auto-unlock failsafe timer duration
- Visual wipe feedback on/off preference

This file never leaves your device and is deleted when you uninstall the app or remove the folder.

## 4. Network Access, Analytics & Third Parties

- **Zero network requests:** CleaningBoard does not connect to the internet.
- **Zero telemetry or analytics:** No crash reporting, usage tracking, advertising SDKs, or third-party trackers are included.
- **Open source:** The complete source code is publicly auditable at https://github.com/sovandara1607/keyboard-cleaning-windows.

## 5. Children's Privacy

Because CleaningBoard collects no personal information of any kind, it does not knowingly collect data from children under 13 (or the applicable age in your jurisdiction).

## 6. Changes to This Policy

If future versions introduce any optional feature that changes data handling, this Privacy Policy will be updated alongside the release notes before that feature is enabled.

## 7. Contact

If you have questions about this Privacy Policy, please open an issue at:  
https://github.com/sovandara1607/keyboard-cleaning-windows/issues
