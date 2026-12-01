//! Menu bar presence. Closing the window destroys its webview, which is most of the app's
//! memory, while the Rust side keeps monitoring. Opening it again builds a fresh window.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{ActivationPolicy, AppHandle, Emitter, Manager, WebviewWindowBuilder};

use crate::advisor::gb;
use crate::commands::{notify, scans};
use crate::state::AppState;
use crate::system::telemetry::TelemetrySample;

const TRAY: &str = "nexus";
static TOLD_ABOUT_BACKGROUND: AtomicBool = AtomicBool::new(false);

pub struct TrayLines {
    space: MenuItem<tauri::Wry>,
    cpu: MenuItem<tauri::Wry>,
    memory: MenuItem<tauri::Wry>,
}

pub fn keeps_running(app: &AppHandle) -> bool {
    app.try_state::<AppState>().is_some_and(|s| {
        let settings = s.settings.read();
        settings.keep_running && settings.menu_bar != "off"
    })
}

pub fn open_window(app: &AppHandle, route: Option<&str>) {
    let _ = app.set_activation_policy(ActivationPolicy::Regular);
    let window = app.get_webview_window("main").or_else(|| {
        let config = app.config().app.windows.iter().find(|w| w.label == "main")?;
        WebviewWindowBuilder::from_config(app, config).ok()?.build().ok()
    });
    if let Some(window) = window {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    if let Some(route) = route {
        // A fresh window has no listener yet, so it also reads this when it starts.
        *app.state::<AppState>().pending_route.lock() = Some(route.to_owned());
        let _ = app.emit("app://navigate", route);
    }
}

/// Runs after the last window closed with the app staying in the menu bar.
pub fn went_to_background(app: &AppHandle) {
    let _ = app.set_activation_policy(ActivationPolicy::Accessory);
    if !TOLD_ABOUT_BACKGROUND.swap(true, Ordering::Relaxed) {
        let state = app.state::<AppState>();
        if state.db.get_setting("told_background").ok().flatten().is_none() {
            let _ = state.db.set_setting("told_background", "1");
            notify(app, "NEXUS is still running", "It stays in the menu bar. Quit from there, or change this in Settings.");
        }
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    if app.state::<AppState>().settings.read().menu_bar == "off" {
        app.remove_tray_by_id(TRAY);
        return Ok(());
    }
    if app.tray_by_id(TRAY).is_some() {
        return Ok(());
    }
    let info = |text: &str| MenuItem::new(app, text, false, None::<&str>);
    let (space, cpu, memory) = (info("Reading disk…")?, info("CPU")?, info("Memory")?);
    let menu = Menu::with_items(
        app,
        &[
            &space,
            &cpu,
            &memory,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "open", "Open NEXUS", true, None::<&str>)?,
            &MenuItem::with_id(app, "changes", "What Changed…", true, None::<&str>)?,
            &MenuItem::with_id(app, "scan", "Scan Storage Now", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit NEXUS", true, None::<&str>)?,
        ],
    )?;
    TrayIconBuilder::with_id(TRAY)
        .icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?)
        .icon_as_template(true)
        .tooltip("NEXUS")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => open_window(app, None),
            "changes" => open_window(app, Some("changes")),
            "scan" => {
                let state = app.state::<AppState>();
                if let Err(error) = scans::begin_storage_scan(app, &state, false) {
                    notify(app, "Scan could not start", &error.to_string());
                    open_window(app, Some("storage"));
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    let lines = TrayLines { space, cpu, memory };
    match app.try_state::<parking_lot::Mutex<TrayLines>>() {
        Some(held) => *held.lock() = lines,
        None => {
            app.manage(parking_lot::Mutex::new(lines));
        }
    }
    Ok(())
}

pub fn title(mode: &str, sample: &TelemetrySample) -> Option<String> {
    match mode {
        "space" => Some(gb(sample.volume.available)),
        "cpu" => Some(format!("{:.0}%", sample.cpu)),
        _ => None,
    }
}

pub fn lines(sample: &TelemetrySample) -> [String; 3] {
    let gib = |b: u64| format!("{:.1}", b as f64 / 1_073_741_824.0);
    [
        format!("{} free of {}", gb(sample.volume.available), gb(sample.volume.total)),
        format!("CPU {:.0}%", sample.cpu),
        format!("Memory {} of {} GB, pressure {}", gib(sample.memory.used), gib(sample.memory.total), sample.memory.pressure),
    ]
}

/// AppKit menus belong to the main thread, so the sampler hands its reading over.
pub fn update(app: &AppHandle, sample: &TelemetrySample, mode: &str) {
    let (title, [space, cpu, memory]) = (title(mode, sample), lines(sample));
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = handle.tray_by_id(TRAY) {
            let _ = tray.set_title(title.as_deref().or(Some("")));
        }
        if let Some(held) = handle.try_state::<parking_lot::Mutex<TrayLines>>() {
            let held = held.lock();
            let _ = held.space.set_text(space);
            let _ = held.cpu.set_text(cpu);
            let _ = held.memory.set_text(memory);
        }
    });
}
