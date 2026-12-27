import { useEffect, useMemo, useState } from "react";
import {
  extendTimer,
  getSnapshot,
  onStateUpdate,
  simulateKeyEvent,
  toggleDustCheck,
  unlock,
} from "../tauri-bridge";
import { DEFAULT_SNAPSHOT, type LockSnapshot } from "../types";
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

  useEffect(() => {
    let active = true;
    void getSnapshot().then((snap) => {
      if (active) setSnapshot(snap);
    });

    let unlisten: (() => void) | undefined;
    void onStateUpdate((snap) => {
      if (active) setSnapshot(snap);
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  // On non-Windows (macOS dev preview), forward overlay keystrokes to the Rust state machine
  // so Hold-Esc (3s), Ctrl+Alt+U, and Wipe Ripples can be tested interactively without Win32 hooks.
  useEffect(() => {
    if (!isPrimary || snapshot.isWindows) return;

    const handleKey = (isDown: boolean) => (e: KeyboardEvent) => {
      e.preventDefault();
      const vk = mapBrowserKeyToVk(e);
      const scanSeed = e.code.split("").reduce((acc, ch) => acc * 31 + ch.charCodeAt(0), 7) >>> 0;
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
  }, [isPrimary, snapshot.isWindows]);

  const blocksPointer =
    snapshot.mode === "keyboardAndPointer" || snapshot.mode === "screenClean";
  const ringRadius = 46;
  const ringCircumference = 2 * Math.PI * ringRadius;
  const dashOffset = ringCircumference * (1 - snapshot.unlockProgress);
  const holdSecs = (snapshot.escHoldMs / 1000).toFixed(0);

  return (
    <div
      className={`overlay-root ${snapshot.dustCheck ? "dust-check" : ""} ${
        dimHud ? "dim-hud" : ""
      }`}
    >
      <WipeRippleCanvas
        enabled={snapshot.wipeRipplesEnabled}
        dustCheck={snapshot.dustCheck}
        lastWipe={snapshot.lastWipe}
      />

      {!isPrimary ? (
        <div className="secondary-pill">
          Cleaning Mode Active — Controls on primary display
        </div>
      ) : (
        <section className="overlay-card" aria-live="polite">
          <div className="status-pill">
            <span className="status-dot" aria-hidden="true" />
            {snapshot.phase === "arming"
              ? "Arming Lock..."
              : snapshot.dustCheck
                ? "Dust Check Mode"
                : "Cleaning Mode Active"}
          </div>

          <h1 className="overlay-title">
            {blocksPointer ? "Keyboard & Pointer Locked" : "Keyboard Locked"}
          </h1>

          <p className="overlay-subtitle">
            {blocksPointer
              ? `Hold Esc for ${holdSecs} seconds (or press Ctrl + Alt + U) to unlock.`
              : "Wipe freely — your mouse stays active so you can click Unlock when done."}
          </p>

          {blocksPointer ? (
            <div className="esc-ring-wrap" aria-label="Hold Esc progress">
              <svg className="esc-ring-svg" width="112" height="112" viewBox="0 0 112 112">
                <circle
                  cx="56"
                  cy="56"
                  r={ringRadius}
                  fill="none"
                  stroke="rgba(255,255,255,0.12)"
                  strokeWidth="6"
                />
                <circle
                  cx="56"
                  cy="56"
                  r={ringRadius}
                  fill="none"
                  stroke="#38bdf8"
                  strokeWidth="6"
                  strokeLinecap="round"
                  strokeDasharray={ringCircumference}
                  strokeDashoffset={dashOffset}
                />
              </svg>
              <div className={`esc-keycap ${snapshot.unlockProgress > 0 ? "holding" : ""}`}>
                Esc
              </div>
            </div>
          ) : (
            <button
              type="button"
              className="primary-btn danger"
              onClick={() => void unlock("mouseButton")}
            >
              Unlock Keyboard
            </button>
          )}

          <div className="meta-strip">
            <span className="meta-chip">
              {snapshot.swallowedCount}{" "}
              {snapshot.swallowedCount === 1 ? "wipe blocked" : "wipes blocked"}
            </span>
            {snapshot.remainingSecs !== null && (
              <span className="meta-chip">
                Auto-unlock in {formatCountdown(snapshot.remainingSecs)}
              </span>
            )}
          </div>

          {!blocksPointer && (
            <div className="overlay-actions">
              <button
                type="button"
                className="secondary-btn"
                onClick={() => void toggleDustCheck(!snapshot.dustCheck)}
              >
                {snapshot.dustCheck ? "Exit Dust Check" : "Dark Screen (Dust Check)"}
              </button>
              {snapshot.dustCheck && (
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={() => setDimHud((v) => !v)}
                >
                  {dimHud ? "Brighten Card" : "Dim Card"}
                </button>
              )}
              {snapshot.remainingSecs !== null && (
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={() => void extendTimer(30)}
                >
                  +30s Timer
                </button>
              )}
            </div>
          )}

          <p className="footer-note">
            Windows reserves Ctrl+Alt+Del and Win+L. Closing or crashing CleanBoard restores input
            automatically.
          </p>
        </section>
      )}
    </div>
  );
}
