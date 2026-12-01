//! Debug-only end-to-end driver. Absent from release builds. When NEXUS_E2E_SCRIPT names a
//! file, it is evaluated in the real webview so a test can exercise the UI and the real
//! Rust commands together. See `e2e/run.sh`, which always uses a throwaway HOME.

use std::time::Duration;

use tauri::{App, AppHandle, Manager};

pub fn start(app: &App) {
    let Ok(path) = std::env::var("NEXUS_E2E_SCRIPT") else {
        return;
    };
    let script = std::fs::read_to_string(path).expect("e2e script must be readable");
    let window = app.get_webview_window("main").expect("main window exists");
    // Real clicks and keys from whoever is using the Mac must not steer the test, or be taken from them.
    let _ = window.set_ignore_cursor_events(true);
    let _ = window.set_focusable(false);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        window.eval(&script).expect("e2e script must evaluate");
    });
}

/// Gives a test time to press Stop during a cleanup that would otherwise finish instantly.
pub fn slow_down() {
    let delay = std::env::var("NEXUS_E2E_SLOW_MS").ok().and_then(|v| v.parse().ok());
    if let Some(ms) = delay {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

#[tauri::command]
pub fn e2e_log(line: String) {
    println!("{line}");
}

#[tauri::command]
pub fn e2e_exit(app: AppHandle, code: i32) {
    app.exit(code);
}

/// Closing the window ends the page's script, so this last part runs from Rust.
#[tauri::command]
pub fn e2e_lifecycle(app: AppHandle, failures: i32) {
    std::thread::spawn(move || {
        let mut failures = failures;
        let mut check = |name: &str, ok: bool| {
            println!("{} {name}", if ok { "PASS" } else { "FAIL" });
            failures += i32::from(!ok);
        };
        let state = app.state::<crate::state::AppState>();
        let windows = || app.webview_windows().len();
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.close();
        }
        std::thread::sleep(Duration::from_secs(3));
        check("closing the window removes it", windows() == 0);
        let before = state.telemetry.latest().map_or(0, |s| s.ts);
        std::thread::sleep(Duration::from_secs(12));
        check("monitoring continues with no window", state.telemetry.latest().map_or(0, |s| s.ts) > before);
        let scans = state.db.list_snapshots().map_or(0, |s| s.len());
        let started = crate::commands::scans::begin_storage_scan(&app, &state, true).is_ok();
        let mut waited = 0;
        while state.jobs.is_running("storage") && waited < 240 {
            std::thread::sleep(Duration::from_millis(500));
            waited += 1;
        }
        check("a scan runs with no window and is recorded", started && state.db.list_snapshots().map_or(0, |s| s.len()) == scans + 1);
        let opener = app.clone();
        let _ = app.run_on_main_thread(move || crate::tray::open_window(&opener, Some("changes")));
        std::thread::sleep(Duration::from_secs(5));
        check("the menu bar can reopen the window", windows() == 1);
        check("the new window opened the requested screen", state.pending_route.lock().is_none());
        println!("SHOT 20-reopened");
        std::thread::sleep(Duration::from_secs(2));
        println!("DONE failures={failures}");
        app.exit(i32::from(failures > 0));
    });
}
