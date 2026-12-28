pub mod backend;
pub mod state;
pub mod storage;

#[cfg(windows)]
pub mod win32_hook;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use backend::InputHookBackend;
#[cfg(not(windows))]
use state::HookDecision;
use state::{LockConfig, LockPhase, LockSnapshot, LockStateMachine, UnlockReason};

/// High-level thread-safe controller pairing the pure `LockStateMachine` with the platform hook backend.
pub struct LockController {
    epoch: Instant,
    next_session_id: AtomicU64,
    active_session_id: AtomicU64,
    machine: Mutex<LockStateMachine>,
    backend: Arc<dyn InputHookBackend>,
}

impl LockController {
    pub fn with_backend(config: LockConfig, backend: Arc<dyn InputHookBackend>) -> Self {
        Self {
            epoch: Instant::now(),
            next_session_id: AtomicU64::new(1),
            active_session_id: AtomicU64::new(0),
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
        // Serialize backend changes and polling with the matching state transition.
        let mut sm = self.machine.lock().expect("lock poisoned");
        if sm.phase() != LockPhase::Idle {
            return Err("Cleaning mode is already active.".into());
        }
        let session_id = self.next_session_id.fetch_add(1, Ordering::AcqRel);
        self.backend.engage(session_id, config)?;
        self.active_session_id.store(session_id, Ordering::Release);

        let now = self.now_ms();
        sm.start_lock(config, now);
        Ok(sm.snapshot(now))
    }

    pub fn unlock(&self, reason: UnlockReason) -> LockSnapshot {
        let mut sm = self.machine.lock().expect("lock poisoned");
        self.active_session_id.store(0, Ordering::Release);
        self.backend.disengage();
        let now = self.now_ms();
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
            self.active_session_id.store(0, Ordering::Release);
            self.backend.disengage();
        }
        sm.snapshot(now)
    }

    /// Poll hook atomics and advance timers. Called periodically (e.g. every 50ms) while active.
    pub fn tick(&self) -> LockSnapshot {
        let mut sm = self.machine.lock().expect("lock poisoned");
        let now = self.now_ms();
        let polled = self.backend.poll();
        let current_session = self.active_session_id.load(Ordering::Acquire);
        let poll_matches_session = current_session != 0 && polled.session_id == current_session;

        if sm.phase() != LockPhase::Idle {
            if poll_matches_session {
                if let Some(reason) = polled.unlock_requested {
                    self.active_session_id.store(0, Ordering::Release);
                    self.backend.disengage();
                    sm.unlock(reason);
                } else if sm.tick(now).is_some() {
                    // Failsafe timer expired: disengage OS hooks immediately!
                    self.active_session_id.store(0, Ordering::Release);
                    self.backend.disengage();
                }
            } else if sm.tick(now).is_some() {
                self.active_session_id.store(0, Ordering::Release);
                self.backend.disengage();
            }
        }

        let mut snap = sm.snapshot(now);
        if snap.phase != LockPhase::Idle && poll_matches_session {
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

    #[test]
    fn backend_unlock_signal_disengages_and_returns_idle() {
        let mock = Arc::new(MockHookBackend::new());
        let controller = LockController::with_backend(LockConfig::default(), mock.clone());

        controller
            .start_lock(LockConfig {
                mode: LockMode::KeyboardAndPointer,
                arming_grace_ms: 0,
                ..LockConfig::default()
            })
            .expect("engage succeeds");

        mock.simulate_backend_unlock(UnlockReason::HoldEsc);
        let snap = controller.tick();
        assert_eq!(snap.phase, LockPhase::Idle);
        assert_eq!(snap.last_unlock_reason, UnlockReason::HoldEsc);
        assert!(!mock.is_engaged());
    }

    #[test]
    fn duplicate_start_and_config_changes_cannot_replace_active_hooks() {
        let mock = Arc::new(MockHookBackend::new());
        let cfg = LockConfig::default();
        let controller = LockController::with_backend(cfg, mock.clone());
        controller.start_lock(cfg).unwrap();
        mock.simulate_wipe();
        let other = LockConfig {
            mode: LockMode::ScreenClean,
            ..cfg
        };
        assert!(controller.start_lock(other).is_err());
        assert_eq!(controller.update_config(other).mode, cfg.mode);
        assert_eq!(controller.tick().swallowed_count, 1);
        mock.simulate_backend_unlock(UnlockReason::UnlockChord);
        assert_eq!(controller.tick().phase, LockPhase::Idle);
        assert_eq!(controller.start_lock(other).unwrap().mode, other.mode);
        assert!(mock.is_engaged());
    }
}
