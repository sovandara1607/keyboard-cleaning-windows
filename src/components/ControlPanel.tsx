import { useEffect, useState, type ReactNode } from "react";
import {
  getConfig,
  getSnapshot,
  onStateUpdate,
  onLockError,
  startLock,
  unlock,
  updateConfig,
} from "../tauri-bridge";
import {
  DEFAULT_CONFIG,
  DEFAULT_SNAPSHOT,
  type LockConfig,
  type LockMode,
  type LockSnapshot,
} from "../types";
import {
  ClockIcon,
  InfoIcon,
  KeyboardIcon,
  LaptopInputIcon,
  LockIcon,
  RippleIcon,
  ScreenCleanIcon,
  ShieldLockIcon,
} from "./Icons";

const MODE_OPTIONS: Array<{
  id: LockMode;
  title: string;
  desc: string;
  icon: ReactNode;
}> = [
  {
    id: "keyboardOnly",
    title: "Keyboard only",
    desc: "Block keystrokes. Mouse stays active to click Unlock.",
    icon: <KeyboardIcon className="win-card-icon" />,
  },
  {
    id: "keyboardAndPointer",
    title: "Keyboard and pointer",
    desc: "Block keyboard, mouse, and touchpad. Hold Esc (3s) or Ctrl+Alt+U.",
    icon: <LaptopInputIcon className="win-card-icon" />,
  },
  {
    id: "screenClean",
    title: "Screen clean (blackout)",
    desc: "Block keyboard and pointer. Black out displays to inspect dust.",
    icon: <ScreenCleanIcon className="win-card-icon" />,
  },
];

const TIMER_OPTIONS: Array<{ label: string; value: string; secs: number | null }> = [
  { label: "30 seconds", value: "30", secs: 30 },
  { label: "1 minute", value: "60", secs: 60 },
  { label: "2 minutes", value: "120", secs: 120 },
  { label: "5 minutes", value: "300", secs: 300 },
  { label: "Off", value: "off", secs: null },
];

export function ControlPanel() {
  const [config, setConfig] = useState<LockConfig>(DEFAULT_CONFIG);
  const [snapshot, setSnapshot] = useState<LockSnapshot>(DEFAULT_SNAPSHOT);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    void Promise.all([getConfig(), getSnapshot()]).then(([cfg, snap]) => {
      if (!active) return;
      setConfig(cfg);
      setSnapshot(snap);
    });

    let unlisten: (() => void) | undefined;
    void onStateUpdate((snap) => {
      if (!active) return;
      setSnapshot(snap);
      setConfig((prev) =>
        prev.mode === snap.mode && prev.wipeRipplesEnabled === snap.wipeRipplesEnabled
          ? prev
          : { ...prev, mode: snap.mode, wipeRipplesEnabled: snap.wipeRipplesEnabled }
      );
    }).then((fn) => {
      if (!active) return fn();
      unlisten = fn;
    });
    let stopErrors: (() => void) | undefined;
    void onLockError(setError).then((fn) => {
      if (!active) return fn();
      stopErrors = fn;
    });

    return () => {
      active = false;
      unlisten?.();
      stopErrors?.();
    };
  }, []);

  const applyConfig = async (next: LockConfig) => {
    setConfig(next);
    setError(null);
    const snap = await updateConfig(next);
    setSnapshot(snap);
  };

  const handlePrimaryAction = async () => {
    setError(null);
    if (snapshot.phase !== "idle") {
      const snap = await unlock("mouseButton");
      setSnapshot(snap);
      return;
    }
    setStarting(true);
    try {
      const snap = await startLock(config);
      setSnapshot(snap);
    } catch (err) {
      setError(String(err));
    } finally {
      setStarting(false);
    }
  };

  const isLocked = snapshot.phase !== "idle";
  const timerValue = config.autoUnlockSecs === null ? "off" : String(config.autoUnlockSecs);

  return (
    <main className="win-shell">
      <header className="win-page-header">
        <h1 className="win-page-title">CleanBoard</h1>
        <span className="win-shortcut-hint" title="Global shortcut to lock immediately">
          <kbd className="win-kbd">Ctrl</kbd>+<kbd className="win-kbd">Alt</kbd>+
          <kbd className="win-kbd">K</kbd>
        </span>
      </header>

      <section className="win-card" aria-label="Cleaning mode status">
        <div className="win-card-leading">
          <ShieldLockIcon className="win-card-icon" />
          <div className="win-card-copy">
            <span className="win-card-title strong">Cleaning mode</span>
            <span className="win-card-desc">
              {isLocked ? (
                <span className="win-status-active">
                  Active · {snapshot.swallowedCount} blocked
                </span>
              ) : (
                "Ready to lock input safely"
              )}
            </span>
          </div>
        </div>
        <button
          type="button"
          className={isLocked ? "win-btn" : "win-btn win-btn-accent"}
          disabled={starting && !isLocked}
          onClick={() => void handlePrimaryAction()}
        >
          <LockIcon size={14} />
          {isLocked ? "Unlock" : starting ? "Starting…" : "Start cleaning"}
        </button>
      </section>

      <section className="win-group">
        <h2 className="win-group-title">Input scope</h2>
        <div className="win-group" role="radiogroup" aria-label="Input lock scope">
          {MODE_OPTIONS.map((opt) => {
            const selected = config.mode === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                disabled={starting || isLocked}
                role="radio"
                aria-checked={selected}
                className="win-card win-radio-card"
                onClick={() => void applyConfig({ ...config, mode: opt.id })}
              >
                <div className="win-card-leading">
                  {opt.icon}
                  <div className="win-card-copy">
                    <span className="win-card-title">{opt.title}</span>
                    <span className="win-card-desc">{opt.desc}</span>
                  </div>
                </div>
                <span className="win-radio" aria-hidden="true" />
              </button>
            );
          })}
        </div>
      </section>

      <section className="win-group">
        <h2 className="win-group-title">Safety &amp; feedback</h2>

        <div className="win-card">
          <div className="win-card-leading">
            <ClockIcon className="win-card-icon" />
            <div className="win-card-copy">
              <label htmlFor="auto-unlock-select" className="win-card-title">
                Auto-unlock timer
              </label>
              <span className="win-card-desc">Restore input automatically as a failsafe</span>
            </div>
          </div>
          <div className="win-select-wrap">
            <select
              disabled={starting || isLocked}
              id="auto-unlock-select"
              className="win-select"
              value={timerValue}
              onChange={(e) => {
                const match = TIMER_OPTIONS.find((t) => t.value === e.target.value);
                void applyConfig({
                  ...config,
                  autoUnlockSecs: match ? match.secs : null,
                });
              }}
            >
              {TIMER_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
            <svg
              className="win-select-chevron"
              width="12"
              height="12"
              viewBox="0 0 12 12"
              fill="none"
              aria-hidden="true"
            >
              <path
                d="M2.5 4.25L6 7.75L9.5 4.25"
                stroke="currentColor"
                strokeWidth="1.25"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
          </div>
        </div>

        <div className="win-card">
          <div className="win-card-leading">
            <RippleIcon className="win-card-icon" />
            <div className="win-card-copy">
              <span className="win-card-title">Wipe feedback</span>
              <span className="win-card-desc">
                Subtle anonymous ripples when blocked inputs occur
              </span>
            </div>
          </div>
          <div className="win-toggle-group">
            <span className="win-toggle-state">{config.wipeRipplesEnabled ? "On" : "Off"}</span>
            <button
              type="button"
              disabled={starting || isLocked}
              role="switch"
              aria-checked={config.wipeRipplesEnabled}
              aria-label="Toggle wipe feedback ripples"
              className="win-switch"
              onClick={() =>
                void applyConfig({
                  ...config,
                  wipeRipplesEnabled: !config.wipeRipplesEnabled,
                })
              }
            />
          </div>
        </div>
      </section>

      {error ? (
        <div className="win-infobar error" role="alert">
          <InfoIcon className="win-infobar-icon" />
          <span>{error}</span>
        </div>
      ) : (
        <footer className="win-infobar">
          <InfoIcon className="win-infobar-icon" />
          <span>
            F1–F24 are blocked. Hardware Fn controls, Ctrl+Alt+Del and Win+L may still work.
          </span>
        </footer>
      )}
    </main>
  );
}
