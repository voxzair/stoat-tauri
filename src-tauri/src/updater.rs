//! Background auto-update for Windows builds.
//!
//! The update endpoint is configured in tauri.conf.json under plugins.updater
//! (deployments can override it in the gitignored platform config
//! tauri.<platform>.conf.json). On startup the app checks the endpoint,
//! downloads a newer signed installer if available and installs it in passive
//! mode (small NSIS progress window, no interaction).
//!
//! On Windows, download_and_install exits the process after launching the
//! updater installer, and the NSIS installer relaunches the app afterwards
//! (restart_after_install defaults to true), so there is no explicit restart
//! call here.

use tauri::AppHandle;
use tauri_plugin_updater::UpdaterExt;

/// Spawns a background task that checks for, downloads and installs an update.
///
/// This is deliberately fire-and-forget and non-fatal: an unreachable update
/// server or a failed check must never block the app from starting.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let updater = match app.updater() {
            Ok(updater) => updater,
            Err(err) => {
                eprintln!("[updater] init failed: {err}");
                return;
            }
        };

        let update = match updater.check().await {
            Ok(update) => update,
            Err(err) => {
                eprintln!("[updater] check failed: {err}");
                return;
            }
        };

        let Some(update) = update else {
            return; // already up to date
        };

        eprintln!("[updater] downloading v{}...", update.version);
        if let Err(err) = update
            .download_and_install(|_chunk, _total| {}, || {})
            .await
        {
            eprintln!("[updater] install failed: {err}");
        }
        // On Windows this line is never reached on success: the installer exits
        // the process and relaunches the updated app itself.
    });
}
