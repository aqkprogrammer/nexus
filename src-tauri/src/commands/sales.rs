use std::process::Command;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::UpdaterExt;

use super::notify;
use crate::error::{NexusError, Result};
use crate::license::{License, Polar, Status};
use crate::product::product;
use crate::state::AppState;
use crate::util::{now_ms, sysctl_string};

pub fn status(state: &AppState) -> Status {
    let mut license = state.license.lock();
    license.touch(now_ms());
    let _ = license.save(&state.db);
    license.status(&product(), now_ms())
}

/// Network calls work on a copy, so a slow server never holds up anything that reads status.
fn change(app: &AppHandle, state: &AppState, work: impl FnOnce(&mut License) -> Result<()>) -> Result<Status> {
    let _one_at_a_time = state.license_work.lock();
    let mut copy = state.license.lock().clone();
    let outcome = work(&mut copy);
    copy.save(&state.db)?;
    *state.license.lock() = copy;
    outcome?;
    let now = status(state);
    let _ = app.emit("license://changed", &now);
    Ok(now)
}

pub fn ensure_can_clean(state: &AppState) -> Result<()> {
    let now = status(state);
    if now.can_clean {
        return Ok(());
    }
    Err(NexusError::License(if now.state == "revoked" {
        "This license is no longer valid, so files cannot be removed. Scanning and Undo still work.".into()
    } else {
        "Your trial has ended, so files cannot be removed. Scanning and Undo still work.".into()
    }))
}

#[tauri::command(async)]
pub fn get_license(state: State<'_, AppState>) -> Status {
    status(&state)
}

#[tauri::command(async)]
pub fn activate_license(app: AppHandle, state: State<'_, AppState>, key: String) -> Result<Status> {
    // Identifies the Mac to its owner in Polar without sending their name for it.
    let label = format!("{} ({})", sysctl_string("hw.model").unwrap_or_else(|| "Mac".into()), chrono::Local::now().format("%-d %b %Y"));
    change(&app, &state, |l| l.activate(&key, &label, &product(), &Polar::new(&product()), now_ms()))
}

#[tauri::command(async)]
pub fn deactivate_license(app: AppHandle, state: State<'_, AppState>) -> Result<Status> {
    change(&app, &state, |l| l.deactivate(&product(), &Polar::new(&product())))
}

#[tauri::command(async)]
pub fn recheck_license(app: AppHandle, state: State<'_, AppState>) -> Result<Status> {
    change(&app, &state, |l| {
        l.recheck(&product(), &Polar::new(&product()), now_ms());
        Ok(())
    })
}

/// Opens one of the two pages built into this copy. The interface cannot supply an address.
#[tauri::command(async)]
pub fn open_store(page: String) -> Result<()> {
    let url = match page.as_str() {
        "buy" => product().buy_url,
        "portal" => product().portal_url,
        _ => None,
    };
    let url = url.filter(|u| u.starts_with("https://")).ok_or_else(|| NexusError::Unavailable("No store page is set.".into()))?;
    Command::new("/usr/bin/open").arg(url).spawn()?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub configured: bool,
    pub current: String,
    pub available: Option<String>,
    pub notes: Option<String>,
}

fn failed(what: &str, error: impl std::fmt::Display) -> NexusError {
    NexusError::Unavailable(format!("{what}: {error}"))
}

pub async fn look_for_update(app: &AppHandle) -> Result<UpdateInfo> {
    let current = app.package_info().version.to_string();
    let p = product();
    let (Some(url), Some(key)) = (p.update_url, p.update_key) else {
        return Ok(UpdateInfo { configured: false, current, available: None, notes: None });
    };
    let endpoint = url.parse().map_err(|e| failed("The update address is invalid", e))?;
    let found = app
        .updater_builder()
        .pubkey(key)
        .target("darwin-universal")
        .timeout(std::time::Duration::from_secs(600))
        .endpoints(vec![endpoint])
        .and_then(|b| b.build())
        .map_err(|e| failed("Updates are not set up correctly", e))?
        .check()
        .await
        .map_err(|e| failed("Could not check for updates", e))?;
    let info = UpdateInfo {
        configured: true,
        current,
        available: found.as_ref().map(|u| u.version.clone()),
        notes: found.as_ref().and_then(|u| u.body.clone()),
    };
    *app.state::<AppState>().update.lock() = found;
    Ok(info)
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<UpdateInfo> {
    look_for_update(&app).await
}

/// Installs only what the last check found, only when asked, and never mid-cleanup. The
/// updater refuses any download not signed by the key built into this copy.
#[tauri::command]
pub async fn install_update(app: AppHandle, confirmed: bool) -> Result<()> {
    if !confirmed {
        return Err(NexusError::Safety("Updating requires confirmation.".into()));
    }
    let update = app.state::<AppState>().update.lock().clone();
    let update = update.ok_or_else(|| NexusError::NotFound("Check for updates first.".into()))?;
    let _no_cleanup = app
        .state::<AppState>()
        .jobs
        .start("cleanup")
        .map_err(|_| NexusError::Busy("Wait for the cleanup to finish, then update.".into()))?;
    let (mut done, progress) = (0u64, app.clone());
    update
        .download_and_install(
            move |chunk, total| {
                done += chunk as u64;
                let _ = progress.emit("update://progress", serde_json::json!({ "done": done, "total": total }));
            },
            || {},
        )
        .await
        .map_err(|e| failed("The update was not installed", e))?;
    #[cfg(debug_assertions)]
    if std::env::var_os("NEXUS_E2E_SCRIPT").is_some() {
        return Ok(());
    }
    app.restart()
}

/// Once a day: confirm the license when due, and look for an update if allowed.
pub fn daily(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.license.lock().needs_check(now_ms()) {
        let _ = change(app, &state, |l| {
            l.recheck(&product(), &Polar::new(&product()), now_ms());
            Ok(())
        });
    }
    let last = state.db.get_setting("update_checked").ok().flatten().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    if !state.settings.read().check_updates || now_ms() - last < 86_400_000 {
        return;
    }
    let _ = state.db.set_setting("update_checked", &now_ms().to_string());
    if let Ok(UpdateInfo { available: Some(version), .. }) = tauri::async_runtime::block_on(look_for_update(app)) {
        let _ = app.emit("update://available", &version);
        let told = state.db.get_setting("update_told").ok().flatten();
        if told.as_deref() != Some(version.as_str()) {
            let _ = state.db.set_setting("update_told", &version);
            notify(app, "An update is available", &format!("Version {version} is ready to install from Settings."));
        }
    }
}
