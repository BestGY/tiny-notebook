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

    pub fn check_strength(password: &str) -> Result<(), String> {
        if password.len() < MIN_PASSWORD_LENGTH {
            return Err(format!(
                "主密码至少 {} 位，当前 {} 位",
                MIN_PASSWORD_LENGTH,
                password.len()
            ));
        }
        Ok(())
    }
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
        assert!(AuthManager::check_strength("short").is_err());
        assert!(AuthManager::check_strength("1234567").is_err());
        assert!(AuthManager::check_strength("12345678").is_ok());
        assert!(AuthManager::check_strength("a_very_long_secure_password").is_ok());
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
