pub mod advisor;
pub mod alerts;
pub mod apps;
pub mod changes;
pub mod cleaner;
pub mod commands;
pub mod db;
#[cfg(debug_assertions)]
mod e2e;
pub mod duplicates;
pub mod error;
pub mod jobs;
pub mod license;
pub mod plan;
pub mod product;
pub mod projects;
pub mod reconcile;
pub mod report;
pub mod restore;
pub mod safety;
pub mod settings;
pub mod state;
pub mod storage;
pub mod system;
pub mod tray;
pub mod util;

use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use tauri::{Emitter, Manager};

use commands::{cleanup, scans, system as sys};
use db::Db;
use jobs::Jobs;
use settings::Settings;
use state::AppState;
use system::telemetry::{self, Telemetry};

/// Checks every few minutes, so a Mac that sleeps a lot still gets its scheduled scan.
/// Scheduled scans only read, and always read everything, so comparisons stay accurate.
fn spawn_scheduler(app: tauri::AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(600));
        let state = app.state::<AppState>();
        let settings = state.settings.read().clone();
        let _ = state.db.prune(settings.retention_days);
        let every_ms: i64 = match settings.scan_frequency.as_str() {
            "daily" => 86_400_000,
            "weekly" => 7 * 86_400_000,
            _ => continue,
        };
        let last = state
            .db
            .list_scans(Some("storage"), 1)
            .ok()
            .and_then(|rows| rows.first().map(|r| r.finished_at))
            .unwrap_or(0);
        if util::now_ms() - last >= every_ms {
            let _ = scans::begin_storage_scan(&app, &state, true);
        }
    });
}

fn spawn_daily(app: tauri::AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(90));
        commands::sales::daily(&app);
        std::thread::sleep(Duration::from_secs(3600));
    });
}

fn spawn_alerts(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut engine = alerts::Engine::default();
        loop {
            std::thread::sleep(Duration::from_secs(60));
            let state = app.state::<AppState>();
            let Some(sample) = state.telemetry.latest() else {
                continue;
            };
            let settings = state.settings.read().clone();
            let busy = if settings.alert_runaway {
                let mut list = state.telemetry.processes.list();
                list.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
                list.into_iter().take(5).map(|p| (p.pid, p.start_time, p.app.unwrap_or(p.name), p.cpu)).collect()
            } else {
                Vec::new()
            };
            let reading = alerts::Reading {
                ts: sample.ts,
                total: sample.volume.total,
                available: sample.volume.available,
                pressure: sample.memory.pressure.clone(),
                busy,
            };
            for mut alert in engine.evaluate(&reading, &settings) {
                alert.id = state.db.insert_alert(&alert).unwrap_or(0);
                commands::notify(&app, &alert.title, &alert.detail);
                let _ = app.emit("alerts://new", &alert);
            }
        }
    });
}

/// Crashes are written to a local file only. Nothing is sent anywhere.
fn log_panics(path: std::path::PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(file, "{} NEXUS {} {info}", chrono::Utc::now().to_rfc3339(), env!("CARGO_PKG_VERSION"));
        }
        previous(info);
    }));
}

/// Passed by the login item so NEXUS starts quietly in the menu bar.
const BACKGROUND_ARG: &str = "--background";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![BACKGROUND_ARG]),
        ))
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = app.path().app_data_dir()?;
            let cache_dir = app.path().app_cache_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            log_panics(data_dir.join("crash.log"));
            let db = Arc::new(Db::open(&data_dir.join("nexus.db"))?);
            let settings = Arc::new(RwLock::new(Settings::load(&db)?));
            let _ = db.prune(settings.read().retention_days);
            let telemetry = Telemetry::new();

            let mut license = license::License::load(&db);
            license.touch(util::now_ms());
            license.save(&db)?;
            let state = AppState {
                license: Mutex::new(license),
                license_work: Mutex::new(()),
                update: Mutex::new(None),
                db: db.clone(),
                settings: settings.clone(),
                telemetry: telemetry.clone(),
                jobs: Jobs::default(),
                storage: RwLock::new(None),
                cleaner: RwLock::new(None),
                duplicates: RwLock::new(None),
                apps: RwLock::new(Vec::new()),
                overview: RwLock::new(None),
                plans: Mutex::new(HashMap::new()),
                next_plan: AtomicU64::new(0),
                pending_route: Mutex::new(None),
                data_dir,
                cache_dir,
            };
            scans::restore_last_scan(&state);
            app.manage(state);
            telemetry::spawn(handle.clone(), telemetry, db, settings);
            spawn_scheduler(handle.clone());
            spawn_alerts(handle.clone());
            spawn_daily(handle.clone());
            tray::build(&handle)?;
            if std::env::args().any(|a| a == BACKGROUND_ARG) && tray::keeps_running(&handle) {
                let _ = handle.set_activation_policy(tauri::ActivationPolicy::Accessory);
            } else {
                tray::open_window(&handle, None);
            }
            #[cfg(debug_assertions)]
            e2e::start(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::approve_root,
            commands::revoke_root,
            commands::get_permissions,
            commands::open_privacy_settings,
            commands::cancel_job,
            commands::job_running,
            commands::take_pending_route,
            commands::crash_log,
            commands::sales::get_license,
            commands::sales::activate_license,
            commands::sales::deactivate_license,
            commands::sales::recheck_license,
            commands::sales::open_store,
            commands::sales::check_update,
            commands::sales::install_update,
            sys::get_overview,
            sys::get_telemetry,
            sys::get_history,
            sys::get_metric_trends,
            sys::list_processes,
            sys::terminate_process,
            sys::open_activity_monitor,
            sys::get_advisor_report,
            sys::list_scans,
            sys::list_cleanup_runs,
            sys::get_cleanup_items,
            sys::clear_history,
            sys::list_alerts,
            sys::export_report,
            scans::start_storage_scan,
            scans::get_storage_summary,
            scans::list_snapshots,
            scans::compare_snapshots,
            scans::get_developer_report,
            scans::measure_freeable,
            scans::get_storage_tree,
            scans::list_directory,
            scans::measure_directory,
            scans::search_files,
            scans::reveal_in_finder,
            scans::start_cleaner_scan,
            scans::get_cleaner_report,
            scans::start_duplicate_scan,
            scans::get_duplicate_report,
            scans::image_preview,
            scans::list_apps,
            scans::app_icon,
            scans::app_associated,
            cleanup::prepare_cleanup,
            cleanup::prepare_empty_trash,
            cleanup::prepare_paths_plan,
            cleanup::prepare_duplicate_plan,
            cleanup::prepare_uninstall,
            cleanup::discard_plan,
            cleanup::execute_plan,
            cleanup::restore_items,
            #[cfg(debug_assertions)]
            e2e::e2e_log,
            #[cfg(debug_assertions)]
            e2e::e2e_exit,
            #[cfg(debug_assertions)]
            e2e::e2e_lifecycle,
        ])
        .build(tauri::generate_context!())
        .expect("error while building NEXUS")
        .run(|app, event| match event {
            // Only the last window closing asks with no code. Quit always carries one.
            tauri::RunEvent::ExitRequested { code: None, api, .. } if tray::keeps_running(app) => {
                api.prevent_exit();
                tray::went_to_background(app);
            }
            tauri::RunEvent::Reopen { .. } => tray::open_window(app, None),
            _ => {}
        });
}
