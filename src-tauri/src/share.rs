/// 安全分享模块（端到端加密便签）
///
/// 身份 = X25519 静态密钥对 + ML-KEM-512 密钥对（NIST FIPS 203 标准参数集）
/// 信封：
///   TNS0: 纯 X25519 混合前 DH → 短密文（约 200 字符）
///   TNS1: X25519 + ML-KEM-512 双通道共享秘密 → 抗量子（约 1100 字符）
/// 共享秘密 = HKDF-SHA256(DH_ss [|| kem_ss]) → AES-256-GCM
/// 私钥身份文件 share.key 用主密码加密，与 vault 同目录（随密码本迁移）。
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use ml_kem::array::Array;
use ml_kem::kem::{Decapsulate, Encapsulate};
use ml_kem::{EncodedSizeUser, KemCore, MlKem512, MlKem512Params};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use zeroize::Zeroize;

type Ek = <MlKem512 as KemCore>::EncapsulationKey;
type Dk = <MlKem512 as KemCore>::DecapsulationKey;

const HKDF_SALT: &[u8] = b"tinynotebook-share-v1";
const INFO_V0: &[u8] = b"aes-256-gcm-x25519";
const INFO_V1: &[u8] = b"aes-256-gcm-hybrid";
const PK_PREFIX: &str = "TNPK1:";

// ── HKDF-SHA256（RFC 5869，单段 expand 足够 32 字节）────
fn hkdf_sha256(salt: &[u8], ikm: &[u8], info: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(salt).expect("hmac key");
    mac.update(ikm);
    let prk = mac.finalize().into_bytes();

    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&prk).expect("hmac key");
    mac.update(info);
    mac.update(&[1u8]);
    let okm = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&okm[..32]);
    out
}

// ── base64（复用 lib.rs 的无依赖实现）──────────────────
use crate::{b64_decode, b64_encode};

// ── 身份结构 ───────────────────────────────────────────
#[derive(Serialize, Deserialize)]
struct IdentityJson {
    x_prv: String,  // base64 32B
    ml_dk: String,  // base64 1632B (512)
    created: String,
}

#[derive(Clone)]
pub struct ShareIdentity {
    x_prv: [u8; 32],
    ml_dk_bytes: Vec<u8>,
    pub pubkey_b64: String,
    pub fingerprint: String,
}

impl Drop for ShareIdentity {
    fn drop(&mut self) {
        self.x_prv.zeroize();
        self.ml_dk_bytes.zeroize();
    }
}

impl ShareIdentity {
    fn from_secret(x_prv: [u8; 32], ml_dk_bytes: Vec<u8>) -> Self {
        // 公钥 = x25519 pub(32) || ml-kem ek(800)
        let x_pub = x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(x_prv));
        let dk = dk_from_bytes(&ml_dk_bytes);
        let ek_bytes = dk.encapsulation_key().as_bytes().to_vec();
        let mut pub_bytes = Vec::with_capacity(832);
        pub_bytes.extend_from_slice(x_pub.as_bytes());
        pub_bytes.extend_from_slice(&ek_bytes);
        let fingerprint = fingerprint_of(&pub_bytes);
        Self {
            x_prv,
            ml_dk_bytes,
            pubkey_b64: format!("{}{}", PK_PREFIX, b64_encode(&pub_bytes)),
            fingerprint,
        }
    }

    /// 生成新身份（首次使用分享功能时）
    pub fn generate() -> Self {
        let secret = x25519_dalek::StaticSecret::random_from_rng(OsRng);
        let x_prv = secret.to_bytes();
        let (dk, _ek) = MlKem512::generate(&mut OsRng);
        let ml_dk_bytes = dk.as_bytes().to_vec();
        Self::from_secret(x_prv, ml_dk_bytes)
    }

    fn generate_inner() -> Self {
        Self::generate()
    }

    /// 序列化（供加密落盘）
    pub fn to_json(&self, created: &str) -> String {
        serde_json::json!({
            "x_prv": b64_encode(&self.x_prv),
            "ml_dk": b64_encode(&self.ml_dk_bytes),
            "created": created,
        })
        .to_string()
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(s).map_err(|_| "身份文件格式无效".to_string())?;
        let xb = b64_decode(
            v["x_prv"].as_str().ok_or("身份文件缺少 x_prv")?,
        )?;
        let dk = b64_decode(v["ml_dk"].as_str().ok_or("身份文件缺少 ml_dk")?)?;
        if xb.len() != 32 || dk.len() != 1632 {
            return Err("身份文件长度异常".into());
        }
        let mut x_prv = [0u8; 32];
        x_prv.copy_from_slice(&xb);
        Ok(Self::from_secret(x_prv, dk))
    }
}

fn dk_from_bytes(bytes: &[u8]) -> Dk {
    let arr = Array::<u8, <Dk as EncodedSizeUser>::EncodedSize>::clone_from_slice(bytes);
    Dk::from_bytes(&arr)
}

fn ek_from_bytes(bytes: &[u8]) -> Result<Ek, String> {
    if bytes.len() != 800 {
        return Err("公钥中 ML-KEM 部分长度异常".into());
    }
    let arr = Array::<u8, <Ek as EncodedSizeUser>::EncodedSize>::clone_from_slice(bytes);
    Ok(Ek::from_bytes(&arr))
}

/// 公钥指纹：sha256(pub_bytes) 前 10 个 hex，分组显示
pub fn fingerprint_of(pub_bytes: &[u8]) -> String {
    let h = Sha256::digest(pub_bytes);
    let hex: String = h[..5].iter().map(|b| format!("{:02x}", b)).collect();
    format!("{}-{}", &hex[..5], &hex[5..])
}

/// 解析联系人公钥字符串 → (x25519 pub, ek bytes, key_id)
fn parse_pubkey(pk: &str) -> Result<([u8; 32], Vec<u8>, Vec<u8>), String> {
    let b64 = pk
        .trim()
        .strip_prefix(PK_PREFIX)
        .ok_or("公钥应以 TNPK1: 开头")?;
    let raw = b64_decode(b64)?;
    if raw.len() != 832 {
        return Err(format!("公钥长度应为 832 字节，实际 {}", raw.len()));
    }
    let mut x_pub = [0u8; 32];
    x_pub.copy_from_slice(&raw[..32]);
    let ek = raw[32..].to_vec();
    let h = Sha256::digest(&raw);
    let key_id = h[..8].to_vec();
    Ok((x_pub, ek, key_id))
}

// ── 加密信封 ───────────────────────────────────────────
#[derive(Serialize, Deserialize, Debug)]
pub struct DecryptResult {
    pub text: String,
    pub note: String,
    pub mode: String,
    pub from_me: bool,
    /// 发送者指纹（旧密文无此字段时为空串）
    pub sender: String,
}

/// 用接收方公钥加密。hybrid=true → TNS1（抗量子），false → TNS0（短）
pub fn encrypt(recipient_pubkey: &str, text: &str, note: &str, hybrid: bool) -> Result<String, String> {
    encrypt_with_sender(recipient_pubkey, text, note, hybrid, "")
}

/// sender_fp：发送者身份指纹，写入密文 payload，接收端可显示"来自"
pub fn encrypt_with_sender(recipient_pubkey: &str, text: &str, note: &str, hybrid: bool, sender_fp: &str) -> Result<String, String> {
    let (x_pub, ek_bytes, key_id) = parse_pubkey(recipient_pubkey)?;

    // X25519 临时密钥封装
    let eph = x25519_dalek::EphemeralSecret::random_from_rng(OsRng);
    let eph_pub = x25519_dalek::PublicKey::from(&eph);
    let ss_x = eph.diffie_hellman(&x25519_dalek::PublicKey::from(x_pub));

    let mut combined: Vec<u8> = ss_x.as_bytes().to_vec();
    let mut ml_ct: Vec<u8> = Vec::new();
    let info: &[u8];
    if hybrid {
        let ek = ek_from_bytes(&ek_bytes)?;
        let (ct, ss_k) = ek
            .encapsulate(&mut OsRng)
            .map_err(|_| "ML-KEM 封装失败".to_string())?;
        combined.extend_from_slice(ss_k.as_slice());
        ml_ct = ct.to_vec();
        info = INFO_V1;
    } else {
        info = INFO_V0;
    }

    let mut key = hkdf_sha256(HKDF_SALT, &combined, info);
    combined.zeroize();

    let payload = serde_json::json!({ "t": text, "n": note, "f": sender_fp }).to_string();
    let mut nonce = [0u8; 12];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut nonce);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce), payload.as_bytes())
        .map_err(|_| "加密失败".to_string())?;
    key.zeroize();

    // 布局: key_id(8) || eph_pub(32) || [ml_ct(768)] || nonce(12) || ct
    let mut buf = Vec::new();
    buf.extend_from_slice(&key_id);
    buf.extend_from_slice(eph_pub.as_bytes());
    if hybrid {
        buf.extend_from_slice(&ml_ct);
    }
    buf.extend_from_slice(&nonce);
    buf.extend_from_slice(&ct);

    let prefix = if hybrid { "TNS1:" } else { "TNS0:" };
    Ok(format!("{}{}", prefix, b64_encode(&buf)))
}

/// 用本地身份解密信封
pub fn decrypt(identity: &ShareIdentity, envelope: &str) -> Result<DecryptResult, String> {
    let env = envelope.trim();
    let (hybrid, b64) = if let Some(rest) = env.strip_prefix("TNS1:") {
        (true, rest)
    } else if let Some(rest) = env.strip_prefix("TNS0:") {
        (false, rest)
    } else {
        return Err("密文应以 TNS0: 或 TNS1: 开头，请确认复制完整".into());
    };
    let raw = b64_decode(b64)?;
    let head = if hybrid { 8 + 32 + 768 + 12 } else { 8 + 32 + 12 };
    if raw.len() < head + 16 {
        return Err("密文不完整".into());
    }
    let key_id = &raw[..8];
    let eph_pub_bytes = &raw[8..40];
    let mut cursor = 40usize;
    let ml_ct = if hybrid {
        let c = &raw[cursor..cursor + 768];
        cursor += 768;
        Some(c.to_vec())
    } else {
        None
    };
    let nonce = &raw[cursor..cursor + 12];
    let ct = &raw[cursor + 12..];

    // 计算本身份公钥的 key_id，校验是否发给我
    let x_pub = x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(identity.x_prv));
    let dk = dk_from_bytes(&identity.ml_dk_bytes);
    let mut pub_bytes = Vec::with_capacity(832);
    pub_bytes.extend_from_slice(x_pub.as_bytes());
    pub_bytes.extend_from_slice(dk.encapsulation_key().as_bytes().as_slice());
    let my_key_id = Sha256::digest(&pub_bytes);
    if &my_key_id[..8] != key_id {
        return Err("这段密文不是发给你的（收件密钥不匹配）".into());
    }

    // X25519 解封
    let secret = x25519_dalek::StaticSecret::from(identity.x_prv);
    let mut eph_pub = [0u8; 32];
    eph_pub.copy_from_slice(eph_pub_bytes);
    let ss_x = secret.diffie_hellman(&x25519_dalek::PublicKey::from(eph_pub));

    let mut combined: Vec<u8> = ss_x.as_bytes().to_vec();
    let info: &[u8];
    if let Some(ml_ct) = ml_ct {
        let arr = Array::<u8, _>::clone_from_slice(&ml_ct);
        let ss_k = dk
            .decapsulate(&arr)
            .map_err(|_| "ML-KEM 解封失败".to_string())?;
        combined.extend_from_slice(ss_k.as_slice());
        info = INFO_V1;
    } else {
        info = INFO_V0;
    }

    let mut key = hkdf_sha256(HKDF_SALT, &combined, info);
    combined.zeroize();
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let pt = cipher
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| "解密失败：密文被篡改或密钥不符".to_string())?;
    key.zeroize();

    let payload: serde_json::Value = serde_json::from_slice(&pt)
        .map_err(|_| "明文格式无效（密文可能被篡改）".to_string())?;
    Ok(DecryptResult {
        text: payload["t"].as_str().unwrap_or("").to_string(),
        note: payload["n"].as_str().unwrap_or("").to_string(),
        mode: if hybrid { "抗量子混合" } else { "标准" }.into(),
        from_me: false,
        sender: payload["f"].as_str().unwrap_or("").to_string(),
    })
}

// ── 身份文件（用主密码加密，复用 crypto 信封格式）──────
pub fn save_identity(path: &Path, master_password: &str, keyfile: Option<&[u8]>, identity: &ShareIdentity) -> Result<(), String> {
    let json = identity.to_json(&crate::chrono_now());
    crate::crypto::encrypt_and_save(path, master_password, keyfile, &json)
}

/// 用会话密钥保存身份（无额外 KDF，改密/启停二因子提交时用）
pub fn save_identity_with_key(path: &Path, vk: &crate::crypto::VaultKey, identity: &ShareIdentity) -> Result<(), String> {
    let json = identity.to_json(&crate::chrono_now());
    crate::crypto::encrypt_and_save_with_key(path, vk, &json)
}

/// 用会话密钥加载身份：解锁全程单次 KDF（安全-1 效率-1）
pub fn load_identity_with_key(path: &Path, vk: &crate::crypto::VaultKey) -> Result<Option<ShareIdentity>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let json = crate::crypto::decrypt_with_key(path, vk)?;
    Ok(Some(ShareIdentity::from_json(&json)?))
}

/// 解锁期加载身份（安全-1/效率-1）：优先复用会话密钥（零额外 KDF）；
/// 旧格式文件（salt 与会话库不同）回退口令派生并返回 needs_rekey=true，调用方重写后即永久单次 KDF
pub fn load_identity_smart(
    path: &Path,
    vk: &crate::crypto::VaultKey,
    password: &str,
    keyfile: Option<&[u8]>,
) -> (Option<ShareIdentity>, bool) {
    if !path.exists() {
        return (None, false);
    }
    if let Ok(json) = crate::crypto::decrypt_with_key(path, vk) {
        return (ShareIdentity::from_json(&json).ok(), false);
    }
    match load_identity(path, password, keyfile) {
        Ok(Some(id)) => (Some(id), true),
        _ => (None, false),
    }
}

pub fn load_identity(path: &Path, master_password: &str, keyfile: Option<&[u8]>) -> Result<Option<ShareIdentity>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let json = crate::crypto::decrypt_file(path, master_password, keyfile)?;
    Ok(Some(ShareIdentity::from_json(&json)?))
}

// ── 单元测试 ───────────────────────────────────────────
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_identity_pubkey_consistency() {
        let id = ShareIdentity::generate_inner();
        assert!(id.pubkey_b64.starts_with(PK_PREFIX));
        assert_eq!(id.fingerprint.len(), 11); // xxxxx-xxxxx
        // 序列化往返
        let json = id.to_json("2026-12-18");
        let id2 = ShareIdentity::from_json(&json).unwrap();
        assert_eq!(id.pubkey_b64, id2.pubkey_b64);
        assert_eq!(id.fingerprint, id2.fingerprint);
    }

    #[test]
    fn test_encrypt_decrypt_roundtrip_v0_v1() {
        let alice = ShareIdentity::generate_inner();
        let bob = ShareIdentity::generate_inner();

        for hybrid in [false, true] {
            let env = encrypt(&bob.pubkey_b64, "wifi密码: S3cret!", "家里wifi", hybrid).unwrap();
            let r = decrypt(&bob, &env).unwrap();
            assert_eq!(r.text, "wifi密码: S3cret!");
            assert_eq!(r.note, "家里wifi");
        }
    }

    #[test]
    fn test_decrypt_wrong_recipient_fails() {
        let alice = ShareIdentity::generate_inner();
        let bob = ShareIdentity::generate_inner();
        let carol = ShareIdentity::generate_inner();
        let env = encrypt(&bob.pubkey_b64, "secret", "", false).unwrap();
        // carol 收到发给 bob 的密文
        let e = decrypt(&carol, &env).unwrap_err();
        assert!(e.contains("不是发给你的"));
        // alice 也不能解（但注意 alice 没参与，同样 key_id 不匹配）
        assert!(decrypt(&alice, &env).is_err());
    }

    #[test]
    fn test_tampered_ciphertext_fails() {
        let bob = ShareIdentity::generate_inner();
        let env = encrypt(&bob.pubkey_b64, "important", "", true).unwrap();
        let mut chars: Vec<char> = env.chars().collect();
        // 破坏 base64 尾部一个字符
        let n = chars.len();
        chars[n - 5] = if chars[n - 5] == 'A' { 'B' } else { 'A' };
        let bad: String = chars.into_iter().collect();
        assert!(decrypt(&bob, &bad).is_err());
    }

    #[test]
    fn test_bad_prefix_and_garbage() {
        let bob = ShareIdentity::generate_inner();
        assert!(decrypt(&bob, "hello world").is_err());
        assert!(decrypt(&bob, "TNS0:!!!not-base64!!!").is_err());
        assert!(decrypt(&bob, "TNS0:aGk=").is_err()); // 太短
    }

    #[test]
    fn test_pubkey_validation() {
        assert!(parse_pubkey("xxxx").is_err()); // 无 TNPK1: 前缀
        assert!(parse_pubkey("TNPK1:short").is_err()); // 长度不对
    }

    #[test]
    fn test_hybrid_is_longer() {
        let bob = ShareIdentity::generate_inner();
        let short = encrypt(&bob.pubkey_b64, "x", "", false).unwrap();
        let long = encrypt(&bob.pubkey_b64, "x", "", true).unwrap();
        assert!(long.len() > short.len() + 900); // ml-kem ct 768B ≈ 1024 base64
        assert!(short.len() < 300); // 日常转发足够短
    }
}
