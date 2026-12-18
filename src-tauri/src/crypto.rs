/// 加密核心模块
/// AES-256-GCM + Argon2id + zeroize 安全清零 + mlock 锁页防换出
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::RngCore;
use std::fs;
use std::path::Path;
use zeroize::Zeroize;

use crate::secure_mem;

// 文件标识：使用无意义字节，不暴露文件用途
const MAGIC: &[u8; 6] = &[0xA7, 0x3C, 0x91, 0xE4, 0x5B, 0x02];
const MAGIC_LEGACY: &[u8; 6] = b"PWBOOK"; // 兼容旧版文件
const VERSION: u16 = 1;
const SALT_SIZE: usize = 32;
const NONCE_SIZE: usize = 12;

// Argon2id 参数 (PRD 7.1)
const ARGON2_M: u32 = 65536; // 64 MB
const ARGON2_T: u32 = 3;
const ARGON2_P: u32 = 4;

/// Argon2id 密钥派生 → 32 字节 AES-256 密钥
fn derive_key(password: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let params = Params::new(ARGON2_M, ARGON2_T, ARGON2_P, Some(32))
        .map_err(|e| format!("KDF 参数错误: {e}"))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; 32];
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| format!("密钥派生失败: {e}"))?;
    Ok(key)
}

/// 加密并原子保存（写临时文件 → 替换）
pub fn encrypt_and_save(path: &Path, password: &str, plaintext: &str) -> Result<(), String> {
    let mut salt = [0u8; SALT_SIZE];
    rand::thread_rng().fill_bytes(&mut salt);

    let mut key = derive_key(password, &salt)?;
    // 锁页：防止密钥被换出到磁盘
    secure_mem::mlock_array(&key);

    let mut nonce_bytes = [0u8; NONCE_SIZE];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| format!("加密失败: {e}"))?;

    // 安全清零密钥 + 解除锁页
    key.zeroize();
    secure_mem::munlock_array(&key);

    // 构建文件: MAGIC + VERSION + salt_len + salt + params_len + params + nonce + ciphertext
    let params_json = serde_json::json!({"m": ARGON2_M, "t": ARGON2_T, "p": ARGON2_P});
    let params_bytes = params_json.to_string().into_bytes();

    let mut data = Vec::new();
    data.extend_from_slice(MAGIC);
    data.extend_from_slice(&VERSION.to_le_bytes());
    data.extend_from_slice(&(SALT_SIZE as u16).to_le_bytes());
    data.extend_from_slice(&salt);
    data.extend_from_slice(&(params_bytes.len() as u16).to_le_bytes());
    data.extend_from_slice(&params_bytes);
    data.extend_from_slice(&nonce_bytes);
    data.extend_from_slice(&ciphertext);

    // 原子替换
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, &data).map_err(|e| format!("写入临时文件失败: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("替换文件失败: {e}"))?;

    Ok(())
}

/// 解密文件，返回明文
pub fn decrypt_file(path: &Path, password: &str) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("读取文件失败: {e}"))?;

    if data.len() < 10 || (&data[0..6] != MAGIC && &data[0..6] != MAGIC_LEGACY) {
        return Err("非小小记录本文件".into());
    }

    let version = u16::from_le_bytes([data[6], data[7]]);
    if version != VERSION {
        return Err(format!("不支持的文件版本: {version}"));
    }

    let salt_len = u16::from_le_bytes([data[8], data[9]]) as usize;
    if data.len() < 10 + salt_len + 2 {
        return Err("文件格式无效".into());
    }
    let salt = &data[10..10 + salt_len];
    let params_len =
        u16::from_le_bytes([data[10 + salt_len], data[11 + salt_len]]) as usize;
    let header_len = 12 + salt_len + params_len;
    // 防止被篡改的 params_len 导致切片越界 panic
    if data.len() < header_len + NONCE_SIZE + 16 {
        return Err("文件内容不完整".into());
    }

    let rest = &data[header_len..];

    let nonce_bytes = &rest[..NONCE_SIZE];
    let ciphertext = &rest[NONCE_SIZE..];

    let mut key = derive_key(password, salt)?;
    // 锁页：防止密钥被换出到磁盘
    secure_mem::mlock_array(&key);

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let nonce = Nonce::from_slice(nonce_bytes);
    let result = cipher.decrypt(nonce, ciphertext);

    // 安全清零密钥 + 解除锁页
    key.zeroize();
    secure_mem::munlock_array(&key);

    match result {
        Ok(plaintext) => {
            String::from_utf8(plaintext).map_err(|e| format!("内容解码失败: {e}"))
        }
        Err(_) => Err("无法解锁（主密码错误或文件已损坏/被篡改）".into()),
    }
}

/// 创建空密码库
pub fn create_empty_vault(path: &Path, password: &str) -> Result<(), String> {
    encrypt_and_save(path, password, "")
}

/// 验证密码是否正确
#[allow(dead_code)]
pub fn verify_password(path: &Path, password: &str) -> bool {
    decrypt_file(path, password).is_ok()
}

// ── 迁移包 ─────────────────────────────────────────────

const PACK_MAGIC: &[u8; 6] = &[0xD3, 0x7F, 0x2A, 0xB8, 0x64, 0x19];
const PACK_MAGIC_LEGACY: &[u8; 6] = b"PWPACK"; // 兼容旧版

/// 加密迁移包：将 JSON payload 加密写入目标路径
pub fn encrypt_migration_package(
    save_path: &Path,
    password: &str,
    payload_json: &str,
) -> Result<(), String> {
    let mut salt = [0u8; SALT_SIZE];
    rand::thread_rng().fill_bytes(&mut salt);

    let mut key = derive_key(password, &salt)?;
    secure_mem::mlock_array(&key);

    let mut nonce_bytes = [0u8; NONCE_SIZE];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, payload_json.as_bytes())
        .map_err(|e| format!("迁移包加密失败: {e}"))?;

    key.zeroize();
    secure_mem::munlock_array(&key);

    let params_json = serde_json::json!({"m": ARGON2_M, "t": ARGON2_T, "p": ARGON2_P});
    let params_bytes = params_json.to_string().into_bytes();

    let mut data = Vec::new();
    data.extend_from_slice(PACK_MAGIC);
    data.extend_from_slice(&VERSION.to_le_bytes());
    data.extend_from_slice(&(SALT_SIZE as u16).to_le_bytes());
    data.extend_from_slice(&salt);
    data.extend_from_slice(&(params_bytes.len() as u16).to_le_bytes());
    data.extend_from_slice(&params_bytes);
    data.extend_from_slice(&nonce_bytes);
    data.extend_from_slice(&ciphertext);

    if let Some(parent) = save_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let tmp = save_path.with_extension("tmp");
    fs::write(&tmp, &data).map_err(|e| format!("写入迁移包失败: {e}"))?;
    fs::rename(&tmp, save_path).map_err(|e| format!("替换文件失败: {e}"))?;

    Ok(())
}

/// 解密迁移包：返回 JSON payload 明文
pub fn decrypt_migration_package(path: &Path, password: &str) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("读取迁移包失败: {e}"))?;

    if data.len() < 10 || (&data[0..6] != PACK_MAGIC && &data[0..6] != PACK_MAGIC_LEGACY) {
        return Err("非小小记录本迁移包文件".into());
    }

    let salt_len = u16::from_le_bytes([data[8], data[9]]) as usize;
    if data.len() < 10 + salt_len + 2 {
        return Err("迁移包格式无效".into());
    }
    let salt = &data[10..10 + salt_len];
    let params_len =
        u16::from_le_bytes([data[10 + salt_len], data[11 + salt_len]]) as usize;
    let header_len = 12 + salt_len + params_len;
    // 防止被篡改的 params_len 导致切片越界 panic
    if data.len() < header_len + NONCE_SIZE + 16 {
        return Err("迁移包内容不完整".into());
    }

    let rest = &data[header_len..];

    let nonce_bytes = &rest[..NONCE_SIZE];
    let ciphertext = &rest[NONCE_SIZE..];

    let mut key = derive_key(password, salt)?;
    secure_mem::mlock_array(&key);

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let nonce = Nonce::from_slice(nonce_bytes);
    let result = cipher.decrypt(nonce, ciphertext);

    key.zeroize();
    secure_mem::munlock_array(&key);

    match result {
        Ok(plaintext) => {
            String::from_utf8(plaintext).map_err(|e| format!("迁移包解码失败: {e}"))
        }
        Err(_) => Err("迁移包密码错误或文件已损坏".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("pwbook_test");
        let _ = fs::create_dir_all(&dir);
        dir.join(name)
    }

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let path = tmp_path("roundtrip.pwbook");
        let pw = "test_password_123";
        let content = "Hello, 密码本! Special chars: @#$%^&*()";

        encrypt_and_save(&path, pw, content).unwrap();
        let decrypted = decrypt_file(&path, pw).unwrap();
        assert_eq!(decrypted, content);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_wrong_password_fails() {
        let path = tmp_path("wrongpw.pwbook");
        encrypt_and_save(&path, "correct_password", "secret data").unwrap();

        let result = decrypt_file(&path, "wrong_password");
        assert!(result.is_err());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_empty_vault() {
        let path = tmp_path("empty.pwbook");
        create_empty_vault(&path, "my_secure_pw").unwrap();

        let content = decrypt_file(&path, "my_secure_pw").unwrap();
        assert_eq!(content, "");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_verify_password() {
        let path = tmp_path("verify.pwbook");
        create_empty_vault(&path, "good_pw_123").unwrap();

        assert!(verify_password(&path, "good_pw_123"));
        assert!(!verify_password(&path, "bad_pw"));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_file_format_magic() {
        let path = tmp_path("magic.pwbook");
        encrypt_and_save(&path, "pw12345678", "data").unwrap();

        let raw = fs::read(&path).unwrap();
        assert_eq!(&raw[0..6], MAGIC); // 当前版本的文件标识
        assert_eq!(u16::from_le_bytes([raw[6], raw[7]]), 1); // VERSION

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_overwrite_preserves_integrity() {
        let path = tmp_path("overwrite.pwbook");
        let pw = "stable_pw";

        encrypt_and_save(&path, pw, "version 1").unwrap();
        encrypt_and_save(&path, pw, "version 2 with more content").unwrap();

        let content = decrypt_file(&path, pw).unwrap();
        assert_eq!(content, "version 2 with more content");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_unicode_content() {
        let path = tmp_path("unicode.pwbook");
        let pw = "unicode_pw_test";
        let content = "微信: 账号wx_user 密码 Wx@Secure99!\n支付宝: 138xxxx5678\n🔐🔑🛡️";

        encrypt_and_save(&path, pw, content).unwrap();
        let decrypted = decrypt_file(&path, pw).unwrap();
        assert_eq!(decrypted, content);

        let _ = fs::remove_file(&path);
    }
}
