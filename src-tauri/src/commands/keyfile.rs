// 二因子密钥文件命令（自 lib.rs 拆分，v1.5.13）
use crate::crypto;
use crate::platform::{read_keyfile, write_keyfile};
use crate::share;
use crate::state::{lock_state, roll_backup, AppState};
use std::sync::Mutex;
use tauri::State;
use zeroize::Zeroize;


// ── 二因子密钥文件命令 ────────────────────────────────
#[derive(serde::Serialize)]
pub(crate) struct KeyfileStatus {
    enabled: bool,
}


#[tauri::command]
pub fn keyfile_status(state: State<'_, Mutex<AppState>>) -> KeyfileStatus {
    KeyfileStatus { enabled: lock_state(&state).keyfile_path.exists() }
}


/// 启用：生成 32 字节随机密钥 → DPAPI 落盘 → 用 密码+密钥 重加密 vault 与身份
#[tauri::command]
pub fn keyfile_enable(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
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
pub fn keyfile_disable(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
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
