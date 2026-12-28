//! Windows low-level input hook backend (`WH_KEYBOARD_LL` & `WH_MOUSE_LL`).
//!
//! Safety & Win32 Invariants (see AGENTS.md):
//! - Hooks live on a dedicated OS thread running a brisk `GetMessageW` loop.
//! - `low_level_keyboard_proc` and `low_level_mouse_proc` perform ZERO heap allocations,
//!   ZERO blocking mutex locks, and ZERO I/O — only atomic reads/writes and `CallNextHookEx`.
//! - Hooks are installed only while locked and removed immediately via `UnhookWindowsHookEx`
//!   (plus RAII `Drop` cleanup on thread exit).
//! - Arming grace period passes through `WM_KEYUP`/`WM_SYSKEYUP` so hotkey modifiers never stick.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, PeekMessageW, PostThreadMessageW,
    SetForegroundWindow, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HHOOK,
    KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_XBUTTONDOWN,
};

use crate::backend::{HookPollState, InputHookBackend};
use crate::state::{
    anonymous_zone, is_alt_vk, is_ctrl_vk, pass_activation_release, LockConfig, LockMode,
    UnlockReason, WipePulse, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_U,
};

const WM_APP_ENGAGE: u32 = WM_APP + 1;
const WM_APP_DISENGAGE: u32 = WM_APP + 2;
const WM_APP_SHUTDOWN: u32 = WM_APP + 3;

/// All state touched by `LowLevelKeyboardProc` and `LowLevelMouseProc` is strictly lock-free atomics.
struct HookAtomicState {
    active: AtomicBool,
    session_id: AtomicU64,
    blocks_pointer: AtomicBool,
    arming_until_ms: AtomicU64,
    esc_hold_start_ms: AtomicU64,
    esc_hold_duration_ms: AtomicU32,
    ctrl_down: AtomicBool,
    alt_down: AtomicBool,
    unlock_reason: AtomicU8,
    swallowed_count: AtomicU64,
    last_wipe_zone: AtomicU8,
}

impl HookAtomicState {
    const fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            session_id: AtomicU64::new(0),
            blocks_pointer: AtomicBool::new(false),
            arming_until_ms: AtomicU64::new(0),
            esc_hold_start_ms: AtomicU64::new(0),
            esc_hold_duration_ms: AtomicU32::new(3000),
            ctrl_down: AtomicBool::new(false),
            alt_down: AtomicBool::new(false),
            unlock_reason: AtomicU8::new(0),
            swallowed_count: AtomicU64::new(0),
            last_wipe_zone: AtomicU8::new(0),
        }
    }

    fn reset_for_engage(&self, session_id: u64, config: LockConfig, now_ms: u64) {
        self.active.store(false, Ordering::Release);
        self.session_id.store(session_id, Ordering::Release);
        self.blocks_pointer
            .store(config.mode.blocks_pointer(), Ordering::Release);
        self.arming_until_ms.store(
            now_ms.saturating_add(u64::from(config.arming_grace_ms)),
            Ordering::Release,
        );
        self.esc_hold_start_ms.store(0, Ordering::Release);
        self.esc_hold_duration_ms
            .store(config.esc_hold_ms.max(500), Ordering::Release);
        self.ctrl_down.store(false, Ordering::Release);
        self.alt_down.store(false, Ordering::Release);
        self.unlock_reason.store(0, Ordering::Release);
        self.swallowed_count.store(0, Ordering::Release);
        self.last_wipe_zone.store(0, Ordering::Release);
    }

    fn clear_active(&self) {
        self.active.store(false, Ordering::Release);
        self.esc_hold_start_ms.store(0, Ordering::Release);
        self.ctrl_down.store(false, Ordering::Release);
        self.alt_down.store(false, Ordering::Release);
    }

    fn request_unlock(&self, reason: UnlockReason) {
        self.unlock_reason.store(reason.to_u8(), Ordering::Release);
        self.clear_active();
    }
}

static HOOK_STATE: HookAtomicState = HookAtomicState::new();

#[inline]
fn monotonic_ms() -> u64 {
    unsafe { GetTickCount64() }
}

/// Low-level keyboard hook callback. Must stay trivial, allocation-free, and non-blocking.
unsafe extern "system" fn low_level_keyboard_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if n_code < 0 || !HOOK_STATE.active.load(Ordering::Acquire) {
        return CallNextHookEx(None, n_code, w_param, l_param);
    }

    let msg = w_param.0 as u32;
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

    if !is_down && !is_up {
        return LRESULT(1);
    }

    let kb = &*(l_param.0 as *const KBDLLHOOKSTRUCT);
    let vk = kb.vkCode;
    let now_ms = monotonic_ms();

    // Prevent stuck activation hotkey modifiers: pass through KEYUP during arming grace window.
    // Windows updates async key state AFTER this callback. A previously delivered
    // modifier down still needs its matching up, even after a slow hotkey release.
    if is_up
        && pass_activation_release(
            vk,
            now_ms < HOOK_STATE.arming_until_ms.load(Ordering::Acquire),
            GetAsyncKeyState(vk as i32) < 0,
        )
    {
        if is_ctrl_vk(vk) {
            HOOK_STATE.ctrl_down.store(false, Ordering::Release);
        } else if is_alt_vk(vk) {
            HOOK_STATE.alt_down.store(false, Ordering::Release);
        }
        return CallNextHookEx(None, n_code, w_param, l_param);
    }

    // Track Ctrl / Alt state internally (plus async fallback) for Ctrl+Alt+U unlock chord.
    if is_ctrl_vk(vk) {
        HOOK_STATE.ctrl_down.store(is_down, Ordering::Release);
    } else if is_alt_vk(vk) {
        HOOK_STATE.alt_down.store(is_down, Ordering::Release);
    }

    if is_down && vk == VK_U {
        let ctrl = HOOK_STATE.ctrl_down.load(Ordering::Acquire)
            || (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
        let alt = HOOK_STATE.alt_down.load(Ordering::Acquire)
            || (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
        if ctrl && alt {
            HOOK_STATE.request_unlock(UnlockReason::UnlockChord);
            return LRESULT(1);
        }
    }

    // Handle Hold-Esc unlock without resetting on Windows key auto-repeat.
    if vk == VK_ESCAPE {
        if is_down {
            let existing = HOOK_STATE.esc_hold_start_ms.load(Ordering::Acquire);
            let start = if existing == 0 {
                HOOK_STATE
                    .esc_hold_start_ms
                    .store(now_ms, Ordering::Release);
                now_ms
            } else {
                existing
            };
            let required = u64::from(HOOK_STATE.esc_hold_duration_ms.load(Ordering::Acquire));
            if now_ms.saturating_sub(start) >= required {
                HOOK_STATE.request_unlock(UnlockReason::HoldEsc);
            }
        } else {
            HOOK_STATE.esc_hold_start_ms.store(0, Ordering::Release);
        }
        return LRESULT(1);
    }

    // Emit anonymous spatial ripple counter on keydown (never logs key identity).
    if is_down {
        HOOK_STATE
            .last_wipe_zone
            .store(anonymous_zone(kb.scanCode), Ordering::Release);
        HOOK_STATE.swallowed_count.fetch_add(1, Ordering::AcqRel);
    }

    LRESULT(1)
}

/// Low-level mouse/touchpad hook callback. Allocation-free and non-blocking.
unsafe extern "system" fn low_level_mouse_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if n_code < 0
        || !HOOK_STATE.active.load(Ordering::Acquire)
        || !HOOK_STATE.blocks_pointer.load(Ordering::Acquire)
    {
        return CallNextHookEx(None, n_code, w_param, l_param);
    }

    let msg = w_param.0 as u32;
    let is_click = matches!(
        msg,
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
    );
    if is_click {
        let ms = &*(l_param.0 as *const MSLLHOOKSTRUCT);
        let seed = (ms.pt.x as u32).wrapping_mul(31) ^ (ms.pt.y as u32);
        HOOK_STATE
            .last_wipe_zone
            .store(anonymous_zone(seed), Ordering::Release);
        HOOK_STATE.swallowed_count.fetch_add(1, Ordering::AcqRel);
    }

    LRESULT(1)
}

/// RAII guard ensuring `UnhookWindowsHookEx` is always called when hooks disengage or thread exits.
struct ActiveHooks {
    kb: Option<HHOOK>,
    mouse: Option<HHOOK>,
}

impl ActiveHooks {
    fn new() -> Self {
        Self {
            kb: None,
            mouse: None,
        }
    }

    fn unhook_all(&mut self) {
        unsafe {
            if let Some(h) = self.kb.take() {
                let _ = UnhookWindowsHookEx(h);
            }
            if let Some(h) = self.mouse.take() {
                let _ = UnhookWindowsHookEx(h);
            }
        }
    }

    fn install(&mut self, block_pointer: bool) -> Result<(), String> {
        self.unhook_all();
        unsafe {
            let h_instance = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
            let kb =
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), h_instance, 0)
                    .map_err(|e| format!("Failed to install WH_KEYBOARD_LL: {e:?}"))?;
            self.kb = Some(kb);

            if block_pointer {
                match SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), h_instance, 0) {
                    Ok(mouse) => self.mouse = Some(mouse),
                    Err(e) => {
                        self.unhook_all();
                        return Err(format!("Failed to install WH_MOUSE_LL: {e:?}"));
                    }
                }
            }
        }
        Ok(())
    }
}

impl Drop for ActiveHooks {
    fn drop(&mut self) {
        self.unhook_all();
    }
}

type EngageAck = mpsc::SyncSender<Result<(), String>>;
type EngageAckSlot = Arc<Mutex<Option<(usize, EngageAck)>>>;

pub struct Win32HookBackend {
    thread_id: u32,
    engage_ack: EngageAckSlot,
    join_handle: Option<JoinHandle<()>>,
}

impl Win32HookBackend {
    pub fn new() -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<u32>(1);
        let engage_ack: EngageAckSlot = Arc::new(Mutex::new(None));
        let thread_ack = engage_ack.clone();

        let handle = thread::Builder::new()
            .name("cleanboard-win32-hook".to_string())
            .spawn(move || {
                let tid = unsafe { GetCurrentThreadId() };

                // Force Windows to create this thread's message queue before signaling ready.
                let mut msg = MSG::default();
                unsafe {
                    let _ = PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_NOREMOVE);
                }
                let _ = tx.send(tid);

                let mut hooks = ActiveHooks::new();

                loop {
                    let ret = unsafe { GetMessageW(&mut msg, HWND::default(), 0, 0).0 };
                    if ret <= 0 {
                        break;
                    }

                    match msg.message {
                        WM_APP_ENGAGE => {
                            let mode = LockMode::from_u8(msg.wParam.0 as u8);
                            let res = hooks.install(mode.blocks_pointer());
                            // A delayed install must never acknowledge a newer request.
                            let mut slot = thread_ack.lock().expect("ack poisoned");
                            if slot
                                .as_ref()
                                .is_some_and(|(id, _)| *id == msg.lParam.0 as usize)
                            {
                                let (_, ack) = slot.take().unwrap();
                                if ack.send(res).is_ok() {
                                    continue;
                                }
                            }
                            hooks.unhook_all();
                        }
                        // The caller already disabled callbacks. Do not clear a newer session.
                        WM_APP_DISENGAGE => hooks.unhook_all(),
                        WM_APP_SHUTDOWN => {
                            HOOK_STATE.clear_active();
                            hooks.unhook_all();
                            break;
                        }
                        _ => unsafe {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        },
                    }
                }

                HOOK_STATE.request_unlock(UnlockReason::Shutdown);
            })
            .map_err(|e| format!("Failed to spawn Win32 hook thread: {e}"))?;

        let thread_id = rx
            .recv()
            .map_err(|e| format!("Hook thread failed to report thread ID: {e}"))?;

        Ok(Self {
            thread_id,
            engage_ack,
            join_handle: Some(handle),
        })
    }
}

impl InputHookBackend for Win32HookBackend {
    fn engage(&self, session_id: u64, config: LockConfig) -> Result<(), String> {
        let (ack_tx, ack_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        if let Ok(mut slot) = self.engage_ack.lock() {
            *slot = Some((session_id as usize, ack_tx));
        }

        HOOK_STATE.reset_for_engage(session_id, config, monotonic_ms());
        unsafe {
            if let Err(e) = PostThreadMessageW(
                self.thread_id,
                WM_APP_ENGAGE,
                WPARAM(config.mode.to_u8() as usize),
                LPARAM(session_id as isize),
            ) {
                HOOK_STATE.clear_active();
                return Err(format!("Failed to signal Win32 hook thread: {e:?}"));
            }
        }

        match ack_rx.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(())) => {
                HOOK_STATE.active.store(true, Ordering::Release);
                Ok(())
            }
            Ok(Err(err)) => {
                HOOK_STATE.clear_active();
                Err(err)
            }
            Err(_) => {
                self.disengage();
                Err("Timed out waiting for Windows input hooks to install.".to_string())
            }
        }
    }

    fn disengage(&self) {
        HOOK_STATE.clear_active();
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_APP_DISENGAGE, WPARAM(0), LPARAM(0));
        }
    }

    fn poll(&self) -> HookPollState {
        let session_id = HOOK_STATE.session_id.load(Ordering::Acquire);
        let count = HOOK_STATE.swallowed_count.load(Ordering::Acquire);
        let zone = HOOK_STATE.last_wipe_zone.load(Ordering::Acquire);
        let reason_raw = HOOK_STATE.unlock_reason.load(Ordering::Acquire);
        let esc_start = HOOK_STATE.esc_hold_start_ms.load(Ordering::Acquire);
        let esc_dur = HOOK_STATE
            .esc_hold_duration_ms
            .load(Ordering::Acquire)
            .max(1);

        let (esc_held, esc_progress, hold_completed) = if esc_start != 0 {
            let elapsed = monotonic_ms().saturating_sub(esc_start);
            let progress = (elapsed as f32 / esc_dur as f32).clamp(0.0, 1.0);
            (true, progress, elapsed >= u64::from(esc_dur))
        } else {
            (false, 0.0, false)
        };

        let unlock_requested = if reason_raw != 0 {
            Some(UnlockReason::from_u8(reason_raw))
        } else if hold_completed && HOOK_STATE.active.load(Ordering::Acquire) {
            // Even if Windows key auto-repeat is off/slow, holding Esc completes cleanly here.
            HOOK_STATE.request_unlock(UnlockReason::HoldEsc);
            Some(UnlockReason::HoldEsc)
        } else {
            None
        };

        HookPollState {
            session_id,
            swallowed_count: count,
            last_wipe: if count > 0 {
                Some(WipePulse { seq: count, zone })
            } else {
                None
            },
            esc_progress,
            esc_held,
            unlock_requested,
        }
    }

    fn focus_window_handle(&self, hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                let _ = SetForegroundWindow(HWND(hwnd as *mut core::ffi::c_void));
            }
        }
    }
}

impl Drop for Win32HookBackend {
    fn drop(&mut self) {
        HOOK_STATE.clear_active();
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_APP_SHUTDOWN, WPARAM(0), LPARAM(0));
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_hook_swallows_function_keys_and_cancels_short_escape() {
        HOOK_STATE.reset_for_engage(1, LockConfig::default(), monotonic_ms());
        HOOK_STATE.active.store(true, Ordering::Release);
        let send = |vk, msg| {
            let key = KBDLLHOOKSTRUCT {
                vkCode: vk,
                ..Default::default()
            };
            let result = unsafe {
                low_level_keyboard_proc(0, WPARAM(msg as usize), LPARAM(&key as *const _ as isize))
            };
            assert_eq!(result.0, 1);
        };
        for vk in (0x70..=0x87).chain(0xAD..=0xB7) {
            for msg in [WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP] {
                send(vk, msg);
            }
        }
        send(VK_ESCAPE, WM_KEYDOWN);
        send(VK_ESCAPE, WM_KEYUP);
        assert_eq!(HOOK_STATE.esc_hold_start_ms.load(Ordering::Acquire), 0);
        HOOK_STATE.clear_active();
    }
}
