/// 小小记录本 - Tauri 应用核心
/// IPC 命令层：连接前端 UI 与 Rust 加密/认证后端
mod auth;
mod crypto;
mod secure_mem;
mod share;

use auth::AuthManager;
use std::path::PathBuf;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};
use zeroize::Zeroize;

// ── 应用状态 ──────────────────────────────────────────
struct AppState {
    /// 主密码库路径（与 EXE 同目录）
    vault_path: PathBuf,
    /// 备份路径（%LOCALAPPDATA%\PasswordNote\）
    backup_path: PathBuf,
    /// 导入迁移包前的现场备份（覆盖式，仅一份）
    preimport_path: PathBuf,
    /// 节流文件路径（%LOCALAPPDATA%\PasswordNote\，防止通过删文件绕过锁定）
    throttle_path: PathBuf,
    /// 分享身份文件（主密码加密，与 vault 同目录）
    share_path: PathBuf,
    /// 联系人公钥列表（明文 JSON，无敏感数据）
    contacts_path: PathBuf,
    /// 解锁后加载的分享身份（锁定即清除）
    identity: Option<share::ShareIdentity>,
    /// 二因子密钥文件（%LOCALAPPDATA%\PasswordNote\kf.dat，DPAPI 封装）
    keyfile_path: PathBuf,
    /// 解锁期间持有的原始密钥文件字节（锁定即清零）
    keyfile: Option<Vec<u8>>,
    /// check_local_update 最近发现并登记的更新包路径（install_local_update 白名单）
    last_update_pkg: Option<PathBuf>,
    /// 会话级派生密钥缓存（解锁派生一次，保存复用；锁定即清零）
    vault_key: Option<crypto::VaultKey>,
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

        let in_data = data_dir.join("vault.pwbook");

        // EXE 同目录（便携模式候选）
        let exe_dir: Option<PathBuf> = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.to_path_buf()));

        // 解析主密码库位置。关键：先「探测已存在的库」再决定路径，
        // 否则升级/换安装目录后会出现「数据看起来消失了」（实际仍在旧目录）。
        let vault_path = match exe_dir.as_ref() {
            Some(dir) => {
                let candidate = dir.join("vault.pwbook");
                if candidate.exists() {
                    // 旧版就是便携模式装在这里 → 沿用，升级无感
                    candidate
                } else if in_data.exists() {
                    // 旧版落在 AppData → 沿用 AppData，不要新开空库
                    in_data.clone()
                } else {
                    // 全新安装：EXE 目录可写则用便携模式，否则退回 AppData
                    let test_file = dir.join(".pwbook_write_test");
                    if std::fs::write(&test_file, b"").is_ok() {
                        let _ = std::fs::remove_file(&test_file);
                        candidate
                    } else {
                        in_data.clone()
                    }
                }
            }
            None => in_data.clone(),
        };

        let share_path = vault_path.with_file_name("share.key");
        let contacts_path = vault_path.with_file_name("contacts.json");
        let keyfile_path = data_dir.join("kf.dat");
        Self {
            vault_path,
            backup_path: data_dir.join("vault.pwbook.bak"),
            preimport_path: data_dir.join("vault.preimport.bak"),
            throttle_path: data_dir.join("throttle.json"),
            share_path,
            contacts_path,
            keyfile_path,
            keyfile: None,
            last_update_pkg: None,
            vault_key: None,
            identity: None,
            master_password: None,
            content: None,
        }
    }

    fn lock(&mut self) {
        self.identity = None;
        self.vault_key = None;
        if let Some(ref mut k) = self.keyfile {
            k.zeroize();
        }
        self.keyfile = None;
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
    let s = lock_state(&state);
    s.vault_path.exists()
}

/// 首次创建密码库
#[tauri::command]
fn create_vault(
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
fn unlock(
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
fn save_content(
    content: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    let mut s = lock_state(&state);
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

    if let Some(vk) = &s.vault_key {
        crypto::encrypt_and_save_with_key(&s.vault_path, vk, &content)?;
    } else {
        crypto::encrypt_and_save(&s.vault_path, &pw, s.keyfile.as_deref(), &content)?;
    }
    s.content = Some(content);
    Ok("saved".into())
}

/// 手动锁定（清内存）
#[tauri::command]
fn lock_vault(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = lock_state(&state);
    s.lock();
    Ok("已锁定".into())
}

/// 获取节流状态
#[tauri::command]
fn get_throttle_status(state: State<'_, Mutex<AppState>>) -> ThrottleStatus {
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
fn check_password_strength(password: String) -> Result<String, String> {
    auth::AuthManager::check_strength(&password, false)?;
    Ok("ok".into())
}

/// 获取应用信息（路径）
#[tauri::command]
fn get_app_info(state: State<'_, Mutex<AppState>>) -> AppInfo {
    let s = lock_state(&state);
    AppInfo {
        vault_path: s.vault_path.display().to_string(),
        backup_path: s.backup_path.display().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

#[derive(serde::Serialize)]
struct AppInfo {
    vault_path: String,
    backup_path: String,
    version: String,
}

/// 是否存在备份文件
#[tauri::command]
fn has_backup(state: State<'_, Mutex<AppState>>) -> bool {
    let s = lock_state(&state);
    s.backup_path.exists()
}

/// 从备份恢复（用当前主密码解密备份文件）
#[tauri::command]
fn restore_backup(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let (backup_path, vault_path, pw, kf, exists) = {
        let s = lock_state(&state);
        (s.backup_path.clone(), s.vault_path.clone(), s.master_password.clone(),
         s.keyfile.clone(), s.backup_path.exists())
    };
    if !exists {
        return Err("没有可用的备份".into());
    }
    let pw = pw.ok_or("未解锁，无法恢复")?;
    // 锁外解密并拿到备份文件的会话密钥（1 次 KDF）
    let (content, vk) = crypto::decrypt_file_take_key(&backup_path, &pw, kf.as_deref())
        .map_err(|_| "备份文件无法解密（密码可能已变更）".to_string())?;
    std::fs::copy(&backup_path, &vault_path)
        .map_err(|e| format!("恢复失败: {e}"))?;
    // vault 已与备份同字节，会话密钥同步指向它（否则后续保存会用旧 salt 写回）
    let mut s = lock_state(&state);
    s.content = Some(content.clone());
    s.vault_key = Some(vk);
    Ok(content)
}
// ── 迁移包 ────────────────────────────────────────────

/// 简易 base64 编码
pub(crate) fn b64_encode(data: &[u8]) -> String {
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
pub(crate) fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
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

    let s = lock_state(&state);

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

    // 分享身份与联系人（存在则一并打包，换电脑后旧密文仍可解）
    let share_b64 = std::fs::read(&s.share_path).ok().map(|b| b64_encode(&b));
    let contacts_b64 = std::fs::read(&s.contacts_path).ok().map(|b| b64_encode(&b));
    // 密钥文件原始字节（内存态）：pwpack 外层已有迁移口令保护
    let keyfile_b64 = s.keyfile.as_ref().map(|k| b64_encode(k));

    // 构建 payload
    let payload = serde_json::json!({
        "app": "小小记录本",
        "version": env!("CARGO_PKG_VERSION"),
        "exported_at": chrono_now(),
        "files": {
            "vault.pwbook": b64_encode(&vault_bytes),
            "throttle.json": throttle_b64,
            "share.key": share_b64,
            "contacts.json": contacts_b64,
            "keyfile": keyfile_b64,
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

    // 基本格式校验（MAGIC + 版本号），避免把明显无效的包写进 vault
    if vault_bytes.len() < 8
        || (&vault_bytes[0..6] != &[0xA7, 0x3C, 0x91, 0xE4, 0x5B, 0x02]
            && &vault_bytes[0..6] != b"PWBOOK")
    {
        return Err("迁移包内的密码库数据格式无效，已取消导入".into());
    }

    let mut s = lock_state(&state);

    // 覆盖前先把当前 vault 备份一份（现场保护：导错包可回退）
    if s.vault_path.exists() {
        std::fs::copy(&s.vault_path, &s.preimport_path)
            .map_err(|e| format!("备份当前密码库失败，已取消导入: {e}"))?;
    }

    // 先锁定内存（清零旧密码/旧密钥缓存/明文），再写盘——
    // 保证任何中途失败都不会出现"盘上新库、内存旧凭据继续保存覆盖"的半提交（审查 P1-1）
    s.lock();

    // 写入 vault（原子替换）
    if let Some(parent) = s.vault_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let tmp = s.vault_path.with_extension("tmp.import");
    std::fs::write(&tmp, &vault_bytes).map_err(|e| format!("写入密码库失败: {e}"))?;
    std::fs::rename(&tmp, &s.vault_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("替换密码库失败: {e}")
    })?;

    // 写回密钥文件（原始字节 → 本机 DPAPI 重新封装）
    if let Some(kf_b64) = payload["files"]["keyfile"].as_str() {
        if let Ok(raw) = b64_decode(kf_b64) {
            write_keyfile(&s.keyfile_path, &raw)?;
        }
    }

    // 写回分享身份与联系人（如果有）
    if let Some(share_b64) = payload["files"]["share.key"].as_str() {
        if let Ok(bytes) = b64_decode(share_b64) {
            let _ = std::fs::write(&s.share_path, &bytes);
        }
    }
    if let Some(contacts_b64) = payload["files"]["contacts.json"].as_str() {
        if let Ok(bytes) = b64_decode(contacts_b64) {
            let _ = std::fs::write(&s.contacts_path, &bytes);
        }
    }

    // 写入 throttle（如果有）
    if let Some(throttle_b64) = payload["files"]["throttle.json"].as_str() {
        if let Ok(throttle_bytes) = b64_decode(throttle_b64) {
            let _ = std::fs::write(&s.throttle_path, &throttle_bytes);
        }
    }

    let exported_at = payload["exported_at"].as_str().unwrap_or("未知");
    Ok(format!(
        "迁移成功（导出时间: {}），请用原主密码解锁。如需回退，旧库备份在: {}",
        exported_at,
        s.preimport_path.display()
    ))
}

/// 是否存在导入前备份
#[tauri::command]
fn has_preimport_backup(state: State<'_, Mutex<AppState>>) -> bool {
    let s = lock_state(&state);
    s.preimport_path.exists()
}

/// 回退到导入迁移包之前的密码库
#[tauri::command]
fn restore_preimport_backup(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = lock_state(&state);
    if !s.preimport_path.exists() {
        return Err("没有导入前备份".into());
    }
    std::fs::copy(&s.preimport_path, &s.vault_path)
        .map_err(|e| format!("回退失败: {e}"))?;
    let _ = std::fs::remove_file(&s.preimport_path);
    s.lock();
    Ok("已回退到导入前的密码库，请重新解锁".into())
}

/// 修改主密码（需已解锁并校验原密码）
#[tauri::command]
fn change_master_password(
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
/// 中毒容错加锁（安全-2）：持锁线程 panic 毒化后取回内部数据继续服务，
/// 而非连锁 panic（panic=abort 下 = 进程崩溃 + Drop/zeroize 被跳过）
/// 覆盖备份前把上一代滚存为 .bak2（两层快照）：误删内容后重新打开应用也还有一次回退机会
fn roll_backup(backup_path: &std::path::Path) {
    if backup_path.exists() {
        let prev = backup_path.with_extension("bak2");
        let _ = std::fs::rename(backup_path, &prev);
    }
}

fn lock_state(state: &Mutex<AppState>) -> std::sync::MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// abort 前把 panic 落盘（安全-2）：尽力保留现场；敏感缓冲的清零依赖各命令的
/// 显式 zeroize / VaultKey::Drop，hook 本身不做跨模块内存遍历（无全局注册表，避免虚假承诺）
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        if let Some(d) = dirs::data_local_dir() {
            let dir = d.join("PasswordNote");
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("panic.log"), format!("[{}] {info}\n", chrono_now()));
        }
    }));
}

/// 简单时间戳（无需额外依赖）
pub(crate) fn chrono_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // 简单格式化为 Unix 时间戳字符串，前端可解析
    format!("{}", secs)
}

// ── 安全分享 IPC ──────────────────────────────────────
#[derive(serde::Serialize)]
struct ShareStatus {
    has_identity: bool,
    pubkey: String,
    fingerprint: String,
    contacts: serde_json::Value,
}

fn load_contacts(path: &PathBuf) -> serde_json::Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!([]))
}

fn save_contacts(path: &PathBuf, contacts: &serde_json::Value) -> Result<(), String> {
    let json = serde_json::to_string_pretty(contacts).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("保存联系人失败: {e}"))
}

/// 分享状态：身份公钥/指纹 + 联系人列表
#[tauri::command]
fn share_status(state: State<'_, Mutex<AppState>>) -> Result<ShareStatus, String> {
    let s = lock_state(&state);
    match &s.identity {
        Some(id) => Ok(ShareStatus {
            has_identity: true,
            pubkey: id.pubkey_b64.clone(),
            fingerprint: id.fingerprint.clone(),
            contacts: load_contacts(&s.contacts_path),
        }),
        None => Ok(ShareStatus {
            has_identity: false,
            pubkey: String::new(),
            fingerprint: String::new(),
            contacts: load_contacts(&s.contacts_path),
        }),
    }
}

/// 初始化分享身份（首次使用）
#[tauri::command]
fn share_init(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = lock_state(&state);
    if s.identity.is_some() {
        return Err("分享身份已存在".into());
    }
    let pw = s.master_password.clone().ok_or("未解锁，无法初始化")?;
    let id = share::ShareIdentity::generate();
    share::save_identity(&s.share_path, &pw, s.keyfile.as_deref(), &id)?;
    let pk = id.pubkey_b64.clone();
    s.identity = Some(id);
    Ok(pk)
}

/// 添加联系人（同 key_id 覆盖 = 对方更新公钥）
#[tauri::command]
fn share_add_contact(
    name: String,
    pubkey: String,
    verified: bool,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    // 先本地校验公钥格式并取指纹
    let probe = pubkey.trim().to_string();
    let (fp, key_id_b64) = {
        let b64 = probe.strip_prefix("TNPK1:").ok_or("公钥应以 TNPK1: 开头")?;
        let raw = b64_decode(b64)?;
        if raw.len() != 832 {
            return Err(format!("公钥长度应为 832 字节，实际 {}", raw.len()));
        }
        let h = {
            use sha2::Digest;
            sha2::Sha256::digest(&raw)
        };
        let hex: String = h[..5].iter().map(|b| format!("{:02x}", b)).collect();
        (format!("{}-{}", &hex[..5], &hex[5..]), b64_encode(&h[..8]))
    };
    let name = name.trim().chars().take(40).collect::<String>();
    if name.is_empty() {
        return Err("联系人名称不能为空".into());
    }

    let s = lock_state(&state);
    let mut contacts = load_contacts(&s.contacts_path);
    let list = contacts.as_array_mut().ok_or("联系人文件损坏")?;
    // 同一公钥=同一身份：命中旧条目时提示"更新"而非静默替换
    let old_name = list.iter().find(|c| c["key_id"] == serde_json::json!(key_id_b64))
        .and_then(|c| c["name"].as_str().map(|n| n.to_string()));
    list.retain(|c| c["key_id"] != serde_json::json!(key_id_b64));
    list.push(serde_json::json!({
        "name": name,
        "pubkey": probe,
        "fingerprint": fp,
        "key_id": key_id_b64,
        "verified": verified,
        "added": chrono_now(),
    }));
    save_contacts(&s.contacts_path, &contacts)?;
    Ok(match old_name {
        Some(ref n) if n != &name => format!("该公钥已是联系人「{}」，已更名为「{}」（同一公钥=同一身份，不会重复添加）", n, name),
        Some(_) => format!("联系人「{}」已更新（同一公钥）", name),
        None => format!("已添加联系人 {}（指纹 {}）", name, fp),
    })
}

/// 删除联系人
#[tauri::command]
fn share_remove_contact(key_id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let s = lock_state(&state);
    let mut contacts = load_contacts(&s.contacts_path);
    let list = contacts.as_array_mut().ok_or("联系人文件损坏")?;
    list.retain(|c| c["key_id"] != serde_json::json!(key_id));
    save_contacts(&s.contacts_path, &contacts)
}

/// 加密选中文本 → 信封密文（收件人=联系人公钥）
#[tauri::command]
fn share_encrypt(
    recipient_key_id: String,
    text: String,
    note: String,
    hybrid: bool,
    state: State<'_, Mutex<AppState>>,
) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("没有可加密的内容".into());
    }
    if text.len() > 100_000 {
        return Err("内容过长（>100KB），请分段分享".into());
    }
    let s = lock_state(&state);
    let contacts = load_contacts(&s.contacts_path);
    let c = contacts
        .as_array()
        .and_then(|l| l.iter().find(|c| c["key_id"] == serde_json::json!(recipient_key_id)))
        .ok_or("联系人不存在，请重新添加")?;
    let pubkey = c["pubkey"].as_str().ok_or("联系人数据损坏")?;
    let fp = s.identity.as_ref().map(|i| i.fingerprint.clone()).unwrap_or_default();
    share::encrypt_with_sender(pubkey, &text, &note, hybrid, &fp)
}

/// 解密信封（用本地身份）
#[tauri::command]
fn share_decrypt(
    envelope: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<share::DecryptResult, String> {
    if envelope.len() > 4_000_000 {
        return Err("密文过大（>4MB），拒绝处理".into());
    }
    let s = lock_state(&state);
    let id = s.identity.as_ref().ok_or("尚未初始化分享身份，请先在设置中创建")?;
    let mut r = share::decrypt(id, &envelope)?;
    // 指纹对照联系人表 → 显示名字
    if !r.sender.is_empty() {
        if r.sender == id.fingerprint {
            r.sender = format!("自己（{}）", r.sender);
        } else {
            let contacts = load_contacts(&s.contacts_path);
            let name = contacts.as_array().and_then(|arr| {
                arr.iter().find(|c| c["fingerprint"].as_str() == Some(r.sender.as_str()))
                    .and_then(|c| c["name"].as_str().map(|n| n.to_string()))
            });
            r.sender = match name {
                Some(n) => format!("{}（{}）", n, r.sender),
                None => r.sender,
            };
        }
    }
    Ok(r)
}

/// 重置分享身份（作废旧私钥，旧密文将无法解密）
#[tauri::command]
fn share_reset(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = lock_state(&state);
    let pw = s.master_password.clone().ok_or("未解锁，无法重置")?;
    let id = share::ShareIdentity::generate();
    share::save_identity(&s.share_path, &pw, s.keyfile.as_deref(), &id)?;
    let pk = id.pubkey_b64.clone();
    s.identity = Some(id);
    Ok(pk)
}

// ── 远程更新源（可选联网：URL 留空 = 永不请求）──────────
/// 官方更新源（Gitee 仓库 raw）。settings.json 不存在时默认启用；
/// 用户在设置里清空并保存 = 关闭联网检查。
const DEFAULT_UPDATE_URL: &str =
    "https://gitee.com/bestgy2022/tiny-notebook/raw/master/updates/update.json";

#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
struct AppSettings {
    update_url: String,
    theme: String,
    font_size: u32,
    capture_protect: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            update_url: DEFAULT_UPDATE_URL.to_string(),
            theme: "dark".to_string(),
            font_size: 14,
            capture_protect: true,
        }
    }
}

fn settings_path(state: &AppState) -> PathBuf {
    state.throttle_path.with_file_name("settings.json")
}

fn load_settings(state: &AppState) -> AppSettings {
    std::fs::read_to_string(settings_path(state))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

#[tauri::command]
fn get_settings(state: State<'_, Mutex<AppState>>) -> serde_json::Value {
    let s = lock_state(&state);
    let fresh = !settings_path(&s).exists();
    // default_url：官方更新源单一来源（债务-3），前端不再硬编码
    serde_json::json!({ "settings": load_settings(&s), "fresh": fresh,
                        "default_url": AppSettings::default().update_url })
}

/// 增量更新设置并立即落盘（前端改动即调用，无需保存按钮）
#[tauri::command]
fn set_settings(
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
    let json = serde_json::to_string(&cur).map_err(|e| e.to_string())?;
    std::fs::write(settings_path(&s), json).map_err(|e| e.to_string())?;
    Ok(serde_json::to_value(&cur).map_err(|e| e.to_string())?)
}

#[derive(serde::Serialize)]
struct RemoteUpdate {
    version: String,
    url: String,
    sha256: String,
    notes: String,
}

/// 用系统 curl 抓取更新清单（无新增依赖）；URL 空/拉不到/无新版 → Ok(None) 静默
#[tauri::command]
fn check_remote_update(state: State<'_, Mutex<AppState>>) -> Result<Option<RemoteUpdate>, String> {
    let url_of_manifest = load_settings(&lock_state(&state)).update_url;
    if url_of_manifest.is_empty() {
        return Ok(None);
    }
    let url = url_of_manifest.clone();
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("curl");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW：GUI 进程 spawn 控制台程序会闪黑窗
    #[cfg(not(windows))]
    let mut cmd = std::process::Command::new("curl");
    let out = cmd
        .args(["-sL", "--fail", "--max-time", "12", &url])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Ok(None);
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| "清单格式无效")?;
    // 更新签名钩子（安全-6 预留）：manifest 信任的最终锚点。
    // TODO(待拍板)：Ed25519——发布脚本用私钥对清单签名，私钥存 U 盘/异机；
    // 应用内置公钥验签，验不过拒绝更新。当前为空实现，接入只改本函数。
    verify_manifest_signature(&v)?;
    let version = v["version"].as_str().ok_or("清单缺少 version")?;
    let parsed = extract_version(version).ok_or("清单版本号格式无效")?;
    if parsed <= current_version() {
        return Ok(None);
    }
    let url = v["url"].as_str().ok_or("清单缺少 url")?.to_string();
    if !url.starts_with("https://") {
        return Err("更新清单中的下载地址必须为 https".into());
    }
    // 信任链收敛：安装包主机必须与清单主机同源——控制清单者无法把下载引向自己的另一台服务器；
    // 剩余风险仅为"能攻破该主机本身或 TLS"，彻底闭合需 manifest 签名（待拍板）
    let host_of = |u: &str| -> String {
        u.trim_start_matches("https://")
            .split('/').next().unwrap_or("").to_lowercase()
    };
    if host_of(&url).split(':').next().unwrap_or("") != host_of(&url_of_manifest).split(':').next().unwrap_or("") {
        return Err("更新清单被篡改：安装包地址与更新源不同域，已拒绝".into());
    }
    Ok(Some(RemoteUpdate {
        version: version.to_string(),
        url,
        sha256: v["sha256"].as_str().unwrap_or("").to_lowercase(),
        notes: v["notes"].as_str().unwrap_or("").to_string(),
    }))
}

/// 下载 → sha256 校验 → 静默安装（校验不过绝不执行）
#[tauri::command]
fn download_and_install(
    app: tauri::AppHandle,
    state: State<'_, Mutex<AppState>>,
    url: String,
    sha256: String,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    if !url.starts_with("https://") {
        return Err("下载地址必须为 https".into());
    }
    // 信任链下沉到后端（三轮审查）：不依赖前端诚信——即使 WebView 被注入，
    // 也只能从"当前配置的更新源"同一主机下载安装包
    let manifest_url = load_settings(&lock_state(&state)).update_url;
    let host_of = |u: &str| -> String {
        u.trim_start_matches("https://")
            .split('/').next().unwrap_or("")
            .split(':').next().unwrap_or("").to_lowercase()
    };
    let src = host_of(&manifest_url);
    if src.is_empty() || host_of(&url) != src {
        return Err("下载地址与更新源不同域，已拒绝（防清单外投毒）".into());
    }
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("更新清单缺少有效 sha256，拒绝自动安装".into());
    }
    let tmp = dirs::data_local_dir()
        .ok_or("无法定位临时目录")?
        .join("PasswordNote")
        .join("update-download.exe");
    let _ = std::fs::remove_file(&tmp);

    let _ = app.emit("update-progress", "downloading");
    #[cfg(windows)]
    let mut dcmd = std::process::Command::new("curl");
    #[cfg(windows)]
    dcmd.creation_flags(0x0800_0000);
    #[cfg(not(windows))]
    let mut dcmd = std::process::Command::new("curl");
    let status = dcmd
        .args(["-sL", "--fail", "--max-time", "300", "-o", &tmp.display().to_string(), &url])
        .status()
        .map_err(|e| format!("下载失败: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err("下载失败，请检查网络".into());
    }

    let _ = app.emit("update-progress", "verifying");
    let bytes = std::fs::read(&tmp).map_err(|e| format!("读取下载文件失败: {e}"))?;
    let got = format!("{:x}", Sha256::digest(&bytes));
    drop(bytes);
    if got != sha256.to_lowercase() {
        let _ = std::fs::remove_file(&tmp);
        return Err("校验失败：下载包与官方清单不符，已删除".into());
    }

    let _ = app.emit("update-progress", "installing");
    install_update(app, tmp.display().to_string())
}

// ── 防截屏 FFI ────────────────────────────────────────
#[cfg(target_os = "windows")]
extern "system" {
    fn SetWindowDisplayAffinity(hwnd: isize, affinity: u32) -> i32;
}
#[cfg(target_os = "windows")]
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x00000011;

// ── 剪贴板清除（复制即清 R9）───────────────────────────
// 前端 navigator.clipboard 在窗口失焦时会被 WebView2 拒绝（NotAllowedError），
// 改由 Rust 侧 Win32 EmptyClipboard 执行；剪贴板被其他程序短暂占用时重试几次。
#[cfg(target_os = "windows")]
extern "system" {
    fn OpenClipboard(h: *const std::ffi::c_void) -> i32;
    fn EmptyClipboard() -> i32;
    fn CloseClipboard() -> i32;
}

#[tauri::command]
fn clear_clipboard() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        for i in 0..5 {
            unsafe {
                if OpenClipboard(std::ptr::null()) != 0 {
                    EmptyClipboard();
                    CloseClipboard();
                    return Ok(());
                }
            }
            if i < 4 {
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
        Err("剪贴板正被其他程序占用，已跳过清除".into())
    }
    #[cfg(not(target_os = "windows"))]
    Err("当前平台不支持".into())
}

/// 防截屏开关：true=窗口对截屏/录屏不可见（默认），false=允许截屏（调试用）
#[tauri::command]
fn set_capture_protect(window: tauri::Window, enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        const WDA_NONE: u32 = 0x0;
        const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
        let hwnd = window.hwnd().map_err(|e| e.to_string())?;
        let ok = unsafe {
            SetWindowDisplayAffinity(hwnd.0 as isize, if enabled { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE })
        };
        if ok == 0 {
            return Err("系统拒绝设置窗口截屏保护".into());
        }
        Ok(enabled)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, enabled);
        Err("当前平台不支持防截屏".into())
    }
}

// ── 单实例保护（零依赖：独占绑定本机回环端口）──────────
// 两个进程同时编辑会各自缓存明文、后保存者静默覆盖前者 → 拒绝第二实例启动。
// 用回环端口占用做互斥：进程退出（含崩溃）端口即释放，不会留下失效锁文件；
// 也避免了 GNU 工具链下手工 FFI 导入 kernel32 的入口点兼容问题。
const SINGLE_INSTANCE_PORT: u16 = 57123;

fn enforce_single_instance() {
    match std::net::TcpListener::bind(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
        Ok(listener) => {
            // 进程生命周期内持有句柄（故意泄漏到退出）
            std::mem::forget(listener);
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            // 已有实例在运行：明确提示再退出（三轮任务书：不得静默消失）
            #[cfg(windows)]
            unsafe {
                msg_box("小小记录本已在运行中。\n请检查任务栏或已有窗口。", "小小记录本");
            }
            let _ = e;
            std::process::exit(0);
        }
        Err(_) => {
            // 端口绑定不了（极端环境）时不阻塞启动，宁可放弃保护
        }
    }
}


/// 系统弹窗（user32 MessageBoxW，零依赖 FFI，与 DPAPI 同款写法）
#[cfg(windows)]
unsafe fn msg_box(text: &str, title: &str) {
    extern "system" {
        fn MessageBoxW(hwnd: *mut std::ffi::c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
    }
    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x40); // MB_ICONINFORMATION
}

// ── DPAPI（CryptProtectData，用户级）：密钥文件绑定本机当前 Windows 账户 ──
// 拷走 kf.dat 到其他机器/账户无法解出 → 离机爆破连二因子都拿不到。
#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    // 裸 extern（与 SetWindowDisplayAffinity 同款写法，advapi32 已由 Tauri 链好）
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_desc: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *const c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            psz_data_desc: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *const c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
        fn LocalFree(h: *mut c_void) -> *mut c_void;
    }

    // 应用私有熵：其他程序即使调 DPAPI 也解不开我们的 blob
    const ENTROPY: &[u8] = b"tinynotebook-kf-entropy-v1";

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        let in_blob = DataBlob { cb_data: data.len() as u32, pb_data: data.as_ptr() as *mut u8 };
        let ent_blob = DataBlob { cb_data: ENTROPY.len() as u32, pb_data: ENTROPY.as_ptr() as *mut u8 };
        let desc: Vec<u16> = "TN\0".encode_utf16().collect();
        let mut out = DataBlob { cb_data: 0, pb_data: std::ptr::null_mut() };
        let ok = unsafe {
            CryptProtectData(&in_blob, desc.as_ptr(), &ent_blob, std::ptr::null(), std::ptr::null(), 0, &mut out)
        };
        if ok == 0 {
            return None;
        }
        let v = unsafe { std::slice::from_raw_parts(out.pb_data, out.cb_data as usize).to_vec() };
        unsafe { LocalFree(out.pb_data as *mut c_void) };
        Some(v)
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        let in_blob = DataBlob { cb_data: data.len() as u32, pb_data: data.as_ptr() as *mut u8 };
        let ent_blob = DataBlob { cb_data: ENTROPY.len() as u32, pb_data: ENTROPY.as_ptr() as *mut u8 };
        let mut out = DataBlob { cb_data: 0, pb_data: std::ptr::null_mut() };
        let ok = unsafe {
            CryptUnprotectData(&in_blob, std::ptr::null_mut(), &ent_blob, std::ptr::null(), std::ptr::null(), 0, &mut out)
        };
        if ok == 0 {
            return None;
        }
        let v = unsafe { std::slice::from_raw_parts(out.pb_data, out.cb_data as usize).to_vec() };
        unsafe { LocalFree(out.pb_data as *mut c_void) };
        Some(v)
    }
}

/// kf.dat：TNKF1: + base64(DPAPI blob)
fn read_keyfile(path: &PathBuf) -> Result<Option<Vec<u8>>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let b64 = text.trim().strip_prefix("TNKF1:").ok_or("密钥文件格式无效")?;
    let blob = b64_decode(b64)?;
    #[cfg(windows)]
    {
        dpapi::unprotect(&blob)
            .ok_or_else(|| "密钥文件与本机/本账户不匹配（换机请通过导出迁移包转移）".to_string())
            .map(Some)
    }
    #[cfg(not(windows))]
    {
        let _ = blob;
        Err("当前平台不支持密钥文件".into())
    }
}

fn write_keyfile(path: &PathBuf, raw: &[u8]) -> Result<(), String> {
    #[cfg(windows)]
    {
        let blob = dpapi::protect(raw).ok_or("DPAPI 加密失败")?;
        std::fs::write(path, format!("TNKF1:{}", b64_encode(&blob))).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, raw);
        Err("当前平台不支持密钥文件".into())
    }
}

/// 关窗兜底：把后端已知的最新内容同步落盘（正常路径由前端 onCloseRequested 先 flush）
fn flush_on_exit(state: &Mutex<AppState>) {
    let s = lock_state(state);
    let (Some(pw), Some(content)) = (s.master_password.clone(), s.content.clone()) else {
        return;
    };
    // 直接重写 vault（内容可能比磁盘新）
    if let Some(vk) = &s.vault_key {
        let _ = crypto::encrypt_and_save_with_key(&s.vault_path, vk, &content);
    } else {
        let _ = crypto::encrypt_and_save(&s.vault_path, &pw, s.keyfile.as_deref(), &content);
    }
    let mut pw = pw;
    pw.zeroize();
}

/// 前端初始化完成 → 立即显示窗口（配合 visible:false 消除启动白屏）
#[tauri::command]
fn app_ready(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
    }
}

/// 本地更新安装：只允许安装 check_local_update 刚扫描登记过的那个包（P0-4 受控入口）
#[tauri::command]
fn install_local_update(app: tauri::AppHandle, state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let pkg = lock_state(&state).last_update_pkg.clone().ok_or("未找到可用的更新包，请重新检查")?;
    if !pkg.exists() {
        return Err("更新包已不存在，请重新放入后再次检查".into());
    }
    install_update(app, pkg.display().to_string())
}

// ── 二因子密钥文件命令 ────────────────────────────────
#[derive(serde::Serialize)]
struct KeyfileStatus {
    enabled: bool,
}

#[tauri::command]
fn keyfile_status(state: State<'_, Mutex<AppState>>) -> KeyfileStatus {
    KeyfileStatus { enabled: lock_state(&state).keyfile_path.exists() }
}

/// 启用：生成 32 字节随机密钥 → DPAPI 落盘 → 用 密码+密钥 重加密 vault 与身份
#[tauri::command]
fn keyfile_enable(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let (pw, content, vault_path, backup_path, keyfile_path, share_path, identity, exists) = {
        let s = lock_state(&state);
        (s.master_password.clone(), s.content.clone(), s.vault_path.clone(),
         s.backup_path.clone(), s.keyfile_path.clone(), s.share_path.clone(),
         s.identity.clone(), s.keyfile_path.exists())
    };
    let pw = pw.ok_or("未解锁，无法操作")?;
    if exists {
        return Err("密钥文件已启用".into());
    }
    let content = content.ok_or("未解锁，无法操作")?;
    let mut raw = vec![0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut raw);
    // 顺序防锁死：先落 kf.dat → 重加密；重加密失败则删回 kf.dat（库仍是纯密码态）
    write_keyfile(&keyfile_path, &raw)?;
    let vk = match crypto::encrypt_and_save_take_key(&vault_path, &pw, Some(&raw), &content) {
        Ok(v) => v,
        Err(e) => {
            let _ = std::fs::remove_file(&keyfile_path);
            return Err(e);
        }
    };
    if let Some(ref id) = identity {
        share::save_identity_with_key(&share_path, &vk, id)?;
    }
    {
        let mut s = lock_state(&state);
        s.keyfile = Some(raw);
        s.vault_key = Some(vk);
    }
    roll_backup(&backup_path);
    let _ = std::fs::copy(&vault_path, &backup_path);
    Ok("密钥文件已启用（绑定本机 Windows 账户）。换电脑务必用导出迁移包转移；单独拷 vault 将无法解锁。".into())
}
/// 停用：用纯密码重加密并删除密钥文件
#[tauri::command]
fn keyfile_disable(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let (pw, content, vault_path, backup_path, keyfile_path, share_path, identity, exists, old_kf) = {
        let s = lock_state(&state);
        (s.master_password.clone(), s.content.clone(), s.vault_path.clone(),
         s.backup_path.clone(), s.keyfile_path.clone(), s.share_path.clone(),
         s.identity.clone(), s.keyfile_path.exists(), s.keyfile.clone())
    };
    let pw = pw.ok_or("未解锁，无法操作")?;
    if !exists {
        return Ok("密钥文件未启用".into());
    }
    let content = content.ok_or("未解锁，无法操作")?;
    // 先重加密为纯密码态，再删 kf；删除失败则用内存中的 kf 回滚加密，绝不留"库需 kf 而 kf 已删"
    let vk = crypto::encrypt_and_save_take_key(&vault_path, &pw, None, &content)?;
    if let Err(e) = std::fs::remove_file(&keyfile_path) {
        if let Some(ref kf) = old_kf {
            let _ = crypto::encrypt_and_save(&vault_path, &pw, Some(kf), &content);
        }
        return Err(format!("密钥文件删除失败: {e}"));
    }
    if let Some(ref id) = identity {
        share::save_identity_with_key(&share_path, &vk, id)?;
    }
    {
        let mut s = lock_state(&state);
        if let Some(ref mut k) = s.keyfile {
            k.zeroize();
        }
        s.keyfile = None;
        s.vault_key = Some(vk);
    }
    roll_backup(&backup_path);
    let _ = std::fs::copy(&vault_path, &backup_path);
    Ok("密钥文件已停用，恢复单密码模式".into())
}
// ── 本地更新检测（离线升级）───────────────────────────
// 用法：把新安装包（文件名含版本号，如 小小记录本_1.2.0_x64-setup.exe）
// 放到 EXE 同目录（便携安装）或 LOCALAPPDATA\PasswordNote\updates\ 下，
// 应用启动即提示，确认一键静默覆盖安装（NSIS 同产品升级，无需卸载）。
#[derive(serde::Serialize)]
struct UpdateInfo {
    version: String,
    path: String,
}

/// 从文件名提取 x.y.z 版本号
fn extract_version(name: &str) -> Option<(u32, u32, u32)> {
    let chars: Vec<char> = name.chars().collect();
    let mut idx = 0usize;
    while idx < chars.len() {
        if !chars[idx].is_ascii_digit() {
            idx += 1;
            continue;
        }
        let mut parts: Vec<u32> = Vec::new();
        let mut cur = String::new();
        let mut j = idx;
        while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
            if chars[j] == '.' {
                if cur.is_empty() {
                    break;
                }
                parts.push(cur.parse::<u32>().ok()?);
                cur.clear();
                if parts.len() == 3 {
                    break;
                }
            } else {
                cur.push(chars[j]);
            }
            j += 1;
        }
        if !cur.is_empty() && parts.len() < 3 {
            parts.push(cur.parse::<u32>().ok()?);
        }
        if parts.len() == 3 {
            return Some((parts[0], parts[1], parts[2]));
        }
        idx = j.max(idx + 1);
    }
    None
}

fn current_version() -> (u32, u32, u32) {
    extract_version(env!("CARGO_PKG_VERSION")).unwrap_or((0, 0, 0))
}

/// 扫描安装目录与更新目录，返回比当前版本新的安装包（取最新）
#[tauri::command]
fn check_local_update(state: State<'_, Mutex<AppState>>) -> Option<UpdateInfo> {
    let cur = current_version();
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Some(d) = dirs::data_local_dir() {
        let u = d.join("PasswordNote").join("updates");
        if u.exists() {
            dirs.push(u);
        }
    }
    let mut best: Option<((u32, u32, u32), PathBuf)> = None;
    for dir in dirs {
        let rd = match std::fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            if !lower.ends_with(".exe") || !lower.contains("setup") {
                continue;
            }
            if let Some(v) = extract_version(&name) {
                if v > cur && best.as_ref().map(|b| v > b.0).unwrap_or(true) {
                    best = Some((v, path));
                }
            }
        }
    }
    match best {
        Some((v, p)) => {
            // 登记本次发现的包路径，作为 install_local_update 的唯一白名单（P0-4）
            lock_state(&state).last_update_pkg = Some(p.clone());
            Some(UpdateInfo {
                version: format!("{}.{}.{}", v.0, v.1, v.2),
                path: p.display().to_string(),
            })
        }
        None => {
            lock_state(&state).last_update_pkg = None;
            None
        }
    }
}

/// 清理更新下载残留（体检项：update-download.exe 装完不删）。
/// 下次启动时删——上一轮安装器早已退出，文件不再被占用。
fn cleanup_update_tmp() {
    if let Some(d) = dirs::data_local_dir() {
        let _ = std::fs::remove_file(d.join("PasswordNote").join("update-download.exe"));
    }
}

/// 更新清单 Ed25519 验签（信任链最终锚点）：消息 = version|url|sha256|notes|released 的
/// UTF-8（与 scripts/publish_update.py 严格一致）。签名由离线私钥产出（U盘/备份盘保管），
/// Gitee 账号或 TLS 被攻破也伪造不出合法 sig。无 sig 字段一律拒绝——发布链自 v1.5.12 起
/// 清单必须签名；换钥匙 = 改下面公钥常量并发新版（旧版清单会验不过，属预期防降级行为）。
fn verify_manifest_signature(v: &serde_json::Value) -> Result<(), String> {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    // 官方发布公钥（ed25519 32B，hex）。私钥永不入库。
    const PUBKEY_HEX: &str = "a1171195e7a4cc73694485efe2b97507b034770dc3b26b9878a19f2fbe0e9c90";
    let sig_b64 = v["sig"].as_str().ok_or("更新清单未签名，已拒绝（自 v1.5.12 起清单必须带官方签名）")?;
    let sig_bytes = b64_decode(sig_b64).map_err(|_| "清单签名格式无效")?;
    let sig = Signature::from_slice(&sig_bytes).map_err(|_| "清单签名长度无效")?;
    let mut pk = [0u8; 32];
    for i in 0..32 {
        pk[i] = u8::from_str_radix(&PUBKEY_HEX[i * 2..i * 2 + 2], 16).map_err(|_| "内置公钥异常")?;
    }
    let vk = VerifyingKey::from_bytes(&pk).map_err(|_| "内置公钥无效")?;
    let msg = format!(
        "{}|{}|{}|{}|{}",
        v["version"].as_str().unwrap_or(""),
        v["url"].as_str().unwrap_or(""),
        v["sha256"].as_str().unwrap_or(""),
        v["notes"].as_str().unwrap_or(""),
        v["released"].as_str().unwrap_or("")
    );
    vk.verify(msg.as_bytes(), &sig)
        .map_err(|_| "清单验签失败：可能被篡改或非官方私钥签发，已拒绝更新".into())
}

/// 启动安装器（延迟约 2 秒，等本进程退出释放文件锁）静默覆盖安装 → 退出应用
/// 内部函数：不再直接暴露为 IPC（审查 P0-4：任意 exe 路径 = RCE）。
/// 外部仅可经 install_local_update（只接受 check_local_update 刚发现并登记的路径）
/// 或 download_and_install（sha256 校验后内部调用）。
fn install_update(app: tauri::AppHandle, package_path: String) -> Result<String, String> {
    let pkg = PathBuf::from(&package_path);
    if !pkg.exists() {
        return Err("安装包不存在或已被移除".into());
    }
    // 先把内存中的最新内容落盘
    if let Some(state) = app.try_state::<Mutex<AppState>>() {
        flush_on_exit(&state);
    }
    #[cfg(windows)]
    {
        if package_path.contains('\'') || package_path.contains('"') {
            return Err("安装包路径包含非法字符".into());
        }
        // 静默安装到当前程序所在目录（NSIS /D 放最后），避免装到别处导致
        // 新旧两份程序、vault 找不到。
        let dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let dir_str = dir.display().to_string();
        if dir_str.contains('\'') {
            return Err("安装目录路径包含非法字符".into());
        }
        // 用 PowerShell Start-Process 延迟 2 秒拉起安装器（等本进程退出释放
        // 文件锁）。不用 cmd：cmd.exe 在 DETACHED_PROCESS 下仍会自建可见
        // 控制台（实测弹 ping 窗口且不执行安装），且引号/&解析不稳。
        // CREATE_NO_WINDOW(0x08000000) 才能真正无窗；中文+空格路径已实测。
        let ps = format!(
            "Start-Sleep -Seconds 2; Start-Process -FilePath '{}' -ArgumentList '/S','/D=\"{}\"'",
            package_path, dir_str
        );
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("无法启动安装程序: {e}"))?;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        app.exit(0);
    });
    Ok("正在安装更新，应用即将关闭…安装完成后从桌面图标重新打开即可".into())
}

/// 前端 flush 完成后由后端正式关窗（窗口生命周期由 Rust 侧统一拥有）
#[tauri::command]
fn finish_close(app: tauri::AppHandle) -> Result<String, String> {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("main") {
        let state = w.state::<Mutex<AppState>>();
        flush_on_exit(&state);
        let _ = w.destroy();
    }
    Ok("closed".into())
}

// ── 应用入口 ──────────────────────────────────────────
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    install_panic_hook();
    cleanup_update_tmp();
    enforce_single_instance();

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
        .on_window_event(|window, event| {
            // 关窗时先让前端把编辑框最新内容 flush 到后端，再真正销毁
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.try_state::<Mutex<AppState>>().is_none() {
                    return; // 状态尚未挂载，直接关
                }
                api.prevent_close();
                let _ = window.emit("close-flush", ());
                // 兜底：前端 1.5s 内没有调用 finish_close（如 webview 卡死），由这里强关
                let w = window.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(3000));
                    if w.is_visible().unwrap_or(false) {
                        let state = w.state::<Mutex<AppState>>();
                        flush_on_exit(&state);
                        let _ = w.destroy();
                    }
                });
                return;
            }
            // 窗口销毁前兜底落盘（若前端正常 flush 过，这里写的是同一份内容，无副作用）
            if let tauri::WindowEvent::Destroyed = event {
                let state = window.state::<Mutex<AppState>>();
                flush_on_exit(&state);
            }
        })
        .manage(Mutex::new(AppState::new()))
        .invoke_handler(tauri::generate_handler![
            vault_exists,
            create_vault,
            unlock,
            save_content,
            lock_vault,
            get_throttle_status,
            check_password_strength,
            get_app_info,
            has_backup,
            restore_backup,
            export_migration_package,
            import_migration_package,
            has_preimport_backup,
            restore_preimport_backup,
            change_master_password,
            finish_close,
            set_capture_protect,
            clear_clipboard,
            check_local_update,
            get_settings,
            set_settings,
            check_remote_update,
            download_and_install,
            share_status,
            share_init,
            share_add_contact,
            share_remove_contact,
            share_encrypt,
            share_decrypt,
            share_reset,
            keyfile_status,
            app_ready,
            keyfile_enable,
            keyfile_disable,
            install_local_update,
        ])
        .run(tauri::generate_context!())
        .expect("启动失败");
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn test_extract_version() {
        assert_eq!(extract_version("小小记录本_1.2.0_x64-setup.exe"), Some((1, 2, 0)));
        assert_eq!(extract_version("TinyNotebook_10.20.30-setup.exe"), Some((10, 20, 30)));
        assert_eq!(extract_version("setup.exe"), None);
        assert_eq!(extract_version("app_1.2.exe"), None);
        assert!(extract_version("1.1.0").unwrap() < extract_version("1.2.0").unwrap());
    }
}
