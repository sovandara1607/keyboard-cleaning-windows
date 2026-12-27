pub mod backend;
pub mod state;
pub mod storage;

#[cfg(windows)]
pub mod win32_hook;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use backend::InputHookBackend;
#[cfg(not(windows))]
use state::HookDecision;
use state::{LockConfig, LockPhase, LockSnapshot, LockStateMachine, UnlockReason};

/// High-level thread-safe controller pairing the pure `LockStateMachine` with the platform hook backend.
pub struct LockController {
    epoch: Instant,
    machine: Mutex<LockStateMachine>,
    backend: Arc<dyn InputHookBackend>,
}

impl LockController {
    pub fn with_backend(config: LockConfig, backend: Arc<dyn InputHookBackend>) -> Self {
        Self {
            epoch: Instant::now(),
            machine: Mutex::new(LockStateMachine::new(config)),
            backend,
        }
    }

    /// Create the default controller for the current operating system.
    pub fn new_default(config: LockConfig) -> Result<Self, String> {
        #[cfg(windows)]
        let backend: Arc<dyn InputHookBackend> = Arc::new(win32_hook::Win32HookBackend::new()?);

        #[cfg(not(windows))]
        let backend: Arc<dyn InputHookBackend> = Arc::new(backend::MockHookBackend::new());

        Ok(Self::with_backend(config, backend))
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    pub fn config(&self) -> LockConfig {
        self.machine.lock().expect("lock poisoned").config()
    }

    pub fn update_config(&self, config: LockConfig) -> LockSnapshot {
        let now = self.now_ms();
        let mut sm = self.machine.lock().expect("lock poisoned");
        sm.update_config(config);
        sm.snapshot(now)
    }

    pub fn start_lock(&self, config: LockConfig) -> Result<LockSnapshot, String> {
        let now = self.now_ms();
        self.backend.engage(config)?;
        let mut sm = self.machine.lock().expect("lock poisoned");
        sm.start_lock(config, now);
        Ok(sm.snapshot(now))
    }

    pub fn unlock(&self, reason: UnlockReason) -> LockSnapshot {
        self.backend.disengage();
        let now = self.now_ms();
        let mut sm = self.machine.lock().expect("lock poisoned");
        sm.unlock(reason);
        sm.snapshot(now)
    }

    pub fn toggle_dust_check(&self, enabled: bool) -> LockSnapshot {
        let now = self.now_ms();
        let mut sm = self.machine.lock().expect("lock poisoned");
        sm.set_dust_check(enabled);
        sm.snapshot(now)
    }

    pub fn extend_timer(&self, extra_secs: u64) -> LockSnapshot {
        let now = self.now_ms();
        let mut sm = self.machine.lock().expect("lock poisoned");
        sm.extend_timer(extra_secs, now);
        sm.snapshot(now)
    }

    /// Best-effort native window focus (mitigates UIPI when locking on Windows).
    pub fn focus_window_handle(&self, hwnd: isize) {
        self.backend.focus_window_handle(hwnd);
    }

    /// Non-Windows preview helper so macOS dev runs can exercise Hold-Esc, Ctrl+Alt+U, and wipe ripples.
    #[cfg(not(windows))]
    pub fn simulate_key_event(&self, vk_code: u32, scan_code: u32, is_down: bool) -> LockSnapshot {
        let now = self.now_ms();
        let mut sm = self.machine.lock().expect("lock poisoned");
        let decision = sm.handle_key_event(vk_code, scan_code, is_down, now);
        if matches!(decision, HookDecision::SwallowAndUnlock(_)) {
            self.backend.disengage();
        }
        sm.snapshot(now)
    }

    /// Poll hook atomics and advance timers. Called periodically (e.g. every 50ms) while active.
    pub fn tick(&self) -> LockSnapshot {
        let now = self.now_ms();
        let polled = self.backend.poll();
        let mut sm = self.machine.lock().expect("lock poisoned");

        if sm.phase() != LockPhase::Idle {
            if let Some(reason) = polled.unlock_requested {
                self.backend.disengage();
                sm.unlock(reason);
            } else if sm.tick(now).is_some() {
                // Failsafe timer expired: disengage OS hooks immediately!
                self.backend.disengage();
            }
        }

        let mut snap = sm.snapshot(now);
        if snap.phase != LockPhase::Idle {
            snap.swallowed_count = snap.swallowed_count.max(polled.swallowed_count);
            if polled.last_wipe.is_some() {
                snap.last_wipe = polled.last_wipe;
            }
            if polled.esc_held {
                snap.phase = LockPhase::Unlocking;
                snap.unlock_progress = polled.esc_progress;
            }
        }
        snap
    }

    pub fn snapshot(&self) -> LockSnapshot {
        self.tick()
    }
}

impl Drop for LockController {
    fn drop(&mut self) {
        self.backend.disengage();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MockHookBackend;
    use crate::state::LockMode;

    #[test]
    fn controller_engages_and_disengages_backend() {
        let mock = Arc::new(MockHookBackend::new());
        let controller = LockController::with_backend(LockConfig::default(), mock.clone());

        let snap = controller
            .start_lock(LockConfig {
                mode: LockMode::KeyboardAndPointer,
                arming_grace_ms: 0,
                ..LockConfig::default()
            })
            .expect("engage succeeds");
        assert!(mock.is_engaged());
        assert_eq!(snap.phase, LockPhase::Locked);

        mock.simulate_wipe();
        let snap2 = controller.tick();
        assert_eq!(snap2.swallowed_count, 1);

        let snap3 = controller.unlock(UnlockReason::MouseButton);
        assert!(!mock.is_engaged());
        assert_eq!(snap3.phase, LockPhase::Idle);
        assert_eq!(snap3.last_unlock_reason, UnlockReason::MouseButton);
    }
}
