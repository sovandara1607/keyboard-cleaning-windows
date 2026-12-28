import { useEffect, useMemo, useState } from "react";
import {
  extendTimer,
  getSnapshot,
  onStateUpdate,
  overlayReady,
  simulateKeyEvent,
  toggleDustCheck,
  unlock,
} from "../tauri-bridge";
import { DEFAULT_SNAPSHOT, type LockSnapshot } from "../types";
import { LockIcon } from "./Icons";
import { WipeRippleCanvas } from "./WipeRippleCanvas";

function mapBrowserKeyToVk(e: KeyboardEvent): number {
  if (e.key === "Escape") return 0x1b;
  if (e.key === "Control") return 0x11;
  if (e.key === "Alt") return 0x12;
  if (e.key === "u" || e.key === "U") return 0x55;
  return e.keyCode || 0x20;
}

function formatCountdown(secs: number): string {
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

export function CleaningOverlay() {
  const isPrimary = useMemo(() => {
    const params = new URLSearchParams(window.location.search);
    return params.get("primary") !== "0";
  }, []);

  const [snapshot, setSnapshot] = useState<LockSnapshot>(DEFAULT_SNAPSHOT);
  const [dimHud, setDimHud] = useState(false);
  const [autoDimmed, setAutoDimmed] = useState(false);

  // In full Screen Clean mode (pointer locked), gently auto-dim the dialog after 2.5s
  // so users can inspect the entire black display for dust; brighten immediately when holding Esc.
  useEffect(() => {
    if (snapshot.mode !== "screenClean" || !snapshot.dustCheck) {
      setAutoDimmed(false);
      return;
    }
    if (snapshot.unlockProgress > 0 || snapshot.phase === "arming") {
      setAutoDimmed(false);
      return;
    }
    const timer = window.setTimeout(() => setAutoDimmed(true), 2500);
    return () => window.clearTimeout(timer);
  }, [snapshot.mode, snapshot.dustCheck, snapshot.unlockProgress, snapshot.phase]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    void onStateUpdate((snap) => {
      if (active) setSnapshot(snap);
    }).then(async (fn) => {
      if (!active) return fn();
      unlisten = fn;
      const snap = await getSnapshot();
      if (!active) return;
      setSnapshot(snap);
      await overlayReady();
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  // On non-Windows (macOS dev preview), forward overlay keystrokes to the Rust state machine
  // so Hold-Esc (3s), Ctrl+Alt+U, and Wipe Ripples can be tested interactively without Win32 hooks.
  useEffect(() => {
    if (snapshot.phase === "idle") return;

    const handleKey = (isDown: boolean) => (e: KeyboardEvent) => {
      e.preventDefault();
      if (snapshot.isWindows || !isPrimary) return;
      const vk = mapBrowserKeyToVk(e);
      const scanSeed =
        e.code.split("").reduce((acc, ch) => acc * 31 + ch.charCodeAt(0), 7) >>> 0;
      void simulateKeyEvent(vk, scanSeed, isDown);
    };

    const onDown = handleKey(true);
    const onUp = handleKey(false);
    window.addEventListener("keydown", onDown);
    window.addEventListener("keyup", onUp);
    return () => {
      window.removeEventListener("keydown", onDown);
      window.removeEventListener("keyup", onUp);
    };
  }, [isPrimary, snapshot.isWindows, snapshot.phase]);

  const blocksPointer =
    snapshot.mode === "keyboardAndPointer" || snapshot.mode === "screenClean";
  const holdSecs = (snapshot.escHoldMs / 1000).toFixed(0);
  const progressPct = Math.round(snapshot.unlockProgress * 100);

  const isDimmed = dimHud || autoDimmed;

  if (snapshot.phase === "idle") return null;

  return (
    <div
      onContextMenu={(event) => event.preventDefault()}
      className={`overlay-scrim ${snapshot.dustCheck ? "dust-check" : ""} ${
        isDimmed ? (blocksPointer ? "dim-hud auto-dim" : "dim-hud") : ""
      }`}
    >
      <WipeRippleCanvas
        enabled={snapshot.wipeRipplesEnabled}
        dustCheck={snapshot.dustCheck}
        lastWipe={snapshot.lastWipe}
      />

      {!isPrimary ? (
        <div hidden={snapshot.dustCheck} className="win-secondary-banner">
          Cleaning mode active — controls on primary display
        </div>
      ) : (
        <section
          className="win-dialog"
          role="dialog"
          aria-modal="true"
          aria-labelledby="cleanboard-overlay-title"
        >
          <div className="win-dialog-body">
            <div className="win-dialog-header">
              <LockIcon size={18} />
              <h1 id="cleanboard-overlay-title" className="win-dialog-title">
                {snapshot.phase === "arming"
                  ? "Arming cleaning lock…"
                  : blocksPointer
                    ? "Keyboard and pointer locked"
                    : "Keyboard locked"}
              </h1>
            </div>

            <p className="win-dialog-desc">
              {blocksPointer
                ? "You can wipe keys, touchpad, and screen freely. Use either shortcut below when finished."
                : "You can wipe your keyboard freely. Your mouse remains active to unlock anytime."}
            </p>

            {blocksPointer && (
              <div className="win-hold-block">
                <div className="win-hold-row">
                  <span className="win-hold-keys">
                    Hold <kbd className="win-kbd">Esc</kbd> for {holdSecs}s
                  </span>
                  <span className="win-hold-keys">
                    or <kbd className="win-kbd">Ctrl</kbd>+<kbd className="win-kbd">Alt</kbd>+
                    <kbd className="win-kbd">U</kbd>
                  </span>
                </div>
                <div
                  className="win-progress-track"
                  role="progressbar"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={progressPct}
                  aria-label="Esc hold unlock progress"
                >
                  <div
                    className="win-progress-fill"
                    style={{ width: `${progressPct}%` }}
                  />
                </div>
              </div>
            )}

            <div className="win-dialog-meta">
              <span>
                {snapshot.swallowedCount}{" "}
                {snapshot.swallowedCount === 1 ? "input blocked" : "inputs blocked"}
              </span>
              {snapshot.remainingSecs !== null && (
                <span>Auto-unlocks in {formatCountdown(snapshot.remainingSecs)}</span>
              )}
            </div>

            <p className="win-dialog-note">
              Windows reserves Ctrl+Alt+Del and Win+L. Closing CleanBoard restores input immediately.
            </p>
          </div>

          {!blocksPointer && (
            <div className="win-dialog-footer">
              <button
                type="button"
                className="win-btn"
                onClick={() => { setDimHud(false); void toggleDustCheck(!snapshot.dustCheck); }}
              >
                {snapshot.dustCheck ? "Exit blackout" : "Blackout screen"}
              </button>
              {snapshot.dustCheck && (
                <button
                  type="button"
                  className="win-btn"
                  onClick={() => setDimHud((v) => !v)}
                >
                  {dimHud ? "Brighten" : "Dim"}
                </button>
              )}
              {snapshot.remainingSecs !== null && (
                <button
                  type="button"
                  className="win-btn"
                  onClick={() => void extendTimer(30)}
                >
                  +30s
                </button>
              )}
              <button
                type="button"
                className="win-btn win-btn-accent"
                onClick={() => void unlock("mouseButton")}
              >
                Unlock keyboard
              </button>
            </div>
          )}
        </section>
      )}
    </div>
  );
}
