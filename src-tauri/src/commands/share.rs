// 安全分享命令（自 lib.rs 拆分，v1.5.13）——密码学实现在 crate::share
use crate::crypto;
use crate::share as share_crypto;
use crate::state::{chrono_now, lock_state, AppState};
use std::path::PathBuf;
use crate::encoding::{b64_decode, b64_encode};
use std::sync::Mutex;
use tauri::State;


// ── 安全分享 IPC ──────────────────────────────────────
#[derive(serde::Serialize)]
pub(crate) struct ShareStatus {
    has_identity: bool,
    pubkey: String,
    fingerprint: String,
    contacts: serde_json::Value,
}


pub(crate) fn load_contacts(path: &PathBuf) -> serde_json::Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!([]))
}


pub(crate) fn save_contacts(path: &PathBuf, contacts: &serde_json::Value) -> Result<(), String> {
    let json = serde_json::to_string_pretty(contacts).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("保存联系人失败: {e}"))
}


/// 分享状态：身份公钥/指纹 + 联系人列表
#[tauri::command]
pub fn share_status(state: State<'_, Mutex<AppState>>) -> Result<ShareStatus, String> {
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
pub fn share_init(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = lock_state(&state);
    if s.identity.is_some() {
        return Err("分享身份已存在".into());
    }
    let pw = s.master_password.clone().ok_or("未解锁，无法初始化")?;
    let id = share_crypto::ShareIdentity::generate();
    share_crypto::save_identity(&s.share_path, &pw, s.keyfile.as_deref(), &id)?;
    let pk = id.pubkey_b64.clone();
    s.identity = Some(id);
    Ok(pk)
}


/// 添加联系人（同 key_id 覆盖 = 对方更新公钥）
#[tauri::command]
pub fn share_add_contact(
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
pub fn share_remove_contact(key_id: String, state: State<'_, Mutex<AppState>>) -> Result<(), String> {
    let s = lock_state(&state);
    let mut contacts = load_contacts(&s.contacts_path);
    let list = contacts.as_array_mut().ok_or("联系人文件损坏")?;
    list.retain(|c| c["key_id"] != serde_json::json!(key_id));
    save_contacts(&s.contacts_path, &contacts)
}


/// 加密选中文本 → 信封密文（收件人=联系人公钥）
#[tauri::command]
pub fn share_encrypt(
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
    share_crypto::encrypt_with_sender(pubkey, &text, &note, hybrid, &fp)
}


/// 解密信封（用本地身份）
#[tauri::command]
pub fn share_decrypt(
    envelope: String,
    state: State<'_, Mutex<AppState>>,
) -> Result<share_crypto::DecryptResult, String> {
    if envelope.len() > 4_000_000 {
        return Err("密文过大（>4MB），拒绝处理".into());
    }
    let s = lock_state(&state);
    let id = s.identity.as_ref().ok_or("尚未初始化分享身份，请先在设置中创建")?;
    let mut r = share_crypto::decrypt(id, &envelope)?;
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
pub fn share_reset(state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let mut s = lock_state(&state);
    let pw = s.master_password.clone().ok_or("未解锁，无法重置")?;
    let id = share_crypto::ShareIdentity::generate();
    share_crypto::save_identity(&s.share_path, &pw, s.keyfile.as_deref(), &id)?;
    let pk = id.pubkey_b64.clone();
    s.identity = Some(id);
    Ok(pk)
}
