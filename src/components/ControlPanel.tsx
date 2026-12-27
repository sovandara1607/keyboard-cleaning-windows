import { useEffect, useState } from "react";
import {
  getConfig,
  getSnapshot,
  onStateUpdate,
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

const MODE_OPTIONS: Array<{ id: LockMode; title: string; desc: string }> = [
  {
    id: "keyboardOnly",
    title: "Keyboard Only",
    desc: "Blocks all typing. Mouse stays free so you can click Unlock anytime.",
  },
  {
    id: "keyboardAndPointer",
    title: "Keyboard + Mouse / Touchpad",
    desc: "Full laptop wipe mode. Hold Esc for 3s (or Ctrl+Alt+U) to unlock.",
  },
  {
    id: "screenClean",
    title: "Screen Clean (Dust Check)",
    desc: "Locks all input and turns every display matte black to reveal dust & smudges.",
  },
];

const TIMER_PRESETS: Array<{ label: string; secs: number | null }> = [
  { label: "30s", secs: 30 },
  { label: "1m", secs: 60 },
  { label: "2m", secs: 120 },
  { label: "5m", secs: 300 },
  { label: "Off", secs: null },
];

export function ControlPanel() {
  const [config, setConfig] = useState<LockConfig>(DEFAULT_CONFIG);
  const [snapshot, setSnapshot] = useState<LockSnapshot>(DEFAULT_SNAPSHOT);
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
      if (active) setSnapshot(snap);
    }).then((fn) => {
      unlisten = fn;
    });

    return () => {
      active = false;
      unlisten?.();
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
    try {
      const snap = await startLock(config);
      setSnapshot(snap);
    } catch (err) {
      setError(String(err));
    }
  };

  const isLocked = snapshot.phase !== "idle";

  return (
    <main className="panel">
      <header className="panel-header">
        <div className="brand">
          <div className="brand-mark" aria-hidden="true">
            C
          </div>
          <div>
            <div className="brand-title">CleanBoard</div>
            <div className="brand-subtitle">Offline keyboard &amp; screen lock</div>
          </div>
        </div>
        <span className="kbd-badge" title="Global shortcut to enter Cleaning Mode">
          Ctrl + Alt + K
        </span>
      </header>

      <section>
        <div className="section-label">Lock Mode</div>
        <div className="mode-list" role="radiogroup" aria-label="Cleaning lock mode">
          {MODE_OPTIONS.map((opt) => {
            const selected = config.mode === opt.id;
            return (
              <button
                key={opt.id}
                type="button"
                role="radio"
                aria-checked={selected}
                className={`mode-card ${selected ? "selected" : ""}`}
                onClick={() => void applyConfig({ ...config, mode: opt.id })}
              >
                <div>
                  <div className="mode-card-title">{opt.title}</div>
                  <div className="mode-card-desc">{opt.desc}</div>
                </div>
                <span className="mode-radio" aria-hidden="true" />
              </button>
            );
          })}
        </div>
      </section>

      <section>
        <div className="section-label">Auto-Unlock Failsafe Timer</div>
        <div className="timer-row">
          {TIMER_PRESETS.map((preset) => {
            const active = config.autoUnlockSecs === preset.secs;
            return (
              <button
                key={preset.label}
                type="button"
                className={`pill-btn ${active ? "active" : ""}`}
                onClick={() =>
                  void applyConfig({ ...config, autoUnlockSecs: preset.secs })
                }
              >
                {preset.label}
              </button>
            );
          })}
        </div>
      </section>

      <section className="toggle-row">
        <div>
          <div className="toggle-title">Wipe Ripple Feedback</div>
          <div className="toggle-desc">
            Anonymous visual ripples when stray wipes are blocked
          </div>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={config.wipeRipplesEnabled}
          aria-label="Toggle wipe ripple feedback"
          className={`switch ${config.wipeRipplesEnabled ? "on" : ""}`}
          onClick={() =>
            void applyConfig({
              ...config,
              wipeRipplesEnabled: !config.wipeRipplesEnabled,
            })
          }
        />
      </section>

      {error && <div className="error-banner">{error}</div>}
      {isLocked && (
        <div className="status-banner">
          Cleaning Mode is active ({snapshot.swallowedCount} wipes blocked)
        </div>
      )}

      <div className="cta-wrap">
        <button
          type="button"
          className={`primary-btn ${isLocked ? "danger" : ""}`}
          onClick={() => void handlePrimaryAction()}
        >
          {isLocked ? "Unlock Input Now" : "Start Cleaning Mode"}
        </button>

        <p className="footer-note">
          100% offline, zero key logging. Note: Windows reserves Ctrl+Alt+Del and Win+L at the OS
          level.
        </p>
      </div>
    </main>
  );
}
