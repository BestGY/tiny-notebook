// 更新链：远程清单/下载/本地扫描/安装/验签（自 lib.rs 拆分，v1.5.13）
use crate::commands::settings::load_settings;
use crate::encoding::b64_decode;
use crate::platform::flush_on_exit;
use crate::state::{lock_state, AppState};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};


#[derive(serde::Serialize)]
pub(crate) struct RemoteUpdate {
    version: String,
    url: String,
    sha256: String,
    notes: String,
}


/// 用系统 curl 抓取更新清单（无新增依赖）；URL 空/拉不到/无新版 → Ok(None) 静默
#[tauri::command]
pub fn check_remote_update(state: State<'_, Mutex<AppState>>) -> Result<Option<RemoteUpdate>, String> {
    let url_of_manifest = load_settings(&lock_state(&state)).update_url;
    if url_of_manifest.is_empty() {
        return Ok(None);
    }
    let url = url_of_manifest.clone();
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("curl");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW：GUI 进程 spawn 控制台程序会闪黑窗
    #[cfg(not(windows))]
    let mut cmd = std::process::Command::new("curl");
    let out = cmd
        .args(["-sL", "--fail", "--max-time", "12", &url])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Ok(None);
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|_| "清单格式无效")?;
    // 更新签名钩子（安全-6 预留）：manifest 信任的最终锚点。
    // TODO(待拍板)：Ed25519——发布脚本用私钥对清单签名，私钥存 U 盘/异机；
    // 应用内置公钥验签，验不过拒绝更新。当前为空实现，接入只改本函数。
    verify_manifest_signature(&v)?;
    let version = v["version"].as_str().ok_or("清单缺少 version")?;
    let parsed = extract_version(version).ok_or("清单版本号格式无效")?;
    if parsed <= current_version() {
        return Ok(None);
    }
    let url = v["url"].as_str().ok_or("清单缺少 url")?.to_string();
    if !url.starts_with("https://") {
        return Err("更新清单中的下载地址必须为 https".into());
    }
    // 信任链收敛：安装包主机必须与清单主机同源——控制清单者无法把下载引向自己的另一台服务器；
    // 剩余风险仅为"能攻破该主机本身或 TLS"，彻底闭合需 manifest 签名（待拍板）
    let host_of = |u: &str| -> String {
        u.trim_start_matches("https://")
            .split('/').next().unwrap_or("").to_lowercase()
    };
    if host_of(&url).split(':').next().unwrap_or("") != host_of(&url_of_manifest).split(':').next().unwrap_or("") {
        return Err("更新清单被篡改：安装包地址与更新源不同域，已拒绝".into());
    }
    Ok(Some(RemoteUpdate {
        version: version.to_string(),
        url,
        sha256: v["sha256"].as_str().unwrap_or("").to_lowercase(),
        notes: v["notes"].as_str().unwrap_or("").to_string(),
    }))
}


/// 下载 → sha256 校验 → 静默安装（校验不过绝不执行）
#[tauri::command]
pub fn download_and_install(
    app: tauri::AppHandle,
    state: State<'_, Mutex<AppState>>,
    url: String,
    sha256: String,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    if !url.starts_with("https://") {
        return Err("下载地址必须为 https".into());
    }
    // 信任链下沉到后端（三轮审查）：不依赖前端诚信——即使 WebView 被注入，
    // 也只能从"当前配置的更新源"同一主机下载安装包
    let manifest_url = load_settings(&lock_state(&state)).update_url;
    let host_of = |u: &str| -> String {
        u.trim_start_matches("https://")
            .split('/').next().unwrap_or("")
            .split(':').next().unwrap_or("").to_lowercase()
    };
    let src = host_of(&manifest_url);
    if src.is_empty() || host_of(&url) != src {
        return Err("下载地址与更新源不同域，已拒绝（防清单外投毒）".into());
    }
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("更新清单缺少有效 sha256，拒绝自动安装".into());
    }
    let tmp = dirs::data_local_dir()
        .ok_or("无法定位临时目录")?
        .join("PasswordNote")
        .join("update-download.exe");
    let _ = std::fs::remove_file(&tmp);

    let _ = app.emit("update-progress", "downloading");
    #[cfg(windows)]
    let mut dcmd = std::process::Command::new("curl");
    #[cfg(windows)]
    dcmd.creation_flags(0x0800_0000);
    #[cfg(not(windows))]
    let mut dcmd = std::process::Command::new("curl");
    let status = dcmd
        .args(["-sL", "--fail", "--max-time", "300", "-o", &tmp.display().to_string(), &url])
        .status()
        .map_err(|e| format!("下载失败: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err("下载失败，请检查网络".into());
    }

    let _ = app.emit("update-progress", "verifying");
    let bytes = std::fs::read(&tmp).map_err(|e| format!("读取下载文件失败: {e}"))?;
    let got = format!("{:x}", Sha256::digest(&bytes));
    drop(bytes);
    if got != sha256.to_lowercase() {
        let _ = std::fs::remove_file(&tmp);
        return Err("校验失败：下载包与官方清单不符，已删除".into());
    }

    let _ = app.emit("update-progress", "installing");
    install_update(app, tmp.display().to_string())
}


/// 本地更新安装：只允许安装 check_local_update 刚扫描登记过的那个包（P0-4 受控入口）
#[tauri::command]
pub fn install_local_update(app: tauri::AppHandle, state: State<'_, Mutex<AppState>>) -> Result<String, String> {
    let pkg = lock_state(&state).last_update_pkg.clone().ok_or("未找到可用的更新包，请重新检查")?;
    if !pkg.exists() {
        return Err("更新包已不存在，请重新放入后再次检查".into());
    }
    install_update(app, pkg.display().to_string())
}

// ── 本地更新检测（离线升级）───────────────────────────
// 用法：把新安装包（文件名含版本号，如 小小记录本_1.2.0_x64-setup.exe）
// 放到 EXE 同目录（便携安装）或 LOCALAPPDATA\PasswordNote\updates\ 下，
// 应用启动即提示，确认一键静默覆盖安装（NSIS 同产品升级，无需卸载）。
#[derive(serde::Serialize)]
pub(crate) struct UpdateInfo {
    version: String,
    path: String,
}


/// 从文件名提取 x.y.z 版本号
pub(crate) fn extract_version(name: &str) -> Option<(u32, u32, u32)> {
    let chars: Vec<char> = name.chars().collect();
    let mut idx = 0usize;
    while idx < chars.len() {
        if !chars[idx].is_ascii_digit() {
            idx += 1;
            continue;
        }
        let mut parts: Vec<u32> = Vec::new();
        let mut cur = String::new();
        let mut j = idx;
        while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
            if chars[j] == '.' {
                if cur.is_empty() {
                    break;
                }
                parts.push(cur.parse::<u32>().ok()?);
                cur.clear();
                if parts.len() == 3 {
                    break;
                }
            } else {
                cur.push(chars[j]);
            }
            j += 1;
        }
        if !cur.is_empty() && parts.len() < 3 {
            parts.push(cur.parse::<u32>().ok()?);
        }
        if parts.len() == 3 {
            return Some((parts[0], parts[1], parts[2]));
        }
        idx = j.max(idx + 1);
    }
    None
}


pub(crate) fn current_version() -> (u32, u32, u32) {
    extract_version(env!("CARGO_PKG_VERSION")).unwrap_or((0, 0, 0))
}


/// 扫描安装目录与更新目录，返回比当前版本新的安装包（取最新）
#[tauri::command]
pub fn check_local_update(state: State<'_, Mutex<AppState>>) -> Option<UpdateInfo> {
    let cur = current_version();
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    if let Some(d) = dirs::data_local_dir() {
        let u = d.join("PasswordNote").join("updates");
        if u.exists() {
            dirs.push(u);
        }
    }
    let mut best: Option<((u32, u32, u32), PathBuf)> = None;
    for dir in dirs {
        let rd = match std::fs::read_dir(&dir) {
            Ok(r) => r,
            Err(_) => continue,
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            if !lower.ends_with(".exe") || !lower.contains("setup") {
                continue;
            }
            if let Some(v) = extract_version(&name) {
                if v > cur && best.as_ref().map(|b| v > b.0).unwrap_or(true) {
                    best = Some((v, path));
                }
            }
        }
    }
    match best {
        Some((v, p)) => {
            // 登记本次发现的包路径，作为 install_local_update 的唯一白名单（P0-4）
            lock_state(&state).last_update_pkg = Some(p.clone());
            Some(UpdateInfo {
                version: format!("{}.{}.{}", v.0, v.1, v.2),
                path: p.display().to_string(),
            })
        }
        None => {
            lock_state(&state).last_update_pkg = None;
            None
        }
    }
}


/// 更新清单 Ed25519 验签（信任链最终锚点）：消息 = version|url|sha256|notes|released 的
/// UTF-8（与 scripts/publish_update.py 严格一致）。签名由离线私钥产出（U盘/备份盘保管），
/// Gitee 账号或 TLS 被攻破也伪造不出合法 sig。无 sig 字段一律拒绝——发布链自 v1.5.12 起
/// 清单必须签名；换钥匙 = 改下面公钥常量并发新版（旧版清单会验不过，属预期防降级行为）。
pub(crate) fn verify_manifest_signature(v: &serde_json::Value) -> Result<(), String> {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    // 官方发布公钥（ed25519 32B，hex）。私钥永不入库。
    const PUBKEY_HEX: &str = "a1171195e7a4cc73694485efe2b97507b034770dc3b26b9878a19f2fbe0e9c90";
    let sig_b64 = v["sig"].as_str().ok_or("更新清单未签名，已拒绝（自 v1.5.12 起清单必须带官方签名）")?;
    let sig_bytes = b64_decode(sig_b64).map_err(|_| "清单签名格式无效")?;
    let sig = Signature::from_slice(&sig_bytes).map_err(|_| "清单签名长度无效")?;
    let mut pk = [0u8; 32];
    for i in 0..32 {
        pk[i] = u8::from_str_radix(&PUBKEY_HEX[i * 2..i * 2 + 2], 16).map_err(|_| "内置公钥异常")?;
    }
    let vk = VerifyingKey::from_bytes(&pk).map_err(|_| "内置公钥无效")?;
    let msg = format!(
        "{}|{}|{}|{}|{}",
        v["version"].as_str().unwrap_or(""),
        v["url"].as_str().unwrap_or(""),
        v["sha256"].as_str().unwrap_or(""),
        v["notes"].as_str().unwrap_or(""),
        v["released"].as_str().unwrap_or("")
    );
    vk.verify(msg.as_bytes(), &sig)
        .map_err(|_| "清单验签失败：可能被篡改或非官方私钥签发，已拒绝更新".into())
}


/// 启动安装器（延迟约 2 秒，等本进程退出释放文件锁）静默覆盖安装 → 退出应用
/// 内部函数：不再直接暴露为 IPC（审查 P0-4：任意 exe 路径 = RCE）。
/// 外部仅可经 install_local_update（只接受 check_local_update 刚发现并登记的路径）
/// 或 download_and_install（sha256 校验后内部调用）。
pub(crate) fn install_update(app: tauri::AppHandle, package_path: String) -> Result<String, String> {
    let pkg = PathBuf::from(&package_path);
    if !pkg.exists() {
        return Err("安装包不存在或已被移除".into());
    }
    // 先把内存中的最新内容落盘
    if let Some(state) = app.try_state::<Mutex<AppState>>() {
        flush_on_exit(&state);
    }
    #[cfg(windows)]
    {
        if package_path.contains('\'') || package_path.contains('"') {
            return Err("安装包路径包含非法字符".into());
        }
        // 静默安装到当前程序所在目录（NSIS /D 放最后），避免装到别处导致
        // 新旧两份程序、vault 找不到。
        let dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let dir_str = dir.display().to_string();
        if dir_str.contains('\'') {
            return Err("安装目录路径包含非法字符".into());
        }
        // 用 PowerShell Start-Process 延迟 2 秒拉起安装器（等本进程退出释放
        // 文件锁）。不用 cmd：cmd.exe 在 DETACHED_PROCESS 下仍会自建可见
        // 控制台（实测弹 ping 窗口且不执行安装），且引号/&解析不稳。
        // CREATE_NO_WINDOW(0x08000000) 才能真正无窗；中文+空格路径已实测。
        let ps = format!(
            "Start-Sleep -Seconds 2; Start-Process -FilePath '{}' -ArgumentList '/S','/D=\"{}\"'",
            package_path, dir_str
        );
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &ps])
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| format!("无法启动安装程序: {e}"))?;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(400));
        app.exit(0);
    });
    Ok("正在安装更新，应用即将关闭…安装完成后从桌面图标重新打开即可".into())
}


#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn test_extract_version() {
        assert_eq!(extract_version("小小记录本_1.2.0_x64-setup.exe"), Some((1, 2, 0)));
        assert_eq!(extract_version("TinyNotebook_10.20.30-setup.exe"), Some((10, 20, 30)));
        assert_eq!(extract_version("setup.exe"), None);
        assert_eq!(extract_version("app_1.2.exe"), None);
        assert!(extract_version("1.1.0").unwrap() < extract_version("1.2.0").unwrap());
    }
}
