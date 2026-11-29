use super::{
    output::{file_identity, write_new, TemporaryOutput},
    RUN_SEQUENCE,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Mutex},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

static DESTINATION: Mutex<Option<DestinationGrant>> = Mutex::new(None);

#[derive(Deserialize, Serialize)]
struct DestinationGrant {
    path: PathBuf,
    identity: (u64, u64),
}

fn grant_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|directory| directory.join("export-destination.json"))
}

fn save_grant(app: &AppHandle, grant: &DestinationGrant) -> io::Result<()> {
    let path = grant_path(app)
        .ok_or_else(|| io::Error::other("Application data directory unavailable"))?;
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid application data directory"))?;
    fs::create_dir_all(directory)?;
    let nonce = RUN_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temporary = directory.join(format!(
        "export-destination-{}-{nonce}.tmp",
        std::process::id()
    ));
    let metadata = write_new(&temporary, &serde_json::to_vec(grant)?)?;
    let temporary = TemporaryOutput::new(temporary, &metadata);
    fs::rename(&temporary.path, path)
}

#[tauri::command]
pub async fn choose_export_destination(
    app: AppHandle,
    default_path: Option<PathBuf>,
    title: Option<String>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app
            .dialog()
            .file()
            .set_title(title.as_deref().unwrap_or("Choose export folder"));
        if let Some(path) = default_path.filter(|path| path.is_dir()) {
            dialog = dialog.set_directory(path);
        }
        let Some(selected) = dialog.blocking_pick_folder() else {
            return Ok(None);
        };
        let path = selected.into_path().map_err(|error| error.to_string())?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        let displayed_path = path
            .to_str()
            .ok_or("The destination path is not valid UTF-8.")?
            .to_owned();
        let metadata = path.metadata().map_err(|error| error.to_string())?;
        let grant = DestinationGrant {
            path,
            identity: file_identity(&metadata),
        };
        let mut destination = DESTINATION.lock().map_err(|error| error.to_string())?;
        let _ = save_grant(&app, &grant);
        *destination = Some(grant);
        Ok(Some(displayed_path))
    })
    .await
    .map_err(|error| error.to_string())?
}

pub(super) fn authorized_destination(app: &AppHandle, path: &Path) -> Option<PathBuf> {
    let resolved = path.canonicalize().ok()?;
    let metadata = resolved.metadata().ok()?;
    let mut stored = DESTINATION.lock().ok()?;
    if stored.is_none() {
        let path = grant_path(app)?;
        let bytes = fs::read(path).ok()?;
        *stored = serde_json::from_slice(&bytes).ok();
    }
    let grant = stored.as_ref()?;
    (metadata.is_dir() && grant.path == resolved && grant.identity == file_identity(&metadata))
        .then_some(resolved)
}

#[tauri::command]
pub fn check_export_destination(app: AppHandle, destination: PathBuf) -> bool {
    authorized_destination(&app, &destination).is_some()
}
