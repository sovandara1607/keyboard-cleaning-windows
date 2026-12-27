use crate::state::{LockConfig, UnlockReason, WipePulse};

/// Lightweight telemetry polled from the active input-hook backend without blocking callbacks.
#[derive(Debug, Clone, Copy, Default)]
pub struct HookPollState {
    pub session_id: u64,
    pub swallowed_count: u64,
    pub last_wipe: Option<WipePulse>,
    /// 0.0..=1.0 live progress of holding Esc.
    pub esc_progress: f32,
    /// `true` if Esc is currently held down.
    pub esc_held: bool,
    /// Set by the hook backend if a keyboard unlock condition (HoldEsc / Chord) was satisfied.
    pub unlock_requested: Option<UnlockReason>,
}

/// Platform abstraction over OS input hooks.
/// - On Windows: backed by `win32_hook::Win32HookBackend` (dedicated Win32 thread + LL hooks).
/// - On macOS/Linux & tests: backed by `MockHookBackend` so UI and state logic can run cleanly.
pub trait InputHookBackend: Send + Sync {
    /// Install hooks and enter arming/locked mode for `session_id`.
    /// Must fail cleanly if OS hooks could not be installed.
    fn engage(&self, session_id: u64, config: LockConfig) -> Result<(), String>;

    /// Immediately unhook all low-level hooks and restore normal input.
    fn disengage(&self);

    /// Non-blocking snapshot of lock-free atomic counters from the hook backend.
    fn poll(&self) -> HookPollState;

    /// Best-effort attempt to focus the provided native window handle (mitigates UIPI on Windows).
    fn focus_window_handle(&self, _hwnd: isize) {}
}

/// Non-Windows / test backend that stores engaged state without touching OS hooks.
#[derive(Debug, Default)]
pub struct MockHookBackend {
    engaged: std::sync::atomic::AtomicBool,
    session_id: std::sync::atomic::AtomicU64,
    swallowed: std::sync::atomic::AtomicU64,
    unlock_reason: std::sync::atomic::AtomicU8,
}

impl MockHookBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_engaged(&self) -> bool {
        self.engaged.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn simulate_wipe(&self) {
        if self.is_engaged() {
            self.swallowed
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
    }

    pub fn simulate_backend_unlock(&self, reason: UnlockReason) {
        self.unlock_reason
            .store(reason.to_u8(), std::sync::atomic::Ordering::Release);
        self.engaged
            .store(false, std::sync::atomic::Ordering::Release);
    }
}

impl InputHookBackend for MockHookBackend {
    fn engage(&self, session_id: u64, _config: LockConfig) -> Result<(), String> {
        self.session_id
            .store(session_id, std::sync::atomic::Ordering::Release);
        self.swallowed
            .store(0, std::sync::atomic::Ordering::Release);
        self.unlock_reason
            .store(0, std::sync::atomic::Ordering::Release);
        self.engaged
            .store(true, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    fn disengage(&self) {
        self.engaged
            .store(false, std::sync::atomic::Ordering::Release);
    }

    fn poll(&self) -> HookPollState {
        let count = self.swallowed.load(std::sync::atomic::Ordering::Acquire);
        let reason_raw = self.unlock_reason.load(std::sync::atomic::Ordering::Acquire);
        HookPollState {
            session_id: self.session_id.load(std::sync::atomic::Ordering::Acquire),
            swallowed_count: count,
            last_wipe: if count > 0 {
                Some(WipePulse {
                    seq: count,
                    zone: (count % 16) as u8,
                })
            } else {
                None
            },
            esc_progress: 0.0,
            esc_held: false,
            unlock_requested: if reason_raw != 0 {
                Some(UnlockReason::from_u8(reason_raw))
            } else {
                None
            },
        }
    }
}
