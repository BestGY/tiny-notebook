// 迁移包命令（自 lib.rs 拆分，v1.5.13）
use crate::auth::AuthManager;
use crate::crypto;
use crate::encoding::{b64_decode, b64_encode};
use crate::platform::{flush_on_exit, read_keyfile, write_keyfile};
use crate::state::{chrono_now, lock_state, roll_backup, AppState};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::State;


/// 导出迁移包（需已解锁）
#[tauri::command]
pub fn export_migration_package(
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
pub fn import_migration_package(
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
pub fn has_preimport_backup(state: State<'_, Mutex<AppState>>) -> bool {
    let s = lock_state(&state);
    s.preimport_path.exists()
}


/// 回退到导入迁移包之前的密码库
#[tauri::command]
pub fn restore_preimport_backup(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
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
