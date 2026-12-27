use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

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

struct AppState {
    controller: Arc<LockController>,
    overlays_open: Arc<AtomicBool>,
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

fn close_overlays(app: &AppHandle, overlays_open: &AtomicBool) {
    overlays_open.store(false, Ordering::Release);
    for (label, win) in app.webview_windows() {
        if label.starts_with("overlay-") {
            let _ = win.destroy();
        }
    }
    update_tray_tooltip(app, false);
}

fn open_overlays(
    app: &AppHandle,
    controller: &LockController,
    overlays_open: &AtomicBool,
    snapshot: &LockSnapshot,
) {
    close_overlays(app, overlays_open);
    overlays_open.store(true, Ordering::Release);
    update_tray_tooltip(app, true);

    let primary_name = app
        .primary_monitor()
        .ok()
        .flatten()
        .and_then(|m| m.name().cloned());

    let monitors = app.available_monitors().unwrap_or_default();
    if monitors.is_empty() {
        // Fallback single fullscreen overlay on default monitor.
        if let Ok(win) = WebviewWindowBuilder::new(
            app,
            "overlay-0",
            WebviewUrl::App("overlay.html?primary=1".into()),
        )
        .title("CleanBoard Cleaning Mode")
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .fullscreen(true)
        .transparent(true)
        .visible(false)
        .focused(true)
        .build()
        {
            let _ = win.show();
            let _ = win.set_focus();
            focus_native_overlay(&win, controller);
        }
        emit_snapshot(app, snapshot);
        return;
    }

    for (idx, monitor) in monitors.into_iter().enumerate() {
        let is_primary = match (&primary_name, monitor.name()) {
            (Some(p), Some(n)) => p == n,
            _ => idx == 0,
        };
        let label = format!("overlay-{idx}");
        let url = if is_primary {
            "overlay.html?primary=1"
        } else {
            "overlay.html?primary=0"
        };

        let pos = monitor.position();
        let size = monitor.size();

        let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url.into()))
            .title("CleanBoard Cleaning Mode")
            .decorations(false)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .transparent(true)
            .visible(false)
            .focused(is_primary);

        if let Ok(win) = builder.build() {
            let _ = win.set_position(PhysicalPosition::new(pos.x, pos.y));
            let _ = win.set_size(PhysicalSize::new(size.width, size.height));
            let _ = win.show();
            if is_primary {
                let _ = win.set_focus();
                focus_native_overlay(&win, controller);
            }
        }
    }

    emit_snapshot(app, snapshot);
}

#[cfg(windows)]
fn focus_native_overlay(win: &tauri::WebviewWindow, controller: &LockController) {
    if let Ok(hwnd) = win.hwnd() {
        controller.focus_window_handle(hwnd.0 as isize);
    }
}

#[cfg(not(windows))]
fn focus_native_overlay(_win: &tauri::WebviewWindow, _controller: &LockController) {}

fn engage_cleaning_mode(
    app: &AppHandle,
    controller: &LockController,
    overlays_open: &AtomicBool,
    config: LockConfig,
) -> Result<LockSnapshot, String> {
    let snapshot = controller.start_lock(config)?;
    open_overlays(app, controller, overlays_open, &snapshot);
    Ok(snapshot)
}

fn disengage_cleaning_mode(
    app: &AppHandle,
    controller: &LockController,
    overlays_open: &AtomicBool,
    reason: UnlockReason,
) -> LockSnapshot {
    let snapshot = controller.unlock(reason);
    close_overlays(app, overlays_open);
    emit_snapshot(app, &snapshot);
    snapshot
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
fn update_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: LockConfig,
) -> LockSnapshot {
    let snap = state.controller.update_config(config);
    state.persist_config(&config);
    emit_snapshot(&app, &snap);
    snap
}

#[tauri::command]
fn start_lock(
    app: AppHandle,
    state: State<'_, AppState>,
    config: Option<LockConfig>,
) -> Result<LockSnapshot, String> {
    let cfg = config.unwrap_or_else(|| state.controller.config());
    state.persist_config(&cfg);
    engage_cleaning_mode(&app, &state.controller, &state.overlays_open, cfg)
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
        if snap.phase == LockPhase::Idle {
            close_overlays(&app, &state.overlays_open);
        }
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
fn unlock(
    app: AppHandle,
    state: State<'_, AppState>,
    reason: Option<UnlockReason>,
) -> LockSnapshot {
    disengage_cleaning_mode(
        &app,
        &state.controller,
        &state.overlays_open,
        reason.unwrap_or(UnlockReason::MouseButton),
    )
}

#[tauri::command]
fn toggle_dust_check(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> LockSnapshot {
    let snap = state.controller.toggle_dust_check(enabled);
    emit_snapshot(&app, &snap);
    snap
}

#[tauri::command]
fn extend_timer(
    app: AppHandle,
    state: State<'_, AppState>,
    extra_secs: u64,
) -> LockSnapshot {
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
    let overlays_open = Arc::new(AtomicBool::new(false));

    let app_state = AppState {
        controller: controller.clone(),
        overlays_open: overlays_open.clone(),
        config_path: OnceLock::new(),
    };

    tauri::Builder::default()
        .manage(app_state)
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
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
                if let WindowEvent::CloseRequested { .. } = event {
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    if state.overlays_open.load(Ordering::Acquire) {
                        disengage_cleaning_mode(
                            app,
                            &state.controller,
                            &state.overlays_open,
                            UnlockReason::Shutdown,
                        );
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
            let lock_kb_i = MenuItem::with_id(
                app,
                "lock-kb",
                "Lock Keyboard Only (Ctrl+Alt+K)",
                true,
                None::<&str>,
            )?;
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
                .on_menu_event(|app, event| {
                    let state = app.state::<AppState>();
                    match event.id().as_ref() {
                        "open" => show_main_window(app),
                        "lock-kb" => {
                            let mut cfg = state.controller.config();
                            cfg.mode = LockMode::KeyboardOnly;
                            state.persist_config(&cfg);
                            let _ = engage_cleaning_mode(
                                app,
                                &state.controller,
                                &state.overlays_open,
                                cfg,
                            );
                        }
                        "lock-both" => {
                            let mut cfg = state.controller.config();
                            cfg.mode = LockMode::KeyboardAndPointer;
                            state.persist_config(&cfg);
                            let _ = engage_cleaning_mode(
                                app,
                                &state.controller,
                                &state.overlays_open,
                                cfg,
                            );
                        }
                        "lock-screen" => {
                            let mut cfg = state.controller.config();
                            cfg.mode = LockMode::ScreenClean;
                            state.persist_config(&cfg);
                            let _ = engage_cleaning_mode(
                                app,
                                &state.controller,
                                &state.overlays_open,
                                cfg,
                            );
                        }
                        "unlock" => {
                            disengage_cleaning_mode(
                                app,
                                &state.controller,
                                &state.overlays_open,
                                UnlockReason::TrayMenu,
                            );
                        }
                        "quit" => {
                            disengage_cleaning_mode(
                                app,
                                &state.controller,
                                &state.overlays_open,
                                UnlockReason::Shutdown,
                            );
                            app.exit(0);
                        }
                        _ => {}
                    }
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
                            let snap = state.controller.snapshot();
                            if snap.phase == LockPhase::Idle {
                                let cfg = state.controller.config();
                                let _ = engage_cleaning_mode(
                                    app,
                                    &state.controller,
                                    &state.overlays_open,
                                    cfg,
                                );
                            }
                        }
                    });
            }

            // 3. Dedicated controller watchdog thread (independent of WebView UI!)
            // Guarantees failsafe auto-unlock & Hold-Esc progress even if WebView stalls.
            let handle = app.handle().clone();
            let watchdog_controller = controller.clone();
            let watchdog_overlays = overlays_open.clone();
            thread::Builder::new()
                .name("cleanboard-watchdog".to_string())
                .spawn(move || {
                    let mut was_active = false;
                    loop {
                        thread::sleep(Duration::from_millis(50));
                        let snap = watchdog_controller.tick();
                        let is_active = snap.phase != LockPhase::Idle;

                        if is_active {
                            was_active = true;
                            emit_snapshot(&handle, &snap);
                        } else if was_active {
                            was_active = false;
                            close_overlays(&handle, &watchdog_overlays);
                            emit_snapshot(&handle, &snap);
                        }
                    }
                })?;

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running CleanBoard");
}
