// 应用设置（自 lib.rs 拆分，v1.5.13）
use crate::state::{lock_state, AppState};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::State;


// ── 远程更新源（可选联网：URL 留空 = 永不请求）──────────
/// 官方更新源（Gitee 仓库 raw）。settings.json 不存在时默认启用；
/// 用户在设置里清空并保存 = 关闭联网检查。
pub(crate) const DEFAULT_UPDATE_URL: &str =
    "https://gitee.com/bestgy2022/tiny-notebook/raw/master/updates/update.json";


#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AppSettings {
    pub(crate) update_url: String,
    pub(crate) theme: String,
    pub(crate) font_size: u32,
    pub(crate) capture_protect: bool,
    pub(crate) auto_lock_minutes: u32,
}


pub(crate) fn settings_path(state: &AppState) -> PathBuf {
    state.throttle_path.with_file_name("settings.json")
}


pub(crate) fn load_settings(state: &AppState) -> AppSettings {
    std::fs::read_to_string(settings_path(state))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}


#[tauri::command]
pub fn get_settings(state: State<'_, Mutex<AppState>>) -> serde_json::Value {
    let s = lock_state(&state);
    let fresh = !settings_path(&s).exists();
    // default_url：官方更新源单一来源（债务-3），前端不再硬编码
    serde_json::json!({ "settings": load_settings(&s), "fresh": fresh,
                        "default_url": AppSettings::default().update_url })
}


/// 增量更新设置并立即落盘（前端改动即调用，无需保存按钮）
#[tauri::command]
pub fn set_settings(
    patch: serde_json::Value,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let s = lock_state(&state);
    let mut cur = load_settings(&s);
    if let Some(v) = patch.get("updateUrl").and_then(|x| x.as_str()) {
        let v = v.trim().to_string();
        if !v.is_empty() && !v.starts_with("https://") {
            return Err("更新源必须以 https:// 开头（明文源可被中间人投毒，已禁止）".into());
        }
        cur.update_url = v;
    }
    if let Some(v) = patch.get("theme").and_then(|x| x.as_str()) {
        if ["dark", "light", "warm", "contrast"].contains(&v) {
            cur.theme = v.to_string();
        }
    }
    if let Some(v) = patch.get("fontSize").and_then(|x| x.as_u64()) {
        cur.font_size = (v as u32).clamp(12, 26);
    }
    if let Some(v) = patch.get("captureProtect").and_then(|x| x.as_bool()) {
        cur.capture_protect = v;
    }
    if let Some(v) = patch.get("autoLockMinutes").and_then(|x| x.as_u64()) {
        cur.auto_lock_minutes = (v as u32).min(120); // 0 = 关闭自动锁定
    }
    let json = serde_json::to_string(&cur).map_err(|e| e.to_string())?;
    std::fs::write(settings_path(&s), json).map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(&cur).map_err(|e| e.to_string())?)
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            update_url: DEFAULT_UPDATE_URL.to_string(),
            theme: "dark".to_string(),
            font_size: 14,
            capture_protect: true,
            auto_lock_minutes: 5,
        }
    }
}
