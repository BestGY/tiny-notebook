// Windows 平台层：防截屏/剪贴板/单实例/DPAPI/退出落盘（自 lib.rs 拆分，v1.5.13）
use crate::crypto;
use crate::encoding::{b64_decode, b64_encode};
use crate::state::{lock_state, AppState};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Manager, State};
use zeroize::Zeroize;


// ── 防截屏 FFI ────────────────────────────────────────
#[cfg(target_os = "windows")]
extern "system" {
    pub(crate) fn SetWindowDisplayAffinity(hwnd: isize, affinity: u32) -> i32;
}
#[cfg(target_os = "windows")]
pub(crate) const WDA_EXCLUDEFROMCAPTURE: u32 = 0x00000011;


// ── 剪贴板清除（复制即清 R9）───────────────────────────
// 前端 navigator.clipboard 在窗口失焦时会被 WebView2 拒绝（NotAllowedError），
// 改由 Rust 侧 Win32 EmptyClipboard 执行；剪贴板被其他程序短暂占用时重试几次。
#[cfg(target_os = "windows")]
extern "system" {
    fn OpenClipboard(h: *const std::ffi::c_void) -> i32;
    fn EmptyClipboard() -> i32;
    fn CloseClipboard() -> i32;
}

#[tauri::command]
pub fn clear_clipboard() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        for i in 0..5 {
            unsafe {
                if OpenClipboard(std::ptr::null()) != 0 {
                    EmptyClipboard();
                    CloseClipboard();
                    return Ok(());
                }
            }
            if i < 4 {
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
        Err("剪贴板正被其他程序占用，已跳过清除".into())
    }
    #[cfg(not(target_os = "windows"))]
    Err("当前平台不支持".into())
}


/// 防截屏开关：true=窗口对截屏/录屏不可见（默认），false=允许截屏（调试用）
#[tauri::command]
pub fn set_capture_protect(window: tauri::Window, enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        const WDA_NONE: u32 = 0x0;
        const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
        let hwnd = window.hwnd().map_err(|e| e.to_string())?;
        let ok = unsafe {
            SetWindowDisplayAffinity(hwnd.0 as isize, if enabled { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE })
        };
        if ok == 0 {
            return Err("系统拒绝设置窗口截屏保护".into());
        }
        Ok(enabled)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, enabled);
        Err("当前平台不支持防截屏".into())
    }
}


// ── 单实例保护（零依赖：独占绑定本机回环端口）──────────
// 两个进程同时编辑会各自缓存明文、后保存者静默覆盖前者 → 拒绝第二实例启动。
// 用回环端口占用做互斥：进程退出（含崩溃）端口即释放，不会留下失效锁文件；
// 也避免了 GNU 工具链下手工 FFI 导入 kernel32 的入口点兼容问题。
pub(crate) const SINGLE_INSTANCE_PORT: u16 = 57123;


pub(crate) fn enforce_single_instance() {
    match std::net::TcpListener::bind(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
        Ok(listener) => {
            // 进程生命周期内持有句柄（故意泄漏到退出）
            std::mem::forget(listener);
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            // 已有实例在运行：明确提示再退出（三轮任务书：不得静默消失）
            #[cfg(windows)]
            unsafe {
                msg_box("小小记录本已在运行中。\n请检查任务栏或已有窗口。", "小小记录本");
            }
            let _ = e;
            std::process::exit(0);
        }
        Err(_) => {
            // 端口绑定不了（极端环境）时不阻塞启动，宁可放弃保护
        }
    }
}



/// 系统弹窗（user32 MessageBoxW，零依赖 FFI，与 DPAPI 同款写法）
#[cfg(windows)]
unsafe fn msg_box(text: &str, title: &str) {
    extern "system" {
        fn MessageBoxW(hwnd: *mut std::ffi::c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
    }
    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x40); // MB_ICONINFORMATION
}

// ── DPAPI（CryptProtectData，用户级）：密钥文件绑定本机当前 Windows 账户 ──
// 拷走 kf.dat 到其他机器/账户无法解出 → 离机爆破连二因子都拿不到。
#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    // 裸 extern（与 SetWindowDisplayAffinity 同款写法，advapi32 已由 Tauri 链好）
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_desc: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *const c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            psz_data_desc: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *const c_void,
            p_prompt_struct: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
        fn LocalFree(h: *mut c_void) -> *mut c_void;
    }

    // 应用私有熵：其他程序即使调 DPAPI 也解不开我们的 blob
    const ENTROPY: &[u8] = b"tinynotebook-kf-entropy-v1";

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        let in_blob = DataBlob { cb_data: data.len() as u32, pb_data: data.as_ptr() as *mut u8 };
        let ent_blob = DataBlob { cb_data: ENTROPY.len() as u32, pb_data: ENTROPY.as_ptr() as *mut u8 };
        let desc: Vec<u16> = "TN\0".encode_utf16().collect();
        let mut out = DataBlob { cb_data: 0, pb_data: std::ptr::null_mut() };
        let ok = unsafe {
            CryptProtectData(&in_blob, desc.as_ptr(), &ent_blob, std::ptr::null(), std::ptr::null(), 0, &mut out)
        };
        if ok == 0 {
            return None;
        }
        let v = unsafe { std::slice::from_raw_parts(out.pb_data, out.cb_data as usize).to_vec() };
        unsafe { LocalFree(out.pb_data as *mut c_void) };
        Some(v)
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        let in_blob = DataBlob { cb_data: data.len() as u32, pb_data: data.as_ptr() as *mut u8 };
        let ent_blob = DataBlob { cb_data: ENTROPY.len() as u32, pb_data: ENTROPY.as_ptr() as *mut u8 };
        let mut out = DataBlob { cb_data: 0, pb_data: std::ptr::null_mut() };
        let ok = unsafe {
            CryptUnprotectData(&in_blob, std::ptr::null_mut(), &ent_blob, std::ptr::null(), std::ptr::null(), 0, &mut out)
        };
        if ok == 0 {
            return None;
        }
        let v = unsafe { std::slice::from_raw_parts(out.pb_data, out.cb_data as usize).to_vec() };
        unsafe { LocalFree(out.pb_data as *mut c_void) };
        Some(v)
    }
}


/// kf.dat：TNKF1: + base64(DPAPI blob)
pub(crate) fn read_keyfile(path: &PathBuf) -> Result<Option<Vec<u8>>, String> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let b64 = text.trim().strip_prefix("TNKF1:").ok_or("密钥文件格式无效")?;
    let blob = b64_decode(b64)?;
    #[cfg(windows)]
    {
        dpapi::unprotect(&blob)
            .ok_or_else(|| "密钥文件与本机/本账户不匹配（换机请通过导出迁移包转移）".to_string())
            .map(Some)
    }
    #[cfg(not(windows))]
    {
        let _ = blob;
        Err("当前平台不支持密钥文件".into())
    }
}


pub(crate) fn write_keyfile(path: &PathBuf, raw: &[u8]) -> Result<(), String> {
    #[cfg(windows)]
    {
        let blob = dpapi::protect(raw).ok_or("DPAPI 加密失败")?;
        std::fs::write(path, format!("TNKF1:{}", b64_encode(&blob))).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (path, raw);
        Err("当前平台不支持密钥文件".into())
    }
}


/// 关窗兜底：把后端已知的最新内容同步落盘（正常路径由前端 onCloseRequested 先 flush）
pub(crate) fn flush_on_exit(state: &Mutex<AppState>) {
    let s = lock_state(state);
    let (Some(pw), Some(content)) = (s.master_password.clone(), s.content.clone()) else {
        return;
    };
    // 直接重写 vault（内容可能比磁盘新）
    if let Some(vk) = &s.vault_key {
        let _ = crypto::encrypt_and_save_with_key(&s.vault_path, vk, &content);
    } else {
        let _ = crypto::encrypt_and_save(&s.vault_path, &pw, s.keyfile.as_deref(), &content);
    }
    let mut pw = pw;
    pw.zeroize();
}


/// 清理更新下载残留（体检项：update-download.exe 装完不删）。
/// 下次启动时删——上一轮安装器早已退出，文件不再被占用。
pub(crate) fn cleanup_update_tmp() {
    if let Some(d) = dirs::data_local_dir() {
        let _ = std::fs::remove_file(d.join("PasswordNote").join("update-download.exe"));
    }
}
