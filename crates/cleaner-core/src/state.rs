use serde::{Deserialize, Serialize};

/// Virtual key constants (Win32 VK_* values) kept portable for cross-platform testing.
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_CONTROL: u32 = 0x11;
pub const VK_LCONTROL: u32 = 0xA2;
pub const VK_RCONTROL: u32 = 0xA3;
pub const VK_MENU: u32 = 0x12; // Alt
pub const VK_LMENU: u32 = 0xA4;
pub const VK_RMENU: u32 = 0xA5;
pub const VK_U: u32 = 0x55;

/// Which peripherals and visual treatment are active during cleaning mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LockMode {
    /// Blocks keyboard only; mouse/touchpad remains usable to click Unlock.
    KeyboardOnly,
    /// Blocks keyboard + mouse/touchpad; unlocks via Hold Esc (3s), Ctrl+Alt+U, or failsafe timer.
    KeyboardAndPointer,
    /// Same blocking as KeyboardAndPointer + solid pitch-black fullscreen dust-check canvas.
    ScreenClean,
}

impl LockMode {
    pub fn blocks_pointer(self) -> bool {
        matches!(self, Self::KeyboardAndPointer | Self::ScreenClean)
    }

    pub fn is_dust_check(self) -> bool {
        matches!(self, Self::ScreenClean)
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Self::KeyboardOnly => 0,
            Self::KeyboardAndPointer => 1,
            Self::ScreenClean => 2,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::KeyboardOnly,
            1 => Self::KeyboardAndPointer,
            _ => Self::ScreenClean,
        }
    }
}

/// Lifecycle phase of the cleaner lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LockPhase {
    Idle,
    /// Brief grace period (~350ms) so activation hotkey KEYUP events pass through without sticking modifiers.
    Arming,
    Locked,
    /// User is actively holding the unlock key (Esc) to exit cleaning mode.
    Unlocking,
}

/// Why a cleaning session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnlockReason {
    None,
    MouseButton,
    HoldEsc,
    UnlockChord,
    FailsafeTimer,
    TrayMenu,
    Shutdown,
}

impl UnlockReason {
    pub fn to_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::MouseButton => 1,
            Self::HoldEsc => 2,
            Self::UnlockChord => 3,
            Self::FailsafeTimer => 4,
            Self::TrayMenu => 5,
            Self::Shutdown => 6,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::MouseButton,
            2 => Self::HoldEsc,
            3 => Self::UnlockChord,
            4 => Self::FailsafeTimer,
            5 => Self::TrayMenu,
            6 => Self::Shutdown,
            _ => Self::None,
        }
    }
}

/// User-configurable lock settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockConfig {
    pub mode: LockMode,
    /// Optional auto-unlock failsafe timer in seconds (`None` = disabled).
    pub auto_unlock_secs: Option<u64>,
    /// Required Esc hold duration in milliseconds to unlock when pointer is locked.
    pub esc_hold_ms: u32,
    /// Arming grace period in milliseconds to allow hotkey release without stuck modifiers.
    pub arming_grace_ms: u32,
    /// Whether to display anonymous wipe ripples on the overlay when stray inputs are blocked.
    pub wipe_ripples_enabled: bool,
}

impl Default for LockConfig {
    fn default() -> Self {
        Self {
            mode: LockMode::KeyboardOnly,
            auto_unlock_secs: Some(120),
            esc_hold_ms: 3000,
            arming_grace_ms: 350,
            wipe_ripples_enabled: true,
        }
    }
}

/// Action returned by the state machine for a low-level hook event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookDecision {
    PassThrough,
    Swallow,
    SwallowAndUnlock(UnlockReason),
}

/// Transient, anonymous wipe signal (never logs or stores actual key identities).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WipePulse {
    pub seq: u64,
    /// Anonymous spatial zone 0..16 for visual ripple feedback.
    pub zone: u8,
}

/// Full immutable snapshot broadcast to the UI and tray.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockSnapshot {
    pub phase: LockPhase,
    pub mode: LockMode,
    pub dust_check: bool,
    pub unlock_progress: f32,
    pub remaining_secs: Option<u64>,
    pub swallowed_count: u64,
    pub last_wipe: Option<WipePulse>,
    pub last_unlock_reason: UnlockReason,
    pub esc_hold_ms: u32,
    pub wipe_ripples_enabled: bool,
    pub is_windows: bool,
}

/// Maps a hardware scan code or coordinate into an anonymous 0..16 grid zone.
/// Deliberately non-reversible so keystroke identity is never transmitted or logged.
pub fn anonymous_zone(raw: u32) -> u8 {
    // Simple deterministic mixing into 16 spatial buckets (4x4 grid).
    let mixed = raw.wrapping_mul(2654435761) >> 28;
    (mixed & 0x0F) as u8
}

pub fn is_ctrl_vk(vk: u32) -> bool {
    matches!(vk, VK_CONTROL | VK_LCONTROL | VK_RCONTROL)
}

pub fn is_alt_vk(vk: u32) -> bool {
    matches!(vk, VK_MENU | VK_LMENU | VK_RMENU)
}

/// Only release activation keys and modifiers already delivered to Windows.
/// In particular, never forward F1-F24, media keys or Esc during arming.
pub fn pass_activation_release(vk: u32, arming: bool, previously_down: bool) -> bool {
    match vk {
        0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5 => arming || previously_down,
        0x4B => arming, // Ctrl+Alt+K
        _ => false,
    }
}

/// Platform-independent state machine modeling CleanBoard's lock lifecycle.
/// Uses monotonic millisecond timestamps (`now_ms`) so it is 100% deterministic in unit tests.
#[derive(Debug, Clone)]
pub struct LockStateMachine {
    phase: LockPhase,
    config: LockConfig,
    dust_check: bool,
    arming_until_ms: u64,
    expires_at_ms: Option<u64>,
    esc_hold_start_ms: Option<u64>,
    ctrl_held: bool,
    alt_held: bool,
    swallowed_count: u64,
    last_wipe: Option<WipePulse>,
    last_unlock_reason: UnlockReason,
}

impl LockStateMachine {
    pub fn new(config: LockConfig) -> Self {
        Self {
            phase: LockPhase::Idle,
            dust_check: config.mode.is_dust_check(),
            config,
            arming_until_ms: 0,
            expires_at_ms: None,
            esc_hold_start_ms: None,
            ctrl_held: false,
            alt_held: false,
            swallowed_count: 0,
            last_wipe: None,
            last_unlock_reason: UnlockReason::None,
        }
    }

    pub fn config(&self) -> LockConfig {
        self.config
    }

    pub fn phase(&self) -> LockPhase {
        self.phase
    }

    pub fn update_config(&mut self, config: LockConfig) {
        if self.phase == LockPhase::Idle {
            self.config = config;
            self.dust_check = config.mode.is_dust_check();
        }
    }

    pub fn set_dust_check(&mut self, enabled: bool) {
        self.dust_check = enabled;
    }

    /// Enter Arming -> Locked state using the given config at timestamp `now_ms`.
    pub fn start_lock(&mut self, config: LockConfig, now_ms: u64) {
        self.config = config;
        self.dust_check = config.mode.is_dust_check();
        self.arming_until_ms = now_ms.saturating_add(u64::from(config.arming_grace_ms));
        self.expires_at_ms = config
            .auto_unlock_secs
            .filter(|&s| s > 0)
            .map(|s| self.arming_until_ms.saturating_add(s.saturating_mul(1000)));
        self.esc_hold_start_ms = None;
        self.ctrl_held = false;
        self.alt_held = false;
        self.swallowed_count = 0;
        self.last_wipe = None;
        self.last_unlock_reason = UnlockReason::None;
        self.phase = if config.arming_grace_ms == 0 {
            LockPhase::Locked
        } else {
            LockPhase::Arming
        };
    }

    /// Extend the active auto-unlock timer by `extra_secs`.
    pub fn extend_timer(&mut self, extra_secs: u64, now_ms: u64) {
        if self.phase == LockPhase::Idle {
            return;
        }
        let base = self.expires_at_ms.unwrap_or(now_ms).max(now_ms);
        self.expires_at_ms = Some(base.saturating_add(extra_secs.saturating_mul(1000)));
    }

    /// Immediately return to Idle and record the unlock reason.
    pub fn unlock(&mut self, reason: UnlockReason) {
        self.phase = LockPhase::Idle;
        self.arming_until_ms = 0;
        self.expires_at_ms = None;
        self.esc_hold_start_ms = None;
        self.ctrl_held = false;
        self.alt_held = false;
        self.last_unlock_reason = reason;
    }

    /// Advance timers (arming completion, Esc hold progress, failsafe expiration).
    /// Returns `Some(UnlockReason)` if a timer triggered an automatic unlock.
    pub fn tick(&mut self, now_ms: u64) -> Option<UnlockReason> {
        if self.phase == LockPhase::Idle {
            return None;
        }

        if self.phase == LockPhase::Arming && now_ms >= self.arming_until_ms {
            self.phase = LockPhase::Locked;
        }

        if let Some(expires_at) = self.expires_at_ms {
            if now_ms >= expires_at {
                self.unlock(UnlockReason::FailsafeTimer);
                return Some(UnlockReason::FailsafeTimer);
            }
        }

        if let Some(start_ms) = self.esc_hold_start_ms {
            let elapsed = now_ms.saturating_sub(start_ms);
            if elapsed >= u64::from(self.config.esc_hold_ms) {
                self.unlock(UnlockReason::HoldEsc);
                return Some(UnlockReason::HoldEsc);
            }
            self.phase = LockPhase::Unlocking;
        }

        None
    }

    /// Process a keyboard event while locked.
    pub fn handle_key_event(
        &mut self,
        vk_code: u32,
        scan_code: u32,
        is_down: bool,
        now_ms: u64,
    ) -> HookDecision {
        if self.phase == LockPhase::Idle {
            return HookDecision::PassThrough;
        }

        // Advance Arming -> Locked if grace window elapsed.
        if self.phase == LockPhase::Arming && now_ms >= self.arming_until_ms {
            self.phase = LockPhase::Locked;
        }

        // During Arming, let KEYUP events pass through so activation hotkey modifiers never stick.
        if !is_down && pass_activation_release(vk_code, now_ms < self.arming_until_ms, false) {
            if is_ctrl_vk(vk_code) {
                self.ctrl_held = false;
            }
            if is_alt_vk(vk_code) {
                self.alt_held = false;
            }
            return HookDecision::PassThrough;
        }

        // Track Ctrl / Alt state for emergency unlock chord (Ctrl + Alt + U).
        if is_ctrl_vk(vk_code) {
            self.ctrl_held = is_down;
        } else if is_alt_vk(vk_code) {
            self.alt_held = is_down;
        }

        // Check emergency unlock chord: Ctrl + Alt + U on keydown.
        if is_down && vk_code == VK_U && self.ctrl_held && self.alt_held {
            self.unlock(UnlockReason::UnlockChord);
            return HookDecision::SwallowAndUnlock(UnlockReason::UnlockChord);
        }

        // Check hold-to-unlock on Esc (robust against OS key auto-repeat).
        if vk_code == VK_ESCAPE {
            if is_down {
                let start_ms = *self.esc_hold_start_ms.get_or_insert(now_ms);
                let elapsed = now_ms.saturating_sub(start_ms);
                if elapsed >= u64::from(self.config.esc_hold_ms) {
                    self.unlock(UnlockReason::HoldEsc);
                    return HookDecision::SwallowAndUnlock(UnlockReason::HoldEsc);
                }
                self.phase = LockPhase::Unlocking;
                return HookDecision::Swallow;
            } else {
                self.esc_hold_start_ms = None;
                if self.phase == LockPhase::Unlocking {
                    self.phase = if now_ms < self.arming_until_ms {
                        LockPhase::Arming
                    } else {
                        LockPhase::Locked
                    };
                }
                return HookDecision::Swallow;
            }
        }

        // Record anonymous wipe feedback on keydown only.
        if is_down {
            self.record_wipe(scan_code);
        }

        HookDecision::Swallow
    }

    /// Process a mouse/touchpad event while locked.
    pub fn handle_pointer_event(&mut self, is_click: bool, zone_seed: u32) -> HookDecision {
        if self.phase == LockPhase::Idle || !self.config.mode.blocks_pointer() {
            return HookDecision::PassThrough;
        }
        if is_click {
            self.record_wipe(zone_seed);
        }
        HookDecision::Swallow
    }

    fn record_wipe(&mut self, raw_seed: u32) {
        self.swallowed_count = self.swallowed_count.saturating_add(1);
        self.last_wipe = Some(WipePulse {
            seq: self.swallowed_count,
            zone: anonymous_zone(raw_seed),
        });
    }

    /// Produce an immutable UI snapshot at `now_ms`.
    pub fn snapshot(&self, now_ms: u64) -> LockSnapshot {
        let unlock_progress = match self.esc_hold_start_ms {
            Some(start) if self.config.esc_hold_ms > 0 => {
                let elapsed = now_ms.saturating_sub(start) as f32;
                (elapsed / self.config.esc_hold_ms as f32).clamp(0.0, 1.0)
            }
            _ => 0.0,
        };

        let remaining_secs = self.expires_at_ms.map(|exp| {
            let rem_ms = exp.saturating_sub(now_ms.max(self.arming_until_ms));
            rem_ms.div_ceil(1000)
        });

        LockSnapshot {
            phase: self.phase,
            mode: self.config.mode,
            dust_check: self.dust_check,
            unlock_progress,
            remaining_secs,
            swallowed_count: self.swallowed_count,
            last_wipe: self.last_wipe,
            last_unlock_reason: self.last_unlock_reason,
            esc_hold_ms: self.config.esc_hold_ms,
            wipe_ripples_enabled: self.config.wipe_ripples_enabled,
            is_windows: cfg!(windows),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_and_media_keys_never_pass_through_while_cleaning() {
        for mode in [
            LockMode::KeyboardOnly,
            LockMode::KeyboardAndPointer,
            LockMode::ScreenClean,
        ] {
            let mut sm = LockStateMachine::new(LockConfig::default());
            sm.start_lock(
                LockConfig {
                    mode,
                    ..LockConfig::default()
                },
                0,
            );
            for now in [20, 500] {
                for vk in (0x70..=0x87).chain(0xAD..=0xB7) {
                    for down in [true, true, false] {
                        assert_eq!(sm.handle_key_event(vk, 0, down, now), HookDecision::Swallow);
                    }
                    assert!(!pass_activation_release(vk, true, true));
                }
            }
            sm.unlock(UnlockReason::MouseButton);
            assert_eq!(
                sm.handle_key_event(0x70, 0, true, 600),
                HookDecision::PassThrough
            );
        }
        for vk in [0x10, VK_LCONTROL, VK_RMENU, 0x5B, 0x5C] {
            assert!(pass_activation_release(vk, false, true));
            assert!(!pass_activation_release(vk, false, false));
        }
    }

    #[test]
    fn quick_escape_during_arming_cancels_hold_and_preserves_grace() {
        let mut sm = LockStateMachine::new(LockConfig::default());
        sm.start_lock(LockConfig::default(), 0);
        assert_eq!(sm.snapshot(0).remaining_secs, Some(120));
        sm.handle_key_event(VK_ESCAPE, 1, true, 10);
        assert_eq!(
            sm.handle_key_event(VK_CONTROL, 0, false, 20),
            HookDecision::PassThrough
        );
        sm.handle_key_event(VK_ESCAPE, 1, false, 30);
        assert_eq!(sm.phase(), LockPhase::Arming);
        assert_eq!(sm.tick(4000), None);
        assert_eq!(sm.phase(), LockPhase::Locked);
    }

    #[test]
    fn arming_passes_through_modifier_keyups_to_prevent_stuck_keys() {
        let mut sm = LockStateMachine::new(LockConfig::default());
        sm.start_lock(
            LockConfig {
                arming_grace_ms: 350,
                ..LockConfig::default()
            },
            1000,
        );
        assert_eq!(sm.phase(), LockPhase::Arming);

        // Releasing Ctrl+Alt+K during arming must pass through.
        assert_eq!(
            sm.handle_key_event(VK_LCONTROL, 29, false, 1050),
            HookDecision::PassThrough
        );
        assert_eq!(
            sm.handle_key_event(VK_LMENU, 56, false, 1080),
            HookDecision::PassThrough
        );

        // New keydowns during arming are still swallowed safely.
        assert_eq!(
            sm.handle_key_event(0x41, 30, true, 1100),
            HookDecision::Swallow
        );

        // Once grace window finishes, phase transitions to Locked and keyups are swallowed too.
        assert_eq!(sm.tick(1350), None);
        assert_eq!(sm.phase(), LockPhase::Locked);
        assert_eq!(
            sm.handle_key_event(0x41, 30, false, 1360),
            HookDecision::Swallow
        );
    }

    #[test]
    fn hold_esc_handles_auto_repeat_and_unlocks_at_duration() {
        let mut sm = LockStateMachine::new(LockConfig::default());
        sm.start_lock(
            LockConfig {
                mode: LockMode::KeyboardAndPointer,
                arming_grace_ms: 0,
                esc_hold_ms: 3000,
                ..LockConfig::default()
            },
            10_000,
        );

        // First Esc press starts hold timer.
        assert_eq!(
            sm.handle_key_event(VK_ESCAPE, 1, true, 10_500),
            HookDecision::Swallow
        );
        assert_eq!(sm.phase(), LockPhase::Unlocking);

        // OS key auto-repeat must NOT reset hold start.
        assert_eq!(
            sm.handle_key_event(VK_ESCAPE, 1, true, 12_000),
            HookDecision::Swallow
        );
        let snap = sm.snapshot(12_000);
        assert!((snap.unlock_progress - 0.5).abs() < 0.01);

        // Tick at 3000ms unlocks even without another key event.
        assert_eq!(sm.tick(13_500), Some(UnlockReason::HoldEsc));
        assert_eq!(sm.phase(), LockPhase::Idle);
        assert_eq!(
            sm.snapshot(13_500).last_unlock_reason,
            UnlockReason::HoldEsc
        );
    }

    #[test]
    fn releasing_esc_early_resets_unlock_progress() {
        let mut sm = LockStateMachine::new(LockConfig::default());
        sm.start_lock(
            LockConfig {
                mode: LockMode::KeyboardAndPointer,
                arming_grace_ms: 0,
                esc_hold_ms: 3000,
                ..LockConfig::default()
            },
            0,
        );

        sm.handle_key_event(VK_ESCAPE, 1, true, 100);
        assert_eq!(sm.phase(), LockPhase::Unlocking);
        sm.handle_key_event(VK_ESCAPE, 1, false, 1500);
        assert_eq!(sm.phase(), LockPhase::Locked);
        assert_eq!(sm.snapshot(1600).unlock_progress, 0.0);
    }

    #[test]
    fn ctrl_alt_u_chord_unlocks_immediately() {
        let mut sm = LockStateMachine::new(LockConfig::default());
        sm.start_lock(
            LockConfig {
                mode: LockMode::ScreenClean,
                arming_grace_ms: 0,
                ..LockConfig::default()
            },
            0,
        );

        assert_eq!(
            sm.handle_key_event(VK_LCONTROL, 29, true, 10),
            HookDecision::Swallow
        );
        assert_eq!(
            sm.handle_key_event(VK_LMENU, 56, true, 20),
            HookDecision::Swallow
        );
        assert_eq!(
            sm.handle_key_event(VK_U, 22, true, 30),
            HookDecision::SwallowAndUnlock(UnlockReason::UnlockChord)
        );
        assert_eq!(sm.phase(), LockPhase::Idle);
    }

    #[test]
    fn failsafe_timer_unlocks_and_supports_extension() {
        let mut sm = LockStateMachine::new(LockConfig::default());
        sm.start_lock(
            LockConfig {
                auto_unlock_secs: Some(60),
                arming_grace_ms: 0,
                ..LockConfig::default()
            },
            1000,
        );
        assert_eq!(sm.snapshot(1000).remaining_secs, Some(60));
        assert_eq!(sm.tick(60_999), None);

        // Extend by 30 seconds before expiration.
        sm.extend_timer(30, 60_999);
        assert_eq!(sm.tick(61_500), None);
        assert_eq!(sm.tick(91_000), Some(UnlockReason::FailsafeTimer));
        assert_eq!(sm.phase(), LockPhase::Idle);
    }

    #[test]
    fn keyboard_only_allows_pointer_events() {
        let mut sm = LockStateMachine::new(LockConfig::default());
        sm.start_lock(
            LockConfig {
                mode: LockMode::KeyboardOnly,
                arming_grace_ms: 0,
                ..LockConfig::default()
            },
            0,
        );
        assert_eq!(sm.handle_pointer_event(true, 42), HookDecision::PassThrough);

        sm.start_lock(
            LockConfig {
                mode: LockMode::KeyboardAndPointer,
                arming_grace_ms: 0,
                ..LockConfig::default()
            },
            0,
        );
        assert_eq!(sm.handle_pointer_event(true, 42), HookDecision::Swallow);
        assert_eq!(sm.snapshot(10).swallowed_count, 1);
    }
}
