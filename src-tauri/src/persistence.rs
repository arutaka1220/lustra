mod lifecycle;
pub(crate) mod preferences;
pub(crate) mod sessions;
mod sqlite;
pub(crate) mod thumbnails;

use serde_json::Value;
use sqlite::Database;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};
use tauri::{AppHandle, Manager};

const SESSIONS: &str = "sessions";
const LEGACY_SESSION_BACKUP: &str = "sessions.migration-backup.v1";
const PRE_UPDATE_SESSION_BACKUP: &str = "sessions.pre-update.json";
pub(crate) const SESSION_SNAPSHOT_VERSION: u64 = 3;
const METADATA_CORRECTIONS: &str = "metadata_corrections";
const MAX_THUMBNAIL_BYTES: usize = 256 * 1024;

// Session records and their derived cache share one writer to keep related updates ordered.
static STORAGE: Mutex<()> = Mutex::new(());
static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(0);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RestoredSessions {
    snapshot: Option<Value>,
    missing_paths: Vec<String>,
}

async fn with_storage<T: Send + 'static>(
    app: AppHandle,
    task: impl FnOnce(AppHandle, &Path) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = STORAGE.lock().map_err(|error| error.to_string())?;
        let data_dir = app
            .path()
            .app_data_dir()
            .map_err(|error| error.to_string())?;
        fs::create_dir_all(&data_dir).map_err(|error| error.to_string())?;
        task(app, &data_dir)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn database(data_dir: &Path) -> Result<Database, String> {
    Database::open(&data_dir.join("sessions.sqlite3"))
}

fn read_record(database: &Database, key: &str) -> Result<Option<Value>, String> {
    database
        .read(key)?
        .map(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))
        .transpose()
}

fn write_atomically(path: &Path, contents: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("Missing storage directory.")?;
    let sequence = NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(".write-{}-{sequence}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    let result = file.write_all(contents).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
pub(crate) use lifecycle::install_quit_menu;
pub(crate) use lifecycle::set_quit_menu_label;
pub(crate) use sessions::backup_sessions_before_update;
