import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  DEFAULT_CONFIG,
  DEFAULT_SNAPSHOT,
  type LockConfig,
  type LockSnapshot,
  type UnlockReason,
} from "./types";

const STATE_EVENT = "cleanboard://state";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

// Local browser-preview fallback state (for `pnpm dev` outside Tauri).
let previewConfig: LockConfig = { ...DEFAULT_CONFIG };
let previewSnapshot: LockSnapshot = { ...DEFAULT_SNAPSHOT };
const previewListeners = new Set<(snap: LockSnapshot) => void>();

function notifyPreview() {
  const copy = { ...previewSnapshot };
  for (const fn of previewListeners) fn(copy);
}

export async function getConfig(): Promise<LockConfig> {
  if (!isTauriRuntime()) return { ...previewConfig };
  return invoke<LockConfig>("get_config");
}

export async function updateConfig(config: LockConfig): Promise<LockSnapshot> {
  if (!isTauriRuntime()) {
    previewConfig = { ...config };
    previewSnapshot = {
      ...previewSnapshot,
      mode: config.mode,
      dustCheck: config.mode === "screenClean",
      remainingSecs: config.autoUnlockSecs,
      escHoldMs: config.escHoldMs,
      wipeRipplesEnabled: config.wipeRipplesEnabled,
    };
    notifyPreview();
    return { ...previewSnapshot };
  }
  return invoke<LockSnapshot>("update_config", { config });
}

export async function getSnapshot(): Promise<LockSnapshot> {
  if (!isTauriRuntime()) return { ...previewSnapshot };
  return invoke<LockSnapshot>("get_snapshot");
}

export async function startLock(config?: LockConfig): Promise<LockSnapshot> {
  if (!isTauriRuntime()) {
    if (config) previewConfig = { ...config };
    previewSnapshot = {
      ...previewSnapshot,
      phase: "locked",
      mode: previewConfig.mode,
      dustCheck: previewConfig.mode === "screenClean",
      remainingSecs: previewConfig.autoUnlockSecs,
      swallowedCount: 0,
      lastWipe: null,
      unlockProgress: 0,
    };
    notifyPreview();
    return { ...previewSnapshot };
  }
  return invoke<LockSnapshot>("start_lock", { config: config ?? null });
}

export async function unlock(reason: UnlockReason = "mouseButton"): Promise<LockSnapshot> {
  if (!isTauriRuntime()) {
    previewSnapshot = {
      ...previewSnapshot,
      phase: "idle",
      unlockProgress: 0,
      lastUnlockReason: reason,
    };
    notifyPreview();
    return { ...previewSnapshot };
  }
  return invoke<LockSnapshot>("unlock", { reason });
}

export async function toggleDustCheck(enabled: boolean): Promise<LockSnapshot> {
  if (!isTauriRuntime()) {
    previewSnapshot = { ...previewSnapshot, dustCheck: enabled };
    notifyPreview();
    return { ...previewSnapshot };
  }
  return invoke<LockSnapshot>("toggle_dust_check", { enabled });
}

export async function extendTimer(extraSecs: number): Promise<LockSnapshot> {
  if (!isTauriRuntime()) {
    previewSnapshot = {
      ...previewSnapshot,
      remainingSecs: (previewSnapshot.remainingSecs ?? 0) + extraSecs,
    };
    notifyPreview();
    return { ...previewSnapshot };
  }
  return invoke<LockSnapshot>("extend_timer", { extraSecs });
}

export async function simulateKeyEvent(
  vkCode: number,
  scanCode: number,
  isDown: boolean
): Promise<LockSnapshot> {
  if (!isTauriRuntime()) {
    if (isDown) {
      const nextCount = previewSnapshot.swallowedCount + 1;
      previewSnapshot = {
        ...previewSnapshot,
        swallowedCount: nextCount,
        lastWipe: { seq: nextCount, zone: scanCode % 16 },
      };
      notifyPreview();
    }
    return { ...previewSnapshot };
  }
  return invoke<LockSnapshot>("simulate_key_event", {
    vkCode,
    scanCode,
    isDown,
  });
}

export async function onStateUpdate(
  handler: (snapshot: LockSnapshot) => void
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    previewListeners.add(handler);
    return () => {
      previewListeners.delete(handler);
    };
  }
  return listen<LockSnapshot>(STATE_EVENT, (event) => {
    handler(event.payload);
  });
}

export async function overlayReady(): Promise<void> {
  if (isTauriRuntime()) await invoke("overlay_ready");
}

export async function onLockError(handler: (error: string) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return () => {};
  return listen<string>("cleanboard://error", (event) => handler(event.payload));
}
