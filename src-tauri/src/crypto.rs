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

// Argon2id 默认参数（v1.4 起 256MB/5 轮，把离线爆破成本提高约 6 倍；
// 旧文件仍按其头部记录的参数解密，无感共存）
const ARGON2_M: u32 = 262144; // 256 MB
const ARGON2_T: u32 = 5;
const ARGON2_P: u32 = 4;

/// 从文件头解析 Argon2 参数（JSON）。解析失败或越界时回退默认值。
/// 回退是安全的：旧版本文件写入的即默认参数，JSON 损坏时文件本身已不可信。
fn parse_params(bytes: &[u8]) -> (u32, u32, u32) {
    let fallback = (ARGON2_M, ARGON2_T, ARGON2_P);
    let v: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(_) => return fallback,
    };
    let m = v.get("m").and_then(|x| x.as_u64()).unwrap_or(ARGON2_M as u64) as u32;
    let t = v.get("t").and_then(|x| x.as_u64()).unwrap_or(ARGON2_T as u64) as u32;
    let p = v.get("p").and_then(|x| x.as_u64()).unwrap_or(ARGON2_P as u64) as u32;
    // Argon2 规范约束 m >= 8*p（KiB vs 并行度）：用原始值检查，不满足视为损坏头
    if (m as u64) < 8 * (p as u64) {
        return fallback;
    }
    // 合理性钳制：防被篡改的头触发超大内存分配（旧上限 4GiB/20 轮/32 线程可被
    // 恶意文件头诱导 OOM）。默认 256MB/5/4，上限留约 4 倍余量给未来调参。
    (m.clamp(65536, 1_048_576), t.clamp(1, 10), p.clamp(1, 8))
}

/// Argon2id 密钥派生 → 32 字节 AES-256 密钥
/// IKM = 主密码 || 密钥文件字节（二因子，可选）——两者缺一不可
fn derive_key(
    password: &str,
    salt: &[u8],
    keyfile: Option<&[u8]>,
    m: u32,
    t: u32,
    p: u32,
) -> Result<[u8; 32], String> {
    let params = Params::new(m, t, p, Some(32))
        .map_err(|e| format!("KDF 参数错误: {e}"))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut ikm: Vec<u8> = password.as_bytes().to_vec();
    if let Some(k) = keyfile {
        ikm.extend_from_slice(k);
    }
    let mut key = [0u8; 32];
    let r = argon2.hash_password_into(&ikm, salt, &mut key);
    ikm.zeroize();
    r.map_err(|e| format!("密钥派生失败: {e}"))?;
    Ok(key)
}


/// 原子写：随机临时名 + fsync + rename（防崩溃截断库、防固定 .tmp 名残留/竞争）
fn atomic_write(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
    }
    let mut rnd = [0u8; 4];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut rnd);
    let tmp = path.with_extension(format!("tmp.{:08x}", u32::from_le_bytes(rnd)));
    let r = (|| -> Result<(), String> {
        let mut f = fs::File::create(&tmp).map_err(|e| format!("创建临时文件失败: {e}"))?;
        f.write_all(data).map_err(|e| format!("写入临时文件失败: {e}"))?;
        f.sync_all().map_err(|e| format!("落盘失败: {e}"))?;
        drop(f);
        fs::rename(&tmp, path).map_err(|e| format!("替换文件失败: {e}"))?;
        Ok(())
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

/// 会话级密钥缓存：解锁时派生一次，保存复用（同 salt 同参数 + 每次新随机 nonce）。
/// 这是 KeePass 等的标准做法——KDF 防的是离线爆破，与会话内保存频率无关。
/// nonce 绝不复用是 AES-GCM 的硬要求，本结构每次加密都新生成。
pub struct VaultKey {
    key: [u8; 32],
    salt: Vec<u8>,
    params: (u32, u32, u32),
}

impl Drop for VaultKey {
    fn drop(&mut self) {
        self.key.zeroize();
        secure_mem::munlock_array(&self.key);
    }
}

/// 解密并返回会话密钥（供后续保存复用）
pub fn decrypt_file_take_key(
    path: &Path,
    password: &str,
    keyfile: Option<&[u8]>,
) -> Result<(String, VaultKey), String> {
    let data = std::fs::read(path).map_err(|e| format!("读取文件失败: {e}"))?;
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
    let salt = data[10..10 + salt_len].to_vec();
    let params_len = u16::from_le_bytes([data[10 + salt_len], data[11 + salt_len]]) as usize;
    let header_len = 12 + salt_len + params_len;
    if data.len() < header_len + NONCE_SIZE + 16 {
        return Err("文件内容不完整".into());
    }
    let (m, t, p) = parse_params(&data[12 + salt_len..header_len]);
    let rest = &data[header_len..];
    let nonce_bytes = &rest[..NONCE_SIZE];
    let ciphertext = &rest[NONCE_SIZE..];

    let mut key = derive_key(password, &salt, keyfile, m, t, p)?;
    secure_mem::mlock_array(&key);

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
    let nonce = Nonce::from_slice(nonce_bytes);
    let result = cipher.decrypt(nonce, ciphertext);
    match result {
        Ok(plaintext) => {
            match String::from_utf8(plaintext) {
                Ok(text) => Ok((text, VaultKey { key, salt, params: (m, t, p) })),
                Err(e) => {
                    // 此路径密钥未移交 VaultKey，必须手动清零（否则明文密钥驻留内存）
                    key.zeroize();
                    secure_mem::munlock_array(&key);
                    Err(format!("内容解码失败: {e}"))
                }
            }
        }
        Err(_) => {
            key.zeroize();
            secure_mem::munlock_array(&key);
            Err("无法解锁（主密码错误或文件已损坏/被篡改）".into())
        }
    }
}

/// 用缓存密钥加密保存（新随机 nonce，同 salt/参数）
pub fn encrypt_and_save_with_key(path: &Path, vk: &VaultKey, plaintext: &str) -> Result<(), String> {
    let mut nonce_bytes = [0u8; NONCE_SIZE];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);

    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&vk.key));
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|e| format!("加密失败: {e}"))?;

    let params_json = serde_json::json!({"m": vk.params.0, "t": vk.params.1, "p": vk.params.2});
    let params_bytes = params_json.to_string().into_bytes();

    let mut data = Vec::new();
    data.extend_from_slice(MAGIC);
    data.extend_from_slice(&VERSION.to_le_bytes());
    data.extend_from_slice(&(vk.salt.len() as u16).to_le_bytes());
    data.extend_from_slice(&vk.salt);
    data.extend_from_slice(&(params_bytes.len() as u16).to_le_bytes());
    data.extend_from_slice(&params_bytes);
    data.extend_from_slice(&nonce_bytes);
    data.extend_from_slice(&ciphertext);

    atomic_write(path, &data)
}

/// 加密并原子保存（写临时文件 → 替换）
pub fn encrypt_and_save(
    path: &Path,
    password: &str,
    keyfile: Option<&[u8]>,
    plaintext: &str,
) -> Result<(), String> {
    let mut salt = [0u8; SALT_SIZE];
    rand::thread_rng().fill_bytes(&mut salt);

    let mut key = derive_key(password, &salt, keyfile, ARGON2_M, ARGON2_T, ARGON2_P)?;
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

    atomic_write(path, &data)
}

/// 解密文件，返回明文
pub fn decrypt_file(path: &Path, password: &str, keyfile: Option<&[u8]>) -> Result<String, String> {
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

    // 从文件头读取 KDF 参数（损坏时回退默认值）
    let (m, t, p) = parse_params(&data[12 + salt_len..header_len]);
    let rest = &data[header_len..];

    let nonce_bytes = &rest[..NONCE_SIZE];
    let ciphertext = &rest[NONCE_SIZE..];

    let mut key = derive_key(password, salt, keyfile, m, t, p)?;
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
pub fn create_empty_vault(path: &Path, password: &str, keyfile: Option<&[u8]>) -> Result<(), String> {
    encrypt_and_save(path, password, keyfile, "")
}

/// 验证密码是否正确
#[allow(dead_code)]
pub fn verify_password(path: &Path, password: &str, keyfile: Option<&[u8]>) -> bool {
    decrypt_file(path, password, keyfile).is_ok()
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

    let mut key = derive_key(password, &salt, None, ARGON2_M, ARGON2_T, ARGON2_P)?;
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
    let mut rnd = [0u8; 4];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut rnd);
    let tmp = save_path.with_extension(format!("tmp.{:08x}", u32::from_le_bytes(rnd)));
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
    // 与主库一致：校验版本号（旧上限实现漏检）
    let version = u16::from_le_bytes([data[6], data[7]]);
    if version != VERSION {
        return Err(format!("不支持的迁移包版本: {version}"));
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

    // 从文件头读取 KDF 参数（损坏时回退默认值）
    let (m, t, p) = parse_params(&data[12 + salt_len..header_len]);
    let rest = &data[header_len..];

    let nonce_bytes = &rest[..NONCE_SIZE];
    let ciphertext = &rest[NONCE_SIZE..];

    let mut key = derive_key(password, salt, None, m, t, p)?;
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

        encrypt_and_save(&path, pw, None, content).unwrap();
        let decrypted = decrypt_file(&path, pw, None).unwrap();
        assert_eq!(decrypted, content);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_wrong_password_fails() {
        let path = tmp_path("wrongpw.pwbook");
        encrypt_and_save(&path, "correct_password", None, "secret data").unwrap();

        let result = decrypt_file(&path, "wrong_password", None);
        assert!(result.is_err());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_empty_vault() {
        let path = tmp_path("empty.pwbook");
        create_empty_vault(&path, "my_secure_pw", None).unwrap();

        let content = decrypt_file(&path, "my_secure_pw", None).unwrap();
        assert_eq!(content, "");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_verify_password() {
        let path = tmp_path("verify.pwbook");
        create_empty_vault(&path, "good_pw_123", None).unwrap();

        assert!(verify_password(&path, "good_pw_123", None));
        assert!(!verify_password(&path, "bad_pw", None));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_file_format_magic() {
        let path = tmp_path("magic.pwbook");
        encrypt_and_save(&path, "pw12345678", None, "data").unwrap();

        let raw = fs::read(&path).unwrap();
        assert_eq!(&raw[0..6], MAGIC); // 当前版本的文件标识
        assert_eq!(u16::from_le_bytes([raw[6], raw[7]]), 1); // VERSION

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_overwrite_preserves_integrity() {
        let path = tmp_path("overwrite.pwbook");
        let pw = "stable_pw";

        encrypt_and_save(&path, pw, None, "version 1").unwrap();
        encrypt_and_save(&path, pw, None, "version 2 with more content").unwrap();

        let content = decrypt_file(&path, pw, None).unwrap();
        assert_eq!(content, "version 2 with more content");

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_unicode_content() {
        let path = tmp_path("unicode.pwbook");
        let pw = "unicode_pw_test";
        let content = "微信: 账号wx_user 密码 Wx@Secure99!\n支付宝: 138xxxx5678\n🔐🔑🛡️";

        encrypt_and_save(&path, pw, None, content).unwrap();
        let decrypted = decrypt_file(&path, pw, None).unwrap();
        assert_eq!(decrypted, content);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_params_parsed_from_header() {
        // 正常头 → 原样读出（v1.4 默认已升级为 256MB/5 轮，此处显式验证读头而非用常量）
        let (m, t, p) = parse_params(br#"{"m":65536,"t":3,"p":4}"#);
        assert_eq!((m, t, p), (65536, 3, 4));
        // 新默认参数头
        let (m, t, p) = parse_params(br#"{"m":262144,"t":5,"p":4}"#);
        assert_eq!((m, t, p), (ARGON2_M, ARGON2_T, ARGON2_P));
        // 自定义参数应被读出
        let (m, t, p) = parse_params(br#"{"m":131072,"t":5,"p":8}"#);
        assert_eq!((m, t, p), (131072, 5, 8));
        // 损坏 JSON → 回退默认
        let (m, t, p) = parse_params(b"not json");
        assert_eq!((m, t, p), (ARGON2_M, ARGON2_T, ARGON2_P));
        // 超大参数 → 钳制到安全上限（P1-3：旧上限 4GiB 可被诱导 OOM）
        let (m, t, p) = parse_params(br#"{"m":999999999,"t":999,"p":999}"#);
        assert_eq!((m, t, p), (1_048_576, 10, 8));
        // m < 8*p → 视为损坏头回退默认（Argon2 规范约束：32 < 8×8）
        let (m, t, p) = parse_params(br#"{"m":32,"t":3,"p":8}"#);
        assert_eq!((m, t, p), (ARGON2_M, ARGON2_T, ARGON2_P));
    }

    #[test]
    fn test_file_with_custom_params_roundtrip() {
        // 手工构造一个使用不同 KDF 参数的文件，验证解密真的读头而不是用编译期常量
        let path = tmp_path("customparams.pwbook");
        let pw = "custom_params_pw";
        let (m, t, p) = (65536u32, 1u32, 1u32); // 钳制下限（64MB），t=1 派生快

        let mut salt = [0u8; SALT_SIZE];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut salt);
        let key = derive_key(pw, &salt, None, m, t, p).unwrap();
        let mut nonce_bytes = [0u8; NONCE_SIZE];
        rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut nonce_bytes);
        let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key));
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), "custom params content".as_bytes())
            .unwrap();

        let params_bytes = serde_json::json!({"m": m, "t": t, "p": p}).to_string().into_bytes();
        let mut data = Vec::new();
        data.extend_from_slice(MAGIC);
        data.extend_from_slice(&VERSION.to_le_bytes());
        data.extend_from_slice(&(SALT_SIZE as u16).to_le_bytes());
        data.extend_from_slice(&salt);
        data.extend_from_slice(&(params_bytes.len() as u16).to_le_bytes());
        data.extend_from_slice(&params_bytes);
        data.extend_from_slice(&nonce_bytes);
        data.extend_from_slice(&ct);
        fs::write(&path, &data).unwrap();

        // 用读头参数解密 → 成功
        assert_eq!(decrypt_file(&path, pw, None).unwrap(), "custom params content");

        let _ = fs::remove_file(&path);
    }
}
