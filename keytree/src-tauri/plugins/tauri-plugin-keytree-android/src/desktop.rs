use serde::de::DeserializeOwned;
use tauri::{plugin::PluginApi, AppHandle, Runtime};

use crate::models::*;

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> Result<KeyTreeAndroid<R>, String> {
    Ok(KeyTreeAndroid(app.clone()))
}

pub struct KeyTreeAndroid<R: Runtime>(AppHandle<R>);

impl<R: Runtime> KeyTreeAndroid<R> {
    pub fn keystore_encrypt(&self, _alias: &str, _plaintext: &[u8]) -> Result<Vec<u8>, String> {
        Err("ANDROID_ONLY".into())
    }

    pub fn keystore_decrypt(&self, _alias: &str, _ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        Err("ANDROID_ONLY".into())
    }

    pub fn keystore_delete(&self, _alias: &str) -> Result<(), String> {
        Ok(())
    }

    pub fn biometric_status(&self) -> String {
        "unavailable".into()
    }

    pub fn biometric_verify(&self, _title: &str, _subtitle: Option<&str>) -> bool {
        false
    }

    pub fn copy_secret(
        &self,
        _text: &str,
        _clear_after_ms: Option<u64>,
    ) -> Result<CopySecretResponse, String> {
        Err("ANDROID_ONLY".into())
    }

    pub fn clear_secret_clipboard(&self) -> Result<bool, String> {
        Ok(false)
    }

    pub fn set_screenshot_protection(&self, _enable: bool) -> Result<(), String> {
        Ok(())
    }

    pub fn open_url(&self, _url: &str) -> Result<(), String> {
        Err("ANDROID_ONLY".into())
    }

    pub fn pick_file_to_path(
        &self,
        _dest_path: &str,
        _max_bytes: u64,
    ) -> Result<PickFileToPathResponse, String> {
        Err("ANDROID_ONLY".into())
    }

    pub fn export_file_from_path(
        &self,
        _src_path: &str,
        _file_name: &str,
        _mime_type: &str,
    ) -> Result<ExportFileFromPathResponse, String> {
        Err("ANDROID_ONLY".into())
    }
}
