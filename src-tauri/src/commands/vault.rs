// 密码库核心命令：建库/解锁/保存/锁定/改密/关窗（自 lib.rs 拆分，v1.5.13）
use crate::auth;
use crate::auth::AuthManager;
use crate::crypto;
use crate::platform::{flush_on_exit, read_keyfile};
use crate::share;
use crate::state::{lock_state, roll_backup, AppState, ThrottleStatus, AppInfo};
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};
use zeroize::Zeroize;


// ── Tauri 命令 ────────────────────────────────────────

/// 检查密码库是否已存在（首次 vs 日常）
#[tauri::command]
pub fn vault_exists(state: State<'_, Mutex<AppState>>) -> bool {
    let s = lock_state(&state);
    s.vault_path.exists()
}


/// 首次创建密码库
#[tauri::command]
pub fn create_vault(
    password: String,
    relaxed: Option<bool>,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    auth::AuthManager::check_strength(&password, relaxed.unwrap_or(false))?;
    let (vault_path, throttle_path, exists) = {
        let s = lock_state(&state);
        (s.vault_path.clone(), s.throttle_path.clone(), s.vault_path.exists())
    };
    // 防竞态/异常调用清空已有库（审查 P0-3）
    if exists {
        return Err("密码库已存在，如需更换密码请使用设置中的「修改主密码」".into());
    }
    crypto::create_empty_vault(&vault_path, &password, None)?;
    let mut auth_mgr = AuthManager::new(&throttle_path);
    auth_mgr.reset();
    let mut s = lock_state(&state);
    s.master_password = Some(password);
    s.content = Some(String::new());
    Ok("密码库创建成功".into())
}

/// 解锁密码库
#[tauri::command]
pub fn unlock(
    password: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    // 短临界区（安全-1）：只取路径快照即放锁，Argon2 在锁外执行——
    // 解锁期间节流轮询/自动保存等 IPC 不再被阻塞
    let (vault_path, backup_path, keyfile_path, share_path, throttle_path) = {
        let s = lock_state(&state);
        (s.vault_path.clone(), s.backup_path.clone(), s.keyfile_path.clone(),
         s.share_path.clone(), s.throttle_path.clone())
    };

    let mut auth_mgr = AuthManager::new(&throttle_path);
    if auth_mgr.is_locked() {
        let secs = auth_mgr.remaining_lockout();
        // 错误码契约（安全-4）：LOCKED:秒|文案
        return Err(format!("LOCKED:{}|已锁定，请 {} 秒后重试", secs, secs));
    }

    // 二因子：密钥文件存在则先取出（DPAPI 失败直接报错，不消耗尝试次数）
    let kf = match read_keyfile(&keyfile_path) {
        Ok(k) => k,
        Err(e) => return Err(e),
    };

    // KDF + 解密（锁外，约 2 秒）
    let (plaintext, vk) = match crypto::decrypt_file_take_key(&vault_path, &password, kf.as_deref()) {
        Ok(x) => x,
        Err(e) => {
            auth_mgr.record_failure();
            let remaining = auth_mgr.remaining_attempts();
            if auth_mgr.is_locked() {
                return Err("LOCKED:600|错误次数过多，已锁定 10 分钟".into());
            }
            return Err(format!("{}（剩余 {} 次机会）", e, remaining));
        }
    };

    // 分享身份：复用会话密钥（单次 KDF，效率-1）；旧格式回退派生并标记迁移
    let (identity, need_migrate) =
        share::load_identity_smart(&share_path, &vk, &password, kf.as_deref());

    // 短临界区：提交会话状态
    {
        let mut s = lock_state(&state);
        auth_mgr.reset();
        s.keyfile = kf;
        s.vault_key = Some(vk);
        s.master_password = Some(password);
        s.content = Some(plaintext.clone());
        s.identity = identity;
        // 自动备份：每次解锁时保存上一份快照（先滚存上一代）
        roll_backup(&backup_path);
        let _ = std::fs::copy(&vault_path, &backup_path);
    }

    // 旧格式身份文件重写为"与会话库同 salt"，此后解锁永久单次 KDF
    if need_migrate {
        let s = lock_state(&state);
        if let (Some(id), Some(vk)) = (&s.identity, &s.vault_key) {
            let _ = share::save_identity_with_key(&share_path, vk, id);
        }
    }

    Ok(plaintext)
}

/// 保存内容（加密写盘）
#[tauri::command]
pub fn save_content(
    content: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<serde_json::Value, String> {
    let mut s = lock_state(&state);
    let pw = s
        .master_password
        .as_ref()
        .ok_or("未解锁，无法保存")?
        .clone();

    // 内容未变则跳过
    if let Some(ref old) = s.content {
        if *old == content {
            return Ok(serde_json::json!({ "code": "unchanged" }));
        }
    }

    if let Some(vk) = &s.vault_key {
        crypto::encrypt_and_save_with_key(&s.vault_path, vk, &content)?;
    } else {
        crypto::encrypt_and_save(&s.vault_path, &pw, s.keyfile.as_deref(), &content)?;
    }
    s.content = Some(content);
    Ok(serde_json::json!({ "code": "saved" }))
}


/// 手动锁定（清内存）
#[tauri::command]
pub fn lock_vault(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = lock_state(&state);
    s.lock();
    Ok("已锁定".into())
}


/// 获取节流状态
#[tauri::command]
pub fn get_throttle_status(state: State<'_, Mutex<AppState>>) -> ThrottleStatus {
    let s = lock_state(&state);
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
pub fn check_password_strength(password: String) -> Result<String, String> {
    auth::AuthManager::check_strength(&password, false)?;
    Ok("ok".into())
}


/// 获取应用信息（路径）
#[tauri::command]
pub fn get_app_info(state: State<'_, Mutex<AppState>>) -> AppInfo {
    let s = lock_state(&state);
    AppInfo {
        vault_path: s.vault_path.display().to_string(),
        backup_path: s.backup_path.display().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}


/// 修改主密码（需已解锁并校验原密码）
#[tauri::command]
pub fn change_master_password(
    mut old_password: String,
    new_password: String,
    relaxed: Option<bool>,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    auth::AuthManager::check_strength(&new_password, relaxed.unwrap_or(false))?;

    // 短临界区：快照即放锁（安全-1：KDF 出锁）
    let (vault_path, backup_path, share_path, keyfile, content, identity, unlocked) = {
        let s = lock_state(&state);
        (s.vault_path.clone(), s.backup_path.clone(), s.share_path.clone(),
         s.keyfile.clone(), s.content.clone(), s.identity.clone(), s.master_password.is_some())
    };
    if !unlocked {
        return Err("未解锁，无法修改密码".into());
    }
    let content = content.ok_or("未解锁，无法修改密码")?;

    // 锁外验证旧密码（对磁盘库验证，比内存比对更可靠——1 次 KDF）
    let old_ok = crypto::verify_password(&vault_path, &old_password, keyfile.as_deref());
    old_password.zeroize(); // 验证完立即清零，不留第二份明文
    if !old_ok {
        return Err("原密码不正确".into());
    }

    // 锁外派生新密钥并写盘一次完成（省旧实现"写后读回再派生"的第 3 次 KDF）
    let vk = crypto::encrypt_and_save_take_key(&vault_path, &new_password, keyfile.as_deref(), &content)?;

    // 身份文件用新会话密钥重写（与会话库同 salt，保持解锁单次 KDF）
    let mut warn = String::new();
    if let Some(ref id) = identity {
        if let Err(e) = share::save_identity_with_key(&share_path, &vk, id) {
            warn = format!("（警告：分享身份更新失败: {e}）");
        }
    }

    // 短临界区：一次性提交（先失败的路径不会留下"盘新内存旧"）
    {
        let mut s = lock_state(&state);
        if let Some(ref mut cur) = s.master_password {
            cur.zeroize();
        }
        s.master_password = Some(new_password);
        s.vault_key = Some(vk);
    }
    roll_backup(&backup_path);
    let _ = std::fs::copy(&vault_path, &backup_path);

    Ok(format!("主密码已修改{}", warn))
}


/// 前端初始化完成 → 立即显示窗口（配合 visible:false 消除启动白屏）
#[tauri::command]
pub fn app_ready(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
    }
}


/// 前端 flush 完成后由后端正式关窗（窗口生命周期由 Rust 侧统一拥有）
#[tauri::command]
pub fn finish_close(app: tauri::AppHandle) -> Result<String, String> {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("main") {
        let state = w.state::<Mutex<AppState>>();
        flush_on_exit(&state);
        let _ = w.destroy();
    }
    Ok("closed".into())
}
