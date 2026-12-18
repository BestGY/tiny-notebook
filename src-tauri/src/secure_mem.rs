/// 安全内存模块
/// 防止敏感数据（主密码、派生密钥）被操作系统换页到磁盘
///
/// Windows: VirtualLock / VirtualUnlock
/// Unix:    mlock / munlock

#[cfg(target_os = "windows")]
mod platform {
    extern "system" {
        fn VirtualLock(lpAddress: *mut u8, dwSize: usize) -> i32;
        fn VirtualUnlock(lpAddress: *mut u8, dwSize: usize) -> i32;
    }

    /// 锁定内存页，禁止换出到磁盘。返回是否成功。
    pub fn lock(addr: *mut u8, len: usize) -> bool {
        if len == 0 {
            return true;
        }
        unsafe { VirtualLock(addr, len) != 0 }
    }

    /// 解锁内存页，允许操作系统正常管理。
    pub fn unlock(addr: *mut u8, len: usize) {
        if len == 0 {
            return;
        }
        unsafe {
            VirtualUnlock(addr, len);
        }
    }
}

#[cfg(unix)]
mod platform {
    extern "C" {
        fn mlock(addr: *const u8, len: usize) -> i32;
        fn munlock(addr: *const u8, len: usize) -> i32;
    }

    pub fn lock(addr: *mut u8, len: usize) -> bool {
        if len == 0 {
            return true;
        }
        unsafe { mlock(addr, len) == 0 }
    }

    pub fn unlock(addr: *mut u8, len: usize) {
        if len == 0 {
            return;
        }
        unsafe {
            munlock(addr, len);
        }
    }
}

/// 对一块内存区域加锁页保护（禁止 swap 到磁盘）
#[allow(dead_code)]
pub fn mlock(data: &[u8]) -> bool {
    platform::lock(data.as_ptr() as *mut u8, data.len())
}

/// 解除锁页保护
#[allow(dead_code)]
pub fn munlock(data: &[u8]) {
    platform::unlock(data.as_ptr() as *mut u8, data.len())
}

/// 对固定大小数组加锁（用于密钥）
pub fn mlock_array<const N: usize>(arr: &[u8; N]) -> bool {
    platform::lock(arr.as_ptr() as *mut u8, N)
}

/// 对固定大小数组解锁
pub fn munlock_array<const N: usize>(arr: &[u8; N]) {
    platform::unlock(arr.as_ptr() as *mut u8, N)
}
