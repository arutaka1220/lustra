mod export;
mod fonts;
mod metadata;
mod persistence;
mod updates;

/// Developer-only entry point for explicit shared-renderer baseline cases.
pub fn render_export_core_example(
    source: std::path::PathBuf,
    job_json: &str,
    settings_json: &str,
) -> Result<Vec<u8>, String> {
    export::render_export_core_example(source, job_json, settings_json)
}

use std::path::Path;
use tauri::Manager;
use tauri_plugin_fs::FsExt;

fn is_supported_photo_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "jpg" | "jpeg" | "png" | "webp"
            )
        })
        .unwrap_or(false)
}

#[tauri::command]
fn allow_photo_paths(app: tauri::AppHandle, paths: Vec<String>) -> Result<(), String> {
    for path in paths {
        let image_path = Path::new(&path);
        if !is_supported_photo_path(image_path) || !image_path.is_file() {
            continue;
        }
        app.asset_protocol_scope()
            .allow_file(image_path)
            .map_err(|error| error.to_string())?;
        app.fs_scope()
            .allow_file(image_path)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn allow_photo_directory(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let directory = Path::new(&path);
    if !directory.is_dir() {
        return Err("The selected photo folder is unavailable.".to_owned());
    }
    app.asset_protocol_scope()
        .allow_directory(directory, false)
        .map_err(|error| error.to_string())?;
    app.fs_scope()
        .allow_directory(directory, false)
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
fn set_native_menu_label(app: tauri::AppHandle, quit_label: String) -> Result<(), String> {
    persistence::set_quit_menu_label(&app, &quit_label).map_err(|error| error.to_string())
}

#[tauri::command]
async fn read_photo_metadata(
    app: tauri::AppHandle,
    path: String,
) -> Result<metadata::MetadataReadResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let image_path = Path::new(&path);
        if !app.fs_scope().is_allowed(image_path)
            && !app.asset_protocol_scope().is_allowed(image_path)
        {
            return Err("This photo was not selected through Lustra.".to_owned());
        }
        Ok(metadata::read_photo_metadata_file(image_path))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .setup(|app| {
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            app.manage(updates::PendingUpdate::default());
            #[cfg(target_os = "macos")]
            persistence::install_quit_menu(app)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            allow_photo_paths,
            allow_photo_directory,
            set_native_menu_label,
            read_photo_metadata,
            fonts::list_font_families,
            persistence::sessions::load_sessions,
            persistence::sessions::save_sessions,
            persistence::preferences::load_preferences,
            persistence::preferences::save_preferences,
            persistence::preferences::read_metadata_corrections,
            persistence::preferences::write_metadata_corrections,
            persistence::thumbnails::load_session_thumbnail,
            persistence::thumbnails::save_session_thumbnail,
            persistence::thumbnails::thumbnail_cache_size,
            persistence::thumbnails::clear_thumbnail_cache,
            export::get_export_capabilities,
            export::destination::choose_export_destination,
            export::destination::check_export_destination,
            export::worker::begin_export,
            export::worker::cancel_export,
            updates::fetch_update,
            updates::download_update,
            updates::install_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Lustra");
}
