/// 认证节流模块
/// 错误计数持久化、锁定倒计时、重启不重置
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_ATTEMPTS: u32 = 5;
pub const LOCKOUT_SECONDS: u64 = 600; // 10 分钟
pub const MIN_PASSWORD_LENGTH: usize = 8;

#[derive(Serialize, Deserialize, Default)]
struct ThrottleData {
    errors: u32,
    lockout_until: u64, // unix timestamp
}

pub struct AuthManager {
    file: std::path::PathBuf,
    data: ThrottleData,
}

impl AuthManager {
    pub fn new(file: &Path) -> Self {
        let data = fs::read_to_string(file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self {
            file: file.to_path_buf(),
            data,
        }
    }

    fn save(&self) {
        if let Ok(json) = serde_json::to_string(&self.data) {
            let _ = fs::write(&self.file, json);
        }
    }

    fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    pub fn is_locked(&mut self) -> bool {
        if self.data.lockout_until == 0 {
            return false;
        }
        if Self::now() >= self.data.lockout_until {
            self.data.errors = 0;
            self.data.lockout_until = 0;
            self.save();
            return false;
        }
        true
    }

    pub fn remaining_lockout(&self) -> u64 {
        if self.data.lockout_until == 0 {
            return 0;
        }
        self.data.lockout_until.saturating_sub(Self::now())
    }

    pub fn remaining_attempts(&self) -> u32 {
        MAX_ATTEMPTS.saturating_sub(self.data.errors)
    }

    pub fn record_failure(&mut self) {
        self.data.errors += 1;
        if self.data.errors >= MAX_ATTEMPTS {
            self.data.lockout_until = Self::now() + LOCKOUT_SECONDS;
        }
        self.save();
    }

    pub fn reset(&mut self) {
        self.data.errors = 0;
        self.data.lockout_until = 0;
        self.save();
    }

    /// relaxed=true 为简单模式：仅校验长度（允许纯数字 PIN 场景）；
    /// 默认严格模式：黑名单 + 非纯数字 + 非重复/连续序列
    pub fn check_strength(password: &str, relaxed: bool) -> Result<(), String> {
        if password.len() < MIN_PASSWORD_LENGTH {
            return Err(format!(
                "主密码至少 {} 位，当前 {} 位",
                MIN_PASSWORD_LENGTH,
                password.len()
            ));
        }
        if relaxed {
            return Ok(());
        }
        // 弱口令硬拦截：离线爆破不受"5 次锁定"保护，常见口令必须拒绝
        if is_common(password) {
            return Err("该密码属于常见弱口令，极易被暴力破解，请更换".into());
        }
        if password.chars().all(|c| c.is_ascii_digit()) {
            return Err("主密码不能是纯数字（易被字典爆破）".into());
        }
        if is_repeat_or_sequential(password) {
            return Err("主密码不能是重复或连续字符序列（如 aaaaaaaa、12345678）".into());
        }
        Ok(())
    }
}


/// 常见弱口令黑名单（Top 级 + 中文场景高频），大小写不敏感
fn is_common(password: &str) -> bool {
    const COMMON: &[&str] = &[
        "password", "passwd", "passw0rd", "p@ssw0rd", "password1", "password123",
        "admin", "admin123", "administrator", "root", "iloveyou", "letmein",
        "welcome", "welcome1", "qwerty", "qwerty123", "qwertyuiop", "abc123456",
        "abcd1234", "12345678", "123456789", "1234567890", "11111111", "00000000",
        "12121212", "66666666", "88888888", "99999999", "a12345678", "asdasd",
        "monkey", "dragon", "sunshine", "princess", "football", "baseball",
        "superman", "batman", "trustno1", "starwars", "master", "hello",
        "changeme", "test1234", "user1234", "woaini", "aini1314",
    ];
    let lower = password.to_lowercase();
    COMMON.contains(&lower.as_str())
}

/// 全部同一字符，或单调递增/递减序列（12345678、abcdefgh）
fn is_repeat_or_sequential(password: &str) -> bool {
    let chars: Vec<char> = password.chars().collect();
    if chars.len() < MIN_PASSWORD_LENGTH {
        return false;
    }
    if chars.windows(2).all(|w| w[0] == w[1]) {
        return true;
    }
    let asc = chars.windows(2).all(|w| w[1] as i32 - w[0] as i32 == 1);
    let desc = chars.windows(2).all(|w| w[0] as i32 - w[1] as i32 == 1);
    asc || desc
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp_throttle(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("pwbook_test");
        let _ = fs::create_dir_all(&dir);
        dir.join(name)
    }

    #[test]
    fn test_password_strength_min_length() {
        assert!(AuthManager::check_strength("short", false).is_err());
        assert!(AuthManager::check_strength("1234567", false).is_err());
        assert!(AuthManager::check_strength("a_very_long_secure_password", false).is_ok());
    }

    #[test]
    fn test_password_strength_relaxed() {
        // 简单模式：纯数字/重复都放行，但长度仍要够
        assert!(AuthManager::check_strength("20261221", true).is_ok());
        assert!(AuthManager::check_strength("88888888", true).is_ok());
        assert!(AuthManager::check_strength("1234567", true).is_err());  // 长度不足仍拦
    }

    #[test]
    fn test_password_strength_blacklist() {
        assert!(AuthManager::check_strength("12345678", false).is_err());   // 常见+纯数字
        assert!(AuthManager::check_strength("password", false).is_err());
        assert!(AuthManager::check_strength("PASSWORD1", false).is_err());  // 大小写不敏感
        assert!(AuthManager::check_strength("88888888", false).is_err());   // 重复
        assert!(AuthManager::check_strength("abcdefgh", false).is_err());   // 连续
        assert!(AuthManager::check_strength("87654321", false).is_err());   // 倒连续
        assert!(AuthManager::check_strength("kx9#Tv2!Lm", false).is_ok());
        assert!(AuthManager::check_strength("woAIde5-Crm2026", false).is_ok());
    }

    #[test]
    fn test_throttle_initial_state() {
        let path = tmp_throttle("init.json");
        let _ = fs::remove_file(&path);
        let mut mgr = AuthManager::new(&path);

        assert!(!mgr.is_locked());
        assert_eq!(mgr.remaining_attempts(), MAX_ATTEMPTS);
        assert_eq!(mgr.remaining_lockout(), 0);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_throttle_records_failures() {
        let path = tmp_throttle("failures.json");
        let _ = fs::remove_file(&path);
        let mut mgr = AuthManager::new(&path);

        mgr.record_failure();
        assert_eq!(mgr.remaining_attempts(), MAX_ATTEMPTS - 1);
        assert!(!mgr.is_locked());

        mgr.record_failure();
        mgr.record_failure();
        mgr.record_failure();
        assert_eq!(mgr.remaining_attempts(), 1);
        assert!(!mgr.is_locked());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_throttle_locks_after_max() {
        let path = tmp_throttle("lockout.json");
        let _ = fs::remove_file(&path);
        let mut mgr = AuthManager::new(&path);

        for _ in 0..MAX_ATTEMPTS {
            mgr.record_failure();
        }

        assert!(mgr.is_locked());
        assert!(mgr.remaining_lockout() > 0);
        assert!(mgr.remaining_lockout() <= LOCKOUT_SECONDS);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_throttle_reset() {
        let path = tmp_throttle("reset.json");
        let _ = fs::remove_file(&path);
        let mut mgr = AuthManager::new(&path);

        mgr.record_failure();
        mgr.record_failure();
        mgr.reset();

        assert!(!mgr.is_locked());
        assert_eq!(mgr.remaining_attempts(), MAX_ATTEMPTS);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn test_throttle_persistence() {
        let path = tmp_throttle("persist.json");
        let _ = fs::remove_file(&path);

        // First instance records failures
        {
            let mut mgr = AuthManager::new(&path);
            mgr.record_failure();
            mgr.record_failure();
            mgr.record_failure();
        }

        // Second instance (simulating restart) should see persisted state
        {
            let mgr = AuthManager::new(&path);
            assert_eq!(mgr.remaining_attempts(), MAX_ATTEMPTS - 3);
        }

        let _ = fs::remove_file(&path);
    }
}
