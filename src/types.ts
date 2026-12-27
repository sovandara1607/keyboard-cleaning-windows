export type LockMode = "keyboardOnly" | "keyboardAndPointer" | "screenClean";

export type LockPhase = "idle" | "arming" | "locked" | "unlocking";

export type UnlockReason =
  | "none"
  | "mouseButton"
  | "holdEsc"
  | "unlockChord"
  | "failsafeTimer"
  | "trayMenu"
  | "shutdown";

export interface LockConfig {
  mode: LockMode;
  autoUnlockSecs: number | null;
  escHoldMs: number;
  armingGraceMs: number;
  wipeRipplesEnabled: boolean;
}

export interface WipePulse {
  seq: number;
  zone: number;
}

export interface LockSnapshot {
  phase: LockPhase;
  mode: LockMode;
  dustCheck: boolean;
  unlockProgress: number;
  remainingSecs: number | null;
  swallowedCount: number;
  lastWipe: WipePulse | null;
  lastUnlockReason: UnlockReason;
  escHoldMs: number;
  wipeRipplesEnabled: boolean;
  isWindows: boolean;
}

export const DEFAULT_CONFIG: LockConfig = {
  mode: "keyboardOnly",
  autoUnlockSecs: 120,
  escHoldMs: 3000,
  armingGraceMs: 350,
  wipeRipplesEnabled: true,
};

export const DEFAULT_SNAPSHOT: LockSnapshot = {
  phase: "idle",
  mode: "keyboardOnly",
  dustCheck: false,
  unlockProgress: 0,
  remainingSecs: 120,
  swallowedCount: 0,
  lastWipe: null,
  lastUnlockReason: "none",
  escHoldMs: 3000,
  wipeRipplesEnabled: true,
  isWindows: false,
};
