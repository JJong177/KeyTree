use base64::Engine as _;
use serde::de::DeserializeOwned;
use tauri::{
    plugin::{PluginApi, PluginHandle},
    AppHandle, Runtime,
};

use crate::models::*;

#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "com.keytree.androidplugin";

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> Result<KeyTreeAndroid<R>, String> {
    #[cfg(target_os = "android")]
    let handle = api
        .register_android_plugin(PLUGIN_IDENTIFIER, "KeyTreeAndroidPlugin")
        .map_err(|e| format!("register android plugin failed: {e}"))?;
    #[cfg(not(target_os = "android"))]
    let handle = {
        let _ = api;
        return Err("ANDROID_ONLY".into());
    };
    Ok(KeyTreeAndroid(handle))
}

pub struct KeyTreeAndroid<R: Runtime>(PluginHandle<R>);

impl<R: Runtime> KeyTreeAndroid<R> {
    pub fn keystore_encrypt(&self, alias: &str, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        let b64 = base64::engine::general_purpose::STANDARD.encode(plaintext);
        let resp: KeystoreEncryptResponse = self
            .0
            .run_mobile_plugin(
                "keystoreEncrypt",
                KeystoreEncryptRequest {
                    alias: alias.to_string(),
                    plaintext_b64: b64,
                },
            )
            .map_err(|e| format!("KEYSTORE_ENCRYPT_FAILED: {e}"))?;
        base64::engine::general_purpose::STANDARD
            .decode(resp.ciphertext_b64)
            .map_err(|_| "KEYSTORE_ENCRYPT_FAILED".into())
    }

    pub fn keystore_decrypt(&self, alias: &str, ciphertext: &[u8]) -> Result<Vec<u8>, String> {
        let b64 = base64::engine::general_purpose::STANDARD.encode(ciphertext);
        let resp: KeystoreDecryptResponse = self
            .0
            .run_mobile_plugin(
                "keystoreDecrypt",
                KeystoreDecryptRequest {
                    alias: alias.to_string(),
                    ciphertext_b64: b64,
                },
            )
            .map_err(|e| format!("KEYSTORE_DECRYPT_FAILED: {e}"))?;
        base64::engine::general_purpose::STANDARD
            .decode(resp.plaintext_b64)
            .map_err(|_| "KEYSTORE_DECRYPT_FAILED".into())
    }

    pub fn keystore_delete(&self, alias: &str) -> Result<(), String> {
        self.0
            .run_mobile_plugin::<serde_json::Value>(
                "keystoreDelete",
                KeystoreDeleteRequest {
                    alias: alias.to_string(),
                },
            )
            .map(|_| ())
            .map_err(|e| format!("KEYSTORE_DELETE_FAILED: {e}"))
    }

    pub fn biometric_status(&self) -> String {
        self.0
            .run_mobile_plugin::<BiometricStatusResponse>("biometricStatus", serde_json::json!({}))
            .map(|r| r.status)
            .unwrap_or_else(|_| "error".into())
    }

    pub fn biometric_verify(&self, title: &str, subtitle: Option<&str>) -> bool {
        self.0
            .run_mobile_plugin::<BiometricVerifyResponse>(
                "biometricVerify",
                BiometricVerifyRequest {
                    title: title.to_string(),
                    subtitle: subtitle.map(str::to_string),
                },
            )
            .map(|r| r.verified)
            .unwrap_or(false)
    }

    pub fn copy_secret(
        &self,
        text: &str,
        clear_after_ms: Option<u64>,
    ) -> Result<CopySecretResponse, String> {
        self.0
            .run_mobile_plugin(
                "copySecret",
                CopySecretRequest {
                    text: text.to_string(),
                    clear_after_ms,
                },
            )
            .map_err(|e| format!("CLIPBOARD_WRITE_FAILED: {e}"))
    }

    pub fn clear_secret_clipboard(&self) -> Result<bool, String> {
        self.0
            .run_mobile_plugin::<ClearClipboardResponse>(
                "clearSecretClipboard",
                serde_json::json!({}),
            )
            .map(|r| r.cleared)
            .map_err(|e| format!("CLIPBOARD_CLEAR_FAILED: {e}"))
    }

    pub fn set_screenshot_protection(&self, enable: bool) -> Result<(), String> {
        self.0
            .run_mobile_plugin::<serde_json::Value>(
                "setScreenshotProtection",
                ScreenshotProtectionRequest { enable },
            )
            .map(|_| ())
            .map_err(|e| format!("SCREENSHOT_PROTECTION_FAILED: {e}"))
    }

    pub fn open_url(&self, url: &str) -> Result<(), String> {
        self.0
            .run_mobile_plugin::<serde_json::Value>(
                "openUrl",
                OpenUrlRequest {
                    url: url.to_string(),
                },
            )
            .map(|_| ())
            .map_err(|e| format!("打开链接失败：{e}"))
    }

    pub fn pick_file_to_path(
        &self,
        dest_path: &str,
        max_bytes: u64,
    ) -> Result<PickFileToPathResponse, String> {
        self.0
            .run_mobile_plugin(
                "pickFileToPath",
                PickFileToPathRequest {
                    dest_path: dest_path.to_string(),
                    max_bytes,
                },
            )
            .map_err(|e| format!("选择文件失败：{e}"))
    }

    pub fn export_file_from_path(
        &self,
        src_path: &str,
        file_name: &str,
        mime_type: &str,
    ) -> Result<ExportFileFromPathResponse, String> {
        self.0
            .run_mobile_plugin(
                "exportFileFromPath",
                ExportFileFromPathRequest {
                    src_path: src_path.to_string(),
                    file_name: file_name.to_string(),
                    mime_type: mime_type.to_string(),
                },
            )
            .map_err(|e| format!("导出文件失败：{e}"))
    }
}
