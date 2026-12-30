use std::fs;
use std::io::Write;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::Serialize;

pub fn atomic_write_bytes(target_path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        ".tmp.{}.{}",
        target_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file"),
        uuid::Uuid::new_v4()
    );
    let tmp_path = target_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(tmp_name);

    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&tmp_path)?;
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(err) = written.and_then(|_| fs::rename(&tmp_path, target_path)) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

pub fn atomic_write_json<T: Serialize>(target_path: &Path, value: &T) -> anyhow::Result<()> {
    let payload = serde_json::to_vec_pretty(value)?;
    atomic_write_bytes(target_path, &payload)?;
    Ok(())
}

pub fn read_json_or_default<T: DeserializeOwned>(target_path: &Path, default_fn: impl FnOnce() -> T) -> T {
    let Ok(bytes) = fs::read(target_path) else {
        return default_fn();
    };
    match serde_json::from_slice::<T>(&bytes) {
        Ok(parsed) => parsed,
        Err(_) => {
            if let Some(ext) = target_path.extension().and_then(|s| s.to_str()) {
                let quarantine = target_path.with_extension(format!("{ext}.corrupt"));
                let _ = fs::rename(target_path, quarantine);
            }
            default_fn()
        }
    }
}
