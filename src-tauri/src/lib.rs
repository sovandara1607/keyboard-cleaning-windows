use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;
use std::time::Instant;

use cleaner_core::state::{LockConfig, LockMode, LockPhase, LockSnapshot, UnlockReason};
use cleaner_core::{storage, LockController};
use tauri::menu::{MenuBuilder, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

const EVENT_STATE_UPDATE: &str = "cleanboard://state";
const DEFAULT_HOTKEY: &str = "CmdOrCtrl+Alt+K";

// Only the preparing worker or the watchdog may destroy windows. Never hold
// this mutex across a WebView call: Windows dispatches it back to the UI thread.
enum Overlays {
    Idle,
    Preparing(HashSet<String>),
    Active,
    Closing,
}

struct AppState {
    controller: Arc<LockController>,
    overlays: Mutex<Overlays>,
    generation: AtomicU64,
    config_path: OnceLock<PathBuf>,
}

impl AppState {
    fn persist_config(&self, config: &LockConfig) {
        if let Some(path) = self.config_path.get() {
            let _ = storage::save_config(path, config);
        }
    }
}

fn emit_snapshot(app: &AppHandle, snapshot: &LockSnapshot) {
    let _ = app.emit(EVENT_STATE_UPDATE, snapshot);
}

fn update_tray_tooltip(app: &AppHandle, locked: bool) {
    if let Some(tray) = app.tray_by_id("cleanboard-tray") {
        let tip = if locked {
            "CleanBoard — Cleaning Mode Active"
        } else {
            "CleanBoard — Ready (Ctrl+Alt+K)"
        };
        let _ = tray.set_tooltip(Some(tip));
    }
}

fn close_overlays(app: &AppHandle) {
    for (label, win) in app.webview_windows() {
        if label.starts_with("overlay-") {
            let _ = win.hide();
            let _ = win.destroy();
        }
    }
    update_tray_tooltip(app, false);
    *app.state::<AppState>().overlays.lock().unwrap() = Overlays::Idle;
}

#[tauri::command]
fn overlay_ready(window: tauri::WebviewWindow, state: State<'_, AppState>) {
    if let Overlays::Preparing(ready) = &mut *state.overlays.lock().unwrap() {
        ready.insert(window.label().to_owned());
    }
}

fn prepare_overlays(app: &AppHandle, generation: u64) -> Result<(), String> {
    let monitors = app.available_monitors().map_err(|e| e.to_string())?;
    if monitors.is_empty() {
        return Err("No display found. Input remains enabled.".into());
    }
    let primary = app
        .primary_monitor()
        .ok()
        .flatten()
        .and_then(|p| monitors.iter().position(|m| m.position() == p.position()))
        .unwrap_or(0);
    let mut windows = Vec::new();
    for (idx, monitor) in monitors.iter().enumerate() {
        let label = format!("overlay-{generation}-{idx}");
        let url = if idx == primary {
            "overlay.html?primary=1"
        } else {
            "overlay.html?primary=0"
        };
        let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url.into()))
            .title("CleanBoard Cleaning Mode")
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .transparent(true)
            .visible(false)
            .focused(false)
            .build()
            .map_err(|e| e.to_string())?;
        let pos = monitor.position();
        let size = monitor.size();
        win.set_position(PhysicalPosition::new(pos.x, pos.y))
            .map_err(|e| e.to_string())?;
        win.set_size(PhysicalSize::new(size.width, size.height))
            .map_err(|e| e.to_string())?;
        windows.push(win);
    }

    // Do not block input until every overlay has loaded and subscribed to state.
    let state = app.state::<AppState>();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match &*state.overlays.lock().unwrap() {
            Overlays::Preparing(ready) if windows.iter().all(|w| ready.contains(w.label())) => {
                break
            }
            Overlays::Preparing(_) if Instant::now() < deadline => (),
            Overlays::Preparing(_) => {
                return Err("Cleaning display did not load. Input remains enabled.".into())
            }
            _ => return Err("Cleaning cancelled.".into()),
        }
        thread::sleep(Duration::from_millis(20));
    }
    for win in &windows {
        win.show().map_err(|e| e.to_string())?;
    }
    let primary = windows.swap_remove(primary);
    primary.set_focus().map_err(|e| e.to_string())?;
    focus_native_overlay(&primary, &state.controller);
    Ok(())
}

#[cfg(windows)]
fn focus_native_overlay(win: &tauri::WebviewWindow, controller: &LockController) {
    if let Ok(hwnd) = win.hwnd() {
        controller.focus_window_handle(hwnd.0 as isize);
    }
}

#[cfg(not(windows))]
fn focus_native_overlay(_win: &tauri::WebviewWindow, _controller: &LockController) {}

// Always run off the event loop: synchronous WebView2 creation can deadlock
// inside a Windows IPC, tray or shortcut callback.
fn engage_cleaning_mode(app: &AppHandle, config: LockConfig) -> Result<LockSnapshot, String> {
    let state = app.state::<AppState>();
    let generation = {
        let mut overlays = state.overlays.lock().unwrap();
        if !matches!(*overlays, Overlays::Idle) {
            return Err("Cleaning mode is already starting, active or closing.".into());
        }
        *overlays = Overlays::Preparing(HashSet::new());
        state.generation.fetch_add(1, Ordering::Relaxed) + 1
    };
    let result = prepare_overlays(app, generation).and_then(|()| {
        update_tray_tooltip(app, true);
        let mut overlays = state.overlays.lock().unwrap();
        if !matches!(*overlays, Overlays::Preparing(_)) {
            return Err("Cleaning cancelled.".into());
        }
        let snap = state.controller.start_lock(config)?;
        *overlays = Overlays::Active;
        Ok(snap)
    });
    match result {
        Ok(_) => {
            state.persist_config(&config);
            Ok(state.controller.snapshot())
        }
        Err(err) => {
            close_overlays(app);
            Err(err)
        }
    }
}

fn start_from_tray(app: &AppHandle, mode: Option<LockMode>) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut config = app.state::<AppState>().controller.config();
        if let Some(mode) = mode {
            config.mode = mode;
        }
        if let Err(error) = engage_cleaning_mode(&app, config) {
            let _ = app.emit("cleanboard://error", error);
            show_main_window(&app);
        }
    });
}

fn disengage_cleaning_mode(app: &AppHandle, reason: UnlockReason) -> LockSnapshot {
    let state = app.state::<AppState>();
    let mut overlays = state.overlays.lock().unwrap();
    if matches!(*overlays, Overlays::Preparing(_)) {
        *overlays = Overlays::Closing;
    }
    state.controller.unlock(reason)
}

#[tauri::command]
fn get_snapshot(state: State<'_, AppState>) -> LockSnapshot {
    state.controller.snapshot()
}

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> LockConfig {
    state.controller.config()
}

#[tauri::command]
fn update_config(app: AppHandle, state: State<'_, AppState>, config: LockConfig) -> LockSnapshot {
    let overlays = state.overlays.lock().unwrap();
    if !matches!(*overlays, Overlays::Idle) {
        return state.controller.snapshot();
    }
    let snap = state.controller.update_config(config);
    state.persist_config(&config);
    drop(overlays);
    emit_snapshot(&app, &snap);
    snap
}

#[tauri::command]
async fn start_lock(
    app: AppHandle,
    state: State<'_, AppState>,
    config: Option<LockConfig>,
) -> Result<LockSnapshot, String> {
    let cfg = config.unwrap_or_else(|| state.controller.config());
    tauri::async_runtime::spawn_blocking(move || engage_cleaning_mode(&app, cfg))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn simulate_key_event(
    app: AppHandle,
    state: State<'_, AppState>,
    vk_code: u32,
    scan_code: u32,
    is_down: bool,
) -> LockSnapshot {
    #[cfg(not(windows))]
    {
        let snap = state
            .controller
            .simulate_key_event(vk_code, scan_code, is_down);

        emit_snapshot(&app, &snap);
        snap
    }
    #[cfg(windows)]
    {
        let _ = (app, vk_code, scan_code, is_down);
        state.controller.snapshot()
    }
}

#[tauri::command]
fn unlock(app: AppHandle, reason: Option<UnlockReason>) -> LockSnapshot {
    disengage_cleaning_mode(&app, reason.unwrap_or(UnlockReason::MouseButton))
}

#[tauri::command]
fn toggle_dust_check(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> LockSnapshot {
    let snap = state.controller.toggle_dust_check(enabled);
    emit_snapshot(&app, &snap);
    snap
}

#[tauri::command]
fn extend_timer(app: AppHandle, state: State<'_, AppState>, extra_secs: u64) -> LockSnapshot {
    let snap = state.controller.extend_timer(extra_secs);
    emit_snapshot(&app, &snap);
    snap
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn run() {
    let controller = Arc::new(
        LockController::new_default(LockConfig::default())
            .expect("failed to initialize CleanBoard input hook controller"),
    );

    let app_state = AppState {
        controller: controller.clone(),
        overlays: Mutex::new(Overlays::Idle),
        generation: AtomicU64::new(0),
        config_path: OnceLock::new(),
    };

    tauri::Builder::default()
        .manage(app_state)
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            overlay_ready,
            get_snapshot,
            get_config,
            update_config,
            start_lock,
            unlock,
            toggle_dust_check,
            extend_timer,
            simulate_key_event,
        ])
        .on_window_event(|window, event| {
            // Hide main control window to tray on close so CleanBoard stays ready in the background.
            if window.label() == "main" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            } else if window.label().starts_with("overlay-") {
                // Safety net: if an overlay is closed externally while locked, restore input immediately.
                if matches!(
                    event,
                    WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed
                ) {
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    // Destroy notifications from a previous lock can arrive after relock.
                    let mut overlays = state.overlays.lock().unwrap();
                    let generation = state.generation.load(Ordering::Relaxed);
                    if window
                        .label()
                        .starts_with(&format!("overlay-{generation}-"))
                    {
                        match *overlays {
                            Overlays::Preparing(_) => *overlays = Overlays::Closing,
                            Overlays::Active => {
                                state.controller.unlock(UnlockReason::Shutdown);
                            }
                            _ => (),
                        }
                    }
                }
            }
        })
        .setup(move |app| {
            // 0. Load persisted offline settings from app config directory
            if let Ok(config_dir) = app.path().app_config_dir() {
                let settings_file = config_dir.join("settings.json");
                let loaded = storage::load_config(&settings_file);
                let state = app.state::<AppState>();
                let _ = state.config_path.set(settings_file);
                state.controller.update_config(loaded);
            }

            // 1. System Tray menu & icon
            let open_i = MenuItem::with_id(app, "open", "Open CleanBoard", true, None::<&str>)?;
            let lock_kb_i =
                MenuItem::with_id(app, "lock-kb", "Lock Keyboard Only", true, None::<&str>)?;
            let lock_both_i = MenuItem::with_id(
                app,
                "lock-both",
                "Lock Keyboard + Mouse",
                true,
                None::<&str>,
            )?;
            let lock_screen_i = MenuItem::with_id(
                app,
                "lock-screen",
                "Screen Clean (Dust Check)",
                true,
                None::<&str>,
            )?;
            let unlock_i = MenuItem::with_id(app, "unlock", "Unlock Now", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit CleanBoard", true, None::<&str>)?;

            let tray_menu = MenuBuilder::new(app)
                .item(&open_i)
                .separator()
                .item(&lock_kb_i)
                .item(&lock_both_i)
                .item(&lock_screen_i)
                .separator()
                .item(&unlock_i)
                .separator()
                .item(&quit_i)
                .build()?;

            let mut tray_builder = TrayIconBuilder::with_id("cleanboard-tray")
                .tooltip("CleanBoard — Ready (Ctrl+Alt+K)")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show_main_window(app),
                    "lock-kb" => start_from_tray(app, Some(LockMode::KeyboardOnly)),
                    "lock-both" => start_from_tray(app, Some(LockMode::KeyboardAndPointer)),
                    "lock-screen" => start_from_tray(app, Some(LockMode::ScreenClean)),
                    "unlock" => {
                        disengage_cleaning_mode(app, UnlockReason::TrayMenu);
                    }
                    "quit" => {
                        disengage_cleaning_mode(app, UnlockReason::Shutdown);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _tray = tray_builder.build(app)?;

            // 2. Global shortcut (Ctrl+Alt+K on Windows / Cmd+Alt+K on macOS)
            if let Ok(shortcut) = DEFAULT_HOTKEY.parse::<Shortcut>() {
                let _ = app
                    .global_shortcut()
                    .on_shortcut(shortcut, |app, _shortcut, event| {
                        if event.state == ShortcutState::Pressed {
                            let state = app.state::<AppState>();
                            if matches!(*state.overlays.lock().unwrap(), Overlays::Idle) {
                                start_from_tray(app, None);
                            }
                        }
                    });
            }

            // 3. Dedicated controller watchdog thread (independent of WebView UI!)
            // Guarantees failsafe auto-unlock & Hold-Esc progress even if WebView stalls.
            let handle = app.handle().clone();
            let watchdog_controller = controller.clone();
            thread::Builder::new()
                .name("cleanboard-watchdog".to_string())
                .spawn(move || {
                    let state = handle.state::<AppState>();
                    loop {
                        thread::sleep(Duration::from_millis(50));
                        let snap = {
                            let mut overlays = state.overlays.lock().unwrap();
                            if !matches!(*overlays, Overlays::Active) {
                                continue;
                            }
                            let snap = watchdog_controller.tick();
                            if snap.phase == LockPhase::Idle {
                                *overlays = Overlays::Closing;
                            }
                            snap
                        };
                        emit_snapshot(&handle, &snap);
                        if snap.phase == LockPhase::Idle {
                            close_overlays(&handle);
                        }
                    }
                })?;

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running CleanBoard");
}
