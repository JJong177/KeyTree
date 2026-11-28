use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{Manager, WebviewWindow};

#[cfg(target_os = "android")]
use tauri_plugin_keytree_android::KeyTreeAndroidExt;

const MAX_KEYFILE_BYTES: u64 = 1024 * 1024;
const MAX_VAULT_IMPORT_BYTES: u64 = 64 * 1024 * 1024;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformInfo {
    pub os: &'static str,
    pub is_mobile: bool,
    pub is_android: bool,
    pub native_argon2: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedVault {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub mtime_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileImportResult {
    pub cancelled: bool,
    pub path: Option<String>,
    pub name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileKeyfileResult {
    pub cancelled: bool,
    pub name: Option<String>,
    pub bytes: Option<Vec<u8>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileExportResult {
    pub cancelled: bool,
    pub display_name: Option<String>,
}

pub fn vaults_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("无法获取应用数据目录：{e}"))?;
    let dir = base.join("vaults");
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建密码库目录：{e}"))?;
    Ok(dir)
}

#[cfg(target_os = "android")]
fn temp_transfer_path(app: &tauri::AppHandle, prefix: &str) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_cache_dir()
        .or_else(|_| app.path().app_data_dir())
        .map_err(|e| format!("无法获取缓存目录：{e}"))?;
    let dir = base.join("transfer");
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建临时目录：{e}"))?;
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(dir.join(format!("{prefix}-{}-{seq}.tmp", std::process::id())))
}

/// Sanitize a user-provided vault name into a safe `.kdbx` filename stem.
pub fn sanitize_vault_stem(raw: &str) -> String {
    let leaf = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    let without_ext = if leaf.len() >= 5 && leaf[leaf.len() - 5..].eq_ignore_ascii_case(".kdbx") {
        &leaf[..leaf.len() - 5]
    } else {
        leaf
    };
    let cleaned: String = without_ext
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '_'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim_matches(['.', ' ', '_'])
        .chars()
        .take(64)
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "我的密码库".to_string()
    } else {
        cleaned
    }
}

pub fn allocate_unique_vault_path(dir: &Path, desired_name: &str) -> PathBuf {
    let stem = sanitize_vault_stem(desired_name);
    let mut candidate = dir.join(format!("{stem}.kdbx"));
    let mut index = 2u32;
    while candidate.exists() && index < 1000 {
        candidate = dir.join(format!("{stem}-{index}.kdbx"));
        index += 1;
    }
    candidate
}

#[tauri::command]
pub fn platform_info() -> PlatformInfo {
    #[cfg(target_os = "android")]
    let os = "android";
    #[cfg(target_os = "ios")]
    let os = "ios";
    #[cfg(target_os = "windows")]
    let os = "windows";
    #[cfg(target_os = "macos")]
    let os = "macos";
    #[cfg(target_os = "linux")]
    let os = "linux";
    #[cfg(not(any(
        target_os = "android",
        target_os = "ios",
        target_os = "windows",
        target_os = "macos",
        target_os = "linux"
    )))]
    let os = "other";

    PlatformInfo {
        os,
        is_mobile: cfg!(mobile),
        is_android: cfg!(target_os = "android"),
        native_argon2: true,
    }
}

#[tauri::command]
pub fn mobile_new_vault_path(app: tauri::AppHandle, name: String) -> Result<String, String> {
    let dir = vaults_dir(&app)?;
    let target = allocate_unique_vault_path(&dir, &name);
    Ok(target.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn mobile_list_managed_vaults(app: tauri::AppHandle) -> Result<Vec<ManagedVault>, String> {
    let dir = vaults_dir(&app)?;
    let mut result = Vec::new();
    let entries = fs::read_dir(&dir).map_err(|e| format!("读取密码库目录失败：{e}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !file_name.to_ascii_lowercase().ends_with(".kdbx") {
            continue;
        }
        if file_name.contains(".conflict-") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let name = file_name[..file_name.len() - 5].to_string();
        result.push(ManagedVault {
            path: path.to_string_lossy().into_owned(),
            name,
            size: meta.len(),
            mtime_ms,
        });
    }
    result.sort_by(|a, b| b.mtime_ms.cmp(&a.mtime_ms));
    Ok(result)
}

#[tauri::command]
pub async fn mobile_import_vault(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> Result<MobileImportResult, String> {
    crate::require_main_window(&window)?;
    #[cfg(target_os = "android")]
    {
        let tmp = temp_transfer_path(&app, "import-kdbx")?;
        let tmp_str = tmp.to_string_lossy().into_owned();
        let app_clone = app.clone();
        let picked = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .keytree_android()
                .pick_file_to_path(&tmp_str, MAX_VAULT_IMPORT_BYTES)
        })
        .await
        .map_err(|_| "导入文件失败".to_string())??;

        if picked.cancelled {
            let _ = fs::remove_file(&tmp);
            return Ok(MobileImportResult {
                cancelled: true,
                path: None,
                name: None,
            });
        }

        let header = fs::read(&tmp).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("读取导入文件失败：{e}")
        })?;
        if !crate::is_kdbx(&header) {
            let _ = fs::remove_file(&tmp);
            return Err("所选文件不是有效的 .kdbx 密码库".into());
        }

        let dir = vaults_dir(&app)?;
        let display = picked.display_name.unwrap_or_else(|| "vault.kdbx".into());
        let dest = allocate_unique_vault_path(&dir, &display);
        if let Err(err) = fs::rename(&tmp, &dest) {
            // Fallback across partitions (cache_dir vs files_dir)
            crate::write_file_synced(&dest, &header).map_err(|write_err| {
                let _ = fs::remove_file(&tmp);
                format!("保存导入库失败：{err}; {write_err}")
            })?;
            let _ = fs::remove_file(&tmp);
        }
        let name = dest
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("我的密码库")
            .to_string();
        Ok(MobileImportResult {
            cancelled: false,
            path: Some(dest.to_string_lossy().into_owned()),
            name: Some(name),
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, MAX_VAULT_IMPORT_BYTES, TEMP_COUNTER.load(Ordering::Relaxed));
        Err("仅支持 Android 端调用".into())
    }
}

#[tauri::command]
pub async fn mobile_pick_keyfile(
    window: WebviewWindow,
    app: tauri::AppHandle,
) -> Result<MobileKeyfileResult, String> {
    crate::require_main_window(&window)?;
    #[cfg(target_os = "android")]
    {
        let tmp = temp_transfer_path(&app, "pick-keyfile")?;
        let tmp_str = tmp.to_string_lossy().into_owned();
        let app_clone = app.clone();
        let picked = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .keytree_android()
                .pick_file_to_path(&tmp_str, MAX_KEYFILE_BYTES)
        })
        .await
        .map_err(|_| "读取密钥文件失败".to_string())??;

        if picked.cancelled {
            let _ = fs::remove_file(&tmp);
            return Ok(MobileKeyfileResult {
                cancelled: true,
                name: None,
                bytes: None,
            });
        }

        let bytes = fs::read(&tmp);
        let _ = fs::remove_file(&tmp);
        let bytes = bytes.map_err(|e| format!("读取密钥文件失败：{e}"))?;
        if bytes.is_empty() {
            return Err("密钥文件不能为空".into());
        }
        Ok(MobileKeyfileResult {
            cancelled: false,
            name: picked.display_name,
            bytes: Some(bytes),
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, MAX_KEYFILE_BYTES);
        Err("仅支持 Android 端调用".into())
    }
}

#[tauri::command]
pub async fn mobile_export_bytes(
    window: WebviewWindow,
    app: tauri::AppHandle,
    file_name: String,
    mime_type: String,
    bytes: Vec<u8>,
) -> Result<MobileExportResult, String> {
    crate::require_main_window(&window)?;
    #[cfg(target_os = "android")]
    {
        if bytes.len() as u64 > MAX_VAULT_IMPORT_BYTES {
            return Err("导出文件超过 64 MiB 上限".into());
        }
        let tmp = temp_transfer_path(&app, "export")?;
        crate::write_file_synced(&tmp, &bytes)?;
        let tmp_str = tmp.to_string_lossy().into_owned();
        let app_clone = app.clone();
        let res = tauri::async_runtime::spawn_blocking(move || {
            app_clone
                .keytree_android()
                .export_file_from_path(&tmp_str, &file_name, &mime_type)
        })
        .await
        .map_err(|_| "导出文件失败".to_string());
        let _ = fs::remove_file(&tmp);
        let exported = res??;
        Ok(MobileExportResult {
            cancelled: exported.cancelled,
            display_name: exported.display_name,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, file_name, mime_type, bytes);
        Err("仅支持 Android 端调用".into())
    }
}

#[cfg(test)]
mod tests {
    use super::{allocate_unique_vault_path, sanitize_vault_stem};

    #[test]
    fn sanitizes_traversal_and_illegal_filename_characters() {
        assert_eq!(sanitize_vault_stem("../../secret/my:vault?.kdbx"), "my_vault");
        assert_eq!(sanitize_vault_stem("   "), "我的密码库");
        assert_eq!(sanitize_vault_stem(".."), "我的密码库");
        assert_eq!(sanitize_vault_stem("工作账号.KDBX"), "工作账号");
    }

    #[test]
    fn allocates_non_colliding_vault_paths() {
        let dir = tempfile::tempdir().unwrap();
        let first = allocate_unique_vault_path(dir.path(), "Personal.kdbx");
        assert_eq!(first.file_name().unwrap().to_str().unwrap(), "Personal.kdbx");
        std::fs::write(&first, b"stub").unwrap();
        let second = allocate_unique_vault_path(dir.path(), "Personal");
        assert_eq!(second.file_name().unwrap().to_str().unwrap(), "Personal-2.kdbx");
    }
}
