/// 小小记录本 - Tauri 应用核心
/// IPC 命令层：连接前端 UI 与 Rust 加密/认证后端
mod auth;
mod crypto;
mod secure_mem;

use auth::AuthManager;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::State;
use zeroize::Zeroize;

// ── 应用状态 ──────────────────────────────────────────
struct AppState {
    /// 主密码库路径（与 EXE 同目录）
    vault_path: PathBuf,
    /// 备份路径（%LOCALAPPDATA%\PasswordNote\）
    backup_path: PathBuf,
    /// 节流文件路径（%LOCALAPPDATA%\PasswordNote\，防止通过删文件绕过锁定）
    throttle_path: PathBuf,
    /// 解锁后暂存主密码（用于自动保存），锁定/退出时 zeroize
    master_password: Option<String>,
    /// 当前解密后的明文内容
    content: Option<String>,
}

impl AppState {
    fn new() -> Self {
        // 备份 + 节流始终放 AppData（安全隔离）
        let data_dir = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("PasswordNote");
        let _ = std::fs::create_dir_all(&data_dir);

        // 主密码库：优先放 EXE 同目录
        let vault_path = if let Ok(exe) = std::env::current_exe() {
            if let Some(exe_dir) = exe.parent() {
                let candidate = exe_dir.join("vault.pwbook");
                // 检查 EXE 目录是否可写
                let test_file = exe_dir.join(".pwbook_write_test");
                if std::fs::write(&test_file, b"").is_ok() {
                    let _ = std::fs::remove_file(&test_file);
                    candidate
                } else {
                    // EXE 目录不可写（如 Program Files），回退到 AppData
                    data_dir.join("vault.pwbook")
                }
            } else {
                data_dir.join("vault.pwbook")
            }
        } else {
            data_dir.join("vault.pwbook")
        };

        Self {
            vault_path,
            backup_path: data_dir.join("vault.pwbook.bak"),
            throttle_path: data_dir.join("throttle.json"),
            master_password: None,
            content: None,
        }
    }

    fn lock(&mut self) {
        if let Some(ref mut pw) = self.master_password {
            pw.zeroize();
        }
        self.master_password = None;
        if let Some(ref mut c) = self.content {
            c.zeroize();
        }
        self.content = None;
    }
}

// ── IPC 返回类型 ──────────────────────────────────────
#[derive(serde::Serialize)]
struct ThrottleStatus {
    locked: bool,
    remaining_seconds: u64,
    remaining_attempts: u32,
}

// ── Tauri 命令 ────────────────────────────────────────

/// 检查密码库是否已存在（首次 vs 日常）
#[tauri::command]
fn vault_exists(state: State<'_, Mutex<AppState>>) -> bool {
    let s = state.lock().unwrap();
    s.vault_path.exists()
}

/// 获取密码库路径（前端显示用）
#[tauri::command]
fn get_vault_path(state: State<'_, Mutex<AppState>>) -> String {
    let s = state.lock().unwrap();
    s.vault_path.display().to_string()
}

/// 首次创建密码库
#[tauri::command]
fn create_vault(
    password: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    // 密码强度校验
    auth::AuthManager::check_strength(&password)?;

    let mut s = state.lock().unwrap();
    crypto::create_empty_vault(&s.vault_path, &password)?;

    // 创建成功后直接进入编辑状态
    s.master_password = Some(password.clone());
    s.content = Some(String::new());

    // 重置节流
    let mut auth_mgr = AuthManager::new(&s.throttle_path);
    auth_mgr.reset();

    Ok("密码库创建成功".into())
}

/// 解锁密码库
#[tauri::command]
fn unlock(
    password: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    let mut s = state.lock().unwrap();

    // 检查节流
    let mut auth_mgr = AuthManager::new(&s.throttle_path);
    if auth_mgr.is_locked() {
        let secs = auth_mgr.remaining_lockout();
        return Err(format!("已锁定，请 {} 秒后重试", secs));
    }

    // 尝试解密
    match crypto::decrypt_file(&s.vault_path, &password) {
        Ok(plaintext) => {
            auth_mgr.reset();

            // 自动备份：每次解锁时保存上一份快照到 AppData（覆盖式）
            let _ = std::fs::copy(&s.vault_path, &s.backup_path);

            s.master_password = Some(password.clone());
            s.content = Some(plaintext.clone());
            Ok(plaintext)
        }
        Err(e) => {
            auth_mgr.record_failure();
            let remaining = auth_mgr.remaining_attempts();
            if auth_mgr.is_locked() {
                Err(format!("错误次数过多，已锁定 10 分钟"))
            } else {
                Err(format!("{}（剩余 {} 次机会）", e, remaining))
            }
        }
    }
}

/// 保存内容（加密写盘）
#[tauri::command]
fn save_content(
    content: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    let mut s = state.lock().unwrap();
    let pw = s
        .master_password
        .as_ref()
        .ok_or("未解锁，无法保存")?
        .clone();

    // 内容未变则跳过
    if let Some(ref old) = s.content {
        if *old == content {
            return Ok("unchanged".into());
        }
    }

    crypto::encrypt_and_save(&s.vault_path, &pw, &content)?;
    s.content = Some(content);
    Ok("saved".into())
}

/// 获取当前内容（已解锁时）
#[tauri::command]
fn get_content(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let s = state.lock().unwrap();
    s.content.clone().ok_or("未解锁".into())
}

/// 是否已解锁
#[tauri::command]
fn is_unlocked(state: State<'_, Mutex<AppState>>) -> bool {
    let s = state.lock().unwrap();
    s.master_password.is_some()
}

/// 手动锁定（清内存）
#[tauri::command]
fn lock_vault(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = state.lock().unwrap();
    s.lock();
    Ok("已锁定".into())
}

/// 获取节流状态
#[tauri::command]
fn get_throttle_status(state: State<'_, Mutex<AppState>>) -> ThrottleStatus {
    let s = state.lock().unwrap();
    let mut auth_mgr = AuthManager::new(&s.throttle_path);
    let locked = auth_mgr.is_locked();
    ThrottleStatus {
        locked,
        remaining_seconds: auth_mgr.remaining_lockout(),
        remaining_attempts: auth_mgr.remaining_attempts(),
    }
}

/// 校验密码强度（设置页实时反馈）
#[tauri::command]
fn check_password_strength(password: String) -> Result<String, String> {
    auth::AuthManager::check_strength(&password)?;
    Ok("ok".into())
}

/// 获取应用信息（路径）
#[tauri::command]
fn get_app_info(state: State<'_, Mutex<AppState>>) -> AppInfo {
    let s = state.lock().unwrap();
    AppInfo {
        vault_path: s.vault_path.display().to_string(),
        backup_path: s.backup_path.display().to_string(),
    }
}

#[derive(serde::Serialize)]
struct AppInfo {
    vault_path: String,
    backup_path: String,
}

/// 是否存在备份文件
#[tauri::command]
fn has_backup(state: State<'_, Mutex<AppState>>) -> bool {
    let s = state.lock().unwrap();
    s.backup_path.exists()
}

/// 从备份恢复（用当前主密码解密备份文件）
#[tauri::command]
fn restore_backup(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = state.lock().unwrap();
    if !s.backup_path.exists() {
        return Err("没有可用的备份".into());
    }
    let pw = s
        .master_password
        .as_ref()
        .ok_or("未解锁，无法恢复")?
        .clone();

    // 尝试用当前密码解密备份
    let content = crypto::decrypt_file(&s.backup_path, &pw)
        .map_err(|_| "备份文件无法解密（密码可能已变更）".to_string())?;

    // 覆盖当前 vault
    std::fs::copy(&s.backup_path, &s.vault_path)
        .map_err(|e| format!("恢复失败: {e}"))?;

    s.content = Some(content.clone());
    Ok(content)
}

// ── 迁移包 ────────────────────────────────────────────

/// 简易 base64 编码
fn b64_encode(data: &[u8]) -> String {
    use std::fmt::Write;
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        let _ = write!(out, "{}", CHARS[(n >> 18) as usize & 63] as char);
        let _ = write!(out, "{}", CHARS[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            let _ = write!(out, "{}", CHARS[(n >> 6) as usize & 63] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            let _ = write!(out, "{}", CHARS[n as usize & 63] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 简易 base64 解码
fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    fn val(c: u8) -> Result<u32, String> {
        match c {
            b'A'..=b'Z' => Ok((c - b'A') as u32),
            b'a'..=b'z' => Ok((c - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((c - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("非法 base64 字符: {}", c as char)),
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|&b| b != b'=' && b != b'\n' && b != b'\r').collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let n = chunk.iter().enumerate().try_fold(0u32, |acc, (i, &c)| {
            val(c).map(|v| acc | (v << (18 - i * 6)))
        })?;
        out.push((n >> 16) as u8);
        if chunk.len() > 2 { out.push((n >> 8) as u8); }
        if chunk.len() > 3 { out.push(n as u8); }
    }
    Ok(out)
}

/// 导出迁移包（需已解锁）
#[tauri::command]
fn export_migration_package(
    password: String,
    save_path: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    if password.len() < 8 {
        return Err("迁移密码至少 8 位".into());
    }

    let s = state.lock().unwrap();

    // 读取 vault 文件原始字节
    let vault_bytes = std::fs::read(&s.vault_path)
        .map_err(|e| format!("读取密码库失败: {e}"))?;

    // 读取 throttle 文件（如果存在）
    let throttle_b64 = if s.throttle_path.exists() {
        let bytes = std::fs::read(&s.throttle_path).unwrap_or_default();
        Some(b64_encode(&bytes))
    } else {
        None
    };

    // 构建 payload
    let payload = serde_json::json!({
        "app": "小小记录本",
        "version": "1.0.0",
        "exported_at": chrono_now(),
        "files": {
            "vault.pwbook": b64_encode(&vault_bytes),
            "throttle.json": throttle_b64,
        }
    });

    let payload_str = serde_json::to_string(&payload)
        .map_err(|e| format!("序列化失败: {e}"))?;

    let dest = PathBuf::from(&save_path);
    crypto::encrypt_migration_package(&dest, &password, &payload_str)?;

    Ok(format!("迁移包已导出: {}", save_path))
}

/// 导入迁移包
#[tauri::command]
fn import_migration_package(
    password: String,
    package_path: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    let pkg = PathBuf::from(&package_path);
    if !pkg.exists() {
        return Err("迁移包文件不存在".into());
    }

    // 解密
    let payload_str = crypto::decrypt_migration_package(&pkg, &password)?;
    let payload: serde_json::Value = serde_json::from_str(&payload_str)
        .map_err(|_| "迁移包内容格式无效".to_string())?;

    // 提取 vault
    let vault_b64 = payload["files"]["vault.pwbook"]
        .as_str()
        .ok_or("迁移包中缺少密码库数据")?;
    let vault_bytes = b64_decode(vault_b64)?;

    let s = state.lock().unwrap();

    // 写入 vault
    if let Some(parent) = s.vault_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    std::fs::write(&s.vault_path, &vault_bytes)
        .map_err(|e| format!("写入密码库失败: {e}"))?;

    // 写入 throttle（如果有）
    if let Some(throttle_b64) = payload["files"]["throttle.json"].as_str() {
        if let Ok(throttle_bytes) = b64_decode(throttle_b64) {
            let _ = std::fs::write(&s.throttle_path, &throttle_bytes);
        }
    }

    let exported_at = payload["exported_at"].as_str().unwrap_or("未知");
    Ok(format!("迁移成功（导出时间: {}），请用原主密码解锁", exported_at))
}

/// 简单时间戳（无需额外依赖）
fn chrono_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // 简单格式化为 Unix 时间戳字符串，前端可解析
    format!("{}", secs)
}

// ── 防截屏 FFI ────────────────────────────────────────
#[cfg(target_os = "windows")]
extern "system" {
    fn SetWindowDisplayAffinity(hwnd: isize, affinity: u32) -> i32;
}
#[cfg(target_os = "windows")]
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x00000011;

// ── 应用入口 ──────────────────────────────────────────
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // 防截屏/录屏：窗口对截屏工具不可见
            #[cfg(target_os = "windows")]
            {
                use tauri::Manager;
                if let Some(window) = app.get_webview_window("main") {
                    if let Ok(hwnd) = window.hwnd() {
                        unsafe {
                            SetWindowDisplayAffinity(hwnd.0 as isize, WDA_EXCLUDEFROMCAPTURE);
                        }
                    }
                }
            }
            Ok(())
        })
        .manage(Mutex::new(AppState::new()))
        .invoke_handler(tauri::generate_handler![
            vault_exists,
            get_vault_path,
            create_vault,
            unlock,
            save_content,
            get_content,
            is_unlocked,
            lock_vault,
            get_throttle_status,
            check_password_strength,
            get_app_info,
            has_backup,
            restore_backup,
            export_migration_package,
            import_migration_package,
        ])
        .run(tauri::generate_context!())
        .expect("启动失败");
}
