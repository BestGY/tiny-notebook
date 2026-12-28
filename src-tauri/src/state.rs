// 应用状态与会话态（自 lib.rs 拆分，v1.5.13）
use crate::crypto;
use crate::share;
use std::path::PathBuf;
use std::sync::Mutex;
use zeroize::Zeroize;


// ── 应用状态 ──────────────────────────────────────────
pub(crate) struct AppState {
    /// 主密码库路径（与 EXE 同目录）
    pub(crate) vault_path: PathBuf,
    /// 备份路径（%LOCALAPPDATA%\PasswordNote\）
    pub(crate) backup_path: PathBuf,
    /// 导入迁移包前的现场备份（覆盖式，仅一份）
    pub(crate) preimport_path: PathBuf,
    /// 节流文件路径（%LOCALAPPDATA%\PasswordNote\，防止通过删文件绕过锁定）
    pub(crate) throttle_path: PathBuf,
    /// 分享身份文件（主密码加密，与 vault 同目录）
    pub(crate) share_path: PathBuf,
    /// 联系人公钥列表（明文 JSON，无敏感数据）
    pub(crate) contacts_path: PathBuf,
    /// 解锁后加载的分享身份（锁定即清除）
    pub(crate) identity: Option<share::ShareIdentity>,
    /// 二因子密钥文件（%LOCALAPPDATA%\PasswordNote\kf.dat，DPAPI 封装）
    pub(crate) keyfile_path: PathBuf,
    /// 解锁期间持有的原始密钥文件字节（锁定即清零）
    pub(crate) keyfile: Option<Vec<u8>>,
    /// check_local_update 最近发现并登记的更新包路径（install_local_update 白名单）
    pub(crate) last_update_pkg: Option<PathBuf>,
    /// 会话级派生密钥缓存（解锁派生一次，保存复用；锁定即清零）
    pub(crate) vault_key: Option<crypto::VaultKey>,
    /// 解锁后暂存主密码（用于自动保存），锁定/退出时 zeroize
    pub(crate) master_password: Option<String>,
    /// 当前解密后的明文内容
    pub(crate) content: Option<String>,
}


impl AppState {
    pub(crate) fn new() -> Self {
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

    pub(crate) fn lock(&mut self) {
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
pub(crate) struct ThrottleStatus {
    pub(crate) locked: bool,
    pub(crate) remaining_seconds: u64,
    pub(crate) remaining_attempts: u32,
}


#[derive(serde::Serialize)]
pub(crate) struct AppInfo {
    pub(crate) vault_path: String,
    pub(crate) backup_path: String,
    pub(crate) version: String,
}

/// 中毒容错加锁（安全-2）：持锁线程 panic 毒化后取回内部数据继续服务，
/// 而非连锁 panic（panic=abort 下 = 进程崩溃 + Drop/zeroize 被跳过）
/// 覆盖备份前把上一代滚存为 .bak2（两层快照）：误删内容后重新打开应用也还有一次回退机会
pub(crate) fn roll_backup(backup_path: &std::path::Path) {
    if backup_path.exists() {
        let prev = backup_path.with_extension("bak2");
        let _ = std::fs::rename(backup_path, &prev);
    }
}


pub(crate) fn lock_state(state: &Mutex<AppState>) -> std::sync::MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}


/// abort 前把 panic 落盘（安全-2）：尽力保留现场；敏感缓冲的清零依赖各命令的
/// 显式 zeroize / VaultKey::Drop，hook 本身不做跨模块内存遍历（无全局注册表，避免虚假承诺）
pub(crate) fn install_panic_hook() {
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
