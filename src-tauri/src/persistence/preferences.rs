use super::{database, read_record, with_storage, write_atomically, METADATA_CORRECTIONS};
use serde_json::{Map, Value};
use std::{fs, io, path::Path, path::PathBuf};
use tauri::AppHandle;

#[tauri::command]
pub(crate) async fn read_metadata_corrections(app: AppHandle) -> Result<Option<Value>, String> {
    with_storage(app, |_app, data_dir| {
        read_record(&database(data_dir)?, METADATA_CORRECTIONS)
    })
    .await
}

#[tauri::command]
pub(crate) async fn write_metadata_corrections(app: AppHandle, value: Value) -> Result<(), String> {
    with_storage(app, move |_app, data_dir| {
        let serialized = serde_json::to_string(&value).map_err(|error| error.to_string())?;
        database(data_dir)?.write(METADATA_CORRECTIONS, &serialized)
    })
    .await
}

fn preference_file(data_dir: &Path) -> PathBuf {
    data_dir.join("preferences.json")
}

fn preferences(data_dir: &Path) -> Result<Map<String, Value>, String> {
    match fs::read(preference_file(data_dir)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub(crate) async fn load_preferences(app: AppHandle, key: String) -> Result<Option<Value>, String> {
    with_storage(app, move |_app, data_dir| {
        Ok(preferences(data_dir)?.remove(&key))
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_preferences(
    app: AppHandle,
    key: String,
    value: Value,
) -> Result<(), String> {
    with_storage(app, move |_app, data_dir| {
        let mut preferences = preferences(data_dir)?;
        preferences.insert(key, value);
        let serialized =
            serde_json::to_vec_pretty(&preferences).map_err(|error| error.to_string())?;
        write_atomically(&preference_file(data_dir), &serialized)
    })
    .await
}
