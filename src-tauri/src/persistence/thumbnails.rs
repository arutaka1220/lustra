use super::{database, read_record, with_storage, write_atomically, MAX_THUMBNAIL_BYTES, SESSIONS};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};
use tauri::AppHandle;

fn cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("recent-session-thumbnails")
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn thumbnail_path(data_dir: &Path, session_id: &str) -> Result<PathBuf, String> {
    if !valid_session_id(session_id) {
        return Err("Invalid session identifier.".into());
    }
    Ok(cache_dir(data_dir).join(format!("{session_id}.jpg")))
}

fn cache_entries(data_dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    match fs::read_dir(cache_dir(data_dir)) {
        Ok(entries) => entries.collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

fn recent_ids(snapshot: &Value) -> impl Iterator<Item = &str> {
    snapshot
        .get("recent")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|session| session.get("id"))
        .filter_map(Value::as_str)
}

pub(super) fn prune_thumbnails(data_dir: &Path, snapshot: &Value) -> io::Result<()> {
    let ids: BTreeSet<_> = recent_ids(snapshot).collect();
    for entry in cache_entries(data_dir)? {
        let path = entry.path();
        let id = path.file_stem().and_then(|stem| stem.to_str());
        if path.extension().is_some_and(|extension| extension == "jpg")
            && id.is_some_and(|id| valid_session_id(id) && !ids.contains(id))
        {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn load_session_thumbnail(
    app: AppHandle,
    session_id: String,
) -> Result<Option<Vec<u8>>, String> {
    with_storage(app, move |_app, data_dir| {
        match fs::read(thumbnail_path(data_dir, &session_id)?) {
            Ok(bytes) if bytes.len() <= MAX_THUMBNAIL_BYTES => Ok(Some(bytes)),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    })
    .await
}

#[tauri::command]
pub(crate) async fn save_session_thumbnail(
    app: AppHandle,
    session_id: String,
    bytes: Vec<u8>,
) -> Result<(), String> {
    with_storage(app, move |_app, data_dir| {
        if bytes.len() > MAX_THUMBNAIL_BYTES || !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            return Err("Invalid session thumbnail.".into());
        }
        let snapshot = read_record(&database(data_dir)?, SESSIONS)?;
        if snapshot
            .as_ref()
            .is_some_and(|snapshot| recent_ids(snapshot).any(|id| id == session_id))
        {
            fs::create_dir_all(cache_dir(data_dir)).map_err(|error| error.to_string())?;
            write_atomically(&thumbnail_path(data_dir, &session_id)?, &bytes)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) async fn thumbnail_cache_size(app: AppHandle) -> Result<u64, String> {
    with_storage(app, |_app, data_dir| {
        cache_entries(data_dir)
            .and_then(|entries| {
                entries
                    .iter()
                    .try_fold(0, |total, entry| Ok(total + entry.metadata()?.len()))
            })
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub(crate) async fn clear_thumbnail_cache(app: AppHandle) -> Result<(), String> {
    with_storage(app, |_app, data_dir| {
        match fs::remove_dir_all(cache_dir(data_dir)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    })
    .await
}
