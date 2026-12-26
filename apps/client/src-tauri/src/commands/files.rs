use serde::Serialize;
use std::{fs, path::PathBuf};
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathInfo {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}

fn canonical_path(path: &str) -> Result<PathBuf, String> {
    fs::canonicalize(path).map_err(|error| format!("failed to resolve path {path}: {error}"))
}

fn build_path_info(path: &str) -> Result<PathInfo, String> {
    let canonical = canonical_path(path)?;
    let metadata = fs::metadata(&canonical).map_err(|error| {
        format!(
            "failed to read metadata for {}: {error}",
            canonical.display()
        )
    })?;
    let name = canonical
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| canonical.to_string_lossy().to_string());

    Ok(PathInfo {
        path: canonical.to_string_lossy().to_string(),
        name,
        size: metadata.len(),
        is_dir: metadata.is_dir(),
    })
}

#[tauri::command]
pub fn inspect_path(path: String) -> Result<PathInfo, String> {
    build_path_info(&path)
}
