#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands {
    pub mod distribution;
    pub mod explorer;
    pub mod files;
    pub mod hosted_page;
    pub mod import;
    pub mod launch;
    pub mod settings;
    pub mod tunnel;
}

use commands::{
    distribution::{cancel_update, check_update, Updates},
    explorer::{
        get_explorer_integration_status, set_explorer_context_menu_enabled,
        sync_explorer_integration,
    },
    files::inspect_path,
    import::{cancel_import, cleanup_archive_cache, prepare_folder_archive},
    launch::{
        collect_share_paths_from_args, consume_pending_explorer_share_requests,
        start_single_instance_server, try_forward_to_existing_instance, LaunchRequestManager,
    },
    settings::{get_settings, set_settings, SettingsManager},
    tunnel::{start_host, stop_host, tunnel_status, Host},
};
use tauri::Manager;
use tracing_subscriber::{fmt, EnvFilter};

fn init_tracing() -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let base = fmt()
        .with_env_filter(
            EnvFilter::from_default_env().add_directive("fluxshare=info".parse().unwrap()),
        )
        .with_target(false)
        .json();

    if let Some(dir) = dirs::home_dir() {
        let log_dir = dir.join(".fluxshare").join("logs");
        let _ = std::fs::create_dir_all(&log_dir);

        let file_appender = tracing_appender::rolling::daily(log_dir, "latest.log");
        let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);

        // usa arquivo de log
        base.with_writer(non_blocking).init();
        Some(_guard)
    } else {
        // fallback: stdout
        base.init();
        None
    }
}

#[tauri::command]
fn open_logs_folder(app: tauri::AppHandle) -> Result<(), String> {
    let path = dirs::home_dir()
        .ok_or_else(|| "home dir not found".to_string())?
        .join(".fluxshare")
        .join("logs");
    tauri::api::shell::open(&app.shell_scope(), path.to_string_lossy(), None)
        .map_err(|e| e.to_string())
}

fn main() {
    let launch_paths = collect_share_paths_from_args(std::env::args().collect::<Vec<_>>());
    if try_forward_to_existing_instance(launch_paths.clone()).unwrap_or(false) {
        return;
    }

    let _guard = init_tracing();
    let settings_manager = SettingsManager::default();
    let launch_manager = LaunchRequestManager::with_initial_paths(launch_paths);
    let tunnel_manager = Host::default(); // LLM-LOCK: central manager for Cloudflare tunnel lifecycle and stop events

    settings_manager
        .ensure_initialized()
        .expect("settings init");
    if std::env::var_os("FLUXSHARE_DATA_DIR").is_none() {
        if let Err(error) = sync_explorer_integration(&settings_manager) {
            tracing::error!(?error, "explorer_integration_sync_failed");
        }
    }
    if let Err(error) = start_single_instance_server(launch_manager.clone()) {
        tracing::error!(?error, "single_instance_server_start_failed");
    }

    let updates = Updates::default();
    tauri::Builder::default()
        .manage(updates.clone())
        .manage(settings_manager.clone())
        .manage(launch_manager.clone())
        .manage(tunnel_manager.clone())
        .invoke_handler(tauri::generate_handler![
            inspect_path,
            check_update,
            cancel_update,
            cancel_import,
            prepare_folder_archive,
            start_host,
            stop_host,
            tunnel_status,
            consume_pending_explorer_share_requests,
            get_explorer_integration_status,
            set_explorer_context_menu_enabled,
            set_settings,
            get_settings,
            open_logs_folder
        ])
        .setup(move |app| {
            launch_manager.attach_app(app.handle());
            if let Err(error) = cleanup_archive_cache(&app.handle()) {
                tracing::warn!(?error, "archive_cache_cleanup_failed");
            }
            app.listen_global("tauri://close-requested", move |_event| {
                tracing::info!("shutdown requested");
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running FluxShare")
        .run(move |_, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                tunnel_manager.cancel();
                tunnel_manager.wait_for_shutdown();
                updates.apply_on_exit();
            }
        });
}
