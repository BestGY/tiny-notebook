// 备份命令（自 lib.rs 拆分，v1.5.13）
use crate::crypto;
use crate::state::{lock_state, AppState};
use std::sync::Mutex;
use tauri::State;


/// 是否存在备份文件
#[tauri::command]
pub fn has_backup(state: State<'_, Mutex<AppState>>) -> bool {
    let s = lock_state(&state);
    s.backup_path.exists()
}


/// 从备份恢复（用当前主密码解密备份文件）
#[tauri::command]
pub fn restore_backup(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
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
