# 小小记录本 (TinyNotebook)

极简本地加密纯文本记事本，基于 Tauri 2 + Rust 构建。零联网、零遥测，所有数据仅保存在本机。

## 下载

直接下载 Windows 安装包（推荐）：前往 [Releases · v1.0.0](https://gitee.com/bestgy2022/tiny-notebook/releases) 页面下载 `TinyNotebook_1.0.0_x64-setup.exe`。

也可以按下方说明从源码自行构建。

## 界面预览

![编辑器主界面](screenshots/editor.png)

| 设置主密码（首次启动） | 解锁（日常使用） |
|:---:|:---:|
| ![设置主密码](screenshots/setup.png) | ![解锁](screenshots/unlock.png) |

## 特性

- **强加密存储**：AES-256-GCM 认证加密 + Argon2id 密钥派生（64 MB 内存 / 3 轮 / 4 线程）
- **密钥保护**：密钥使用 `mlock` 锁页防止换出到磁盘，使用后 `zeroize` 安全清零
- **防暴力破解**：主密码连续错误 5 次锁定 10 分钟，重启程序不重置计数
- **原子保存**：写临时文件后原子替换，避免保存中途崩溃损坏数据文件
- **数据迁移**：支持加密迁移包的导出与导入（跨设备转移记录），导入前自动保存现场备份，可一键回退
- **备份恢复**：内置数据文件备份与恢复
- **修改主密码**：校验原密码后用新密码重加密全库，同步刷新备份快照
- **纯文本编辑**：单页纯文本界面，支持搜索 / 替换（Ctrl+H）、字号调节（Ctrl+= / - / 0）与自动锁定
- **单实例保护**：重复启动自动拒绝，避免多进程互相覆盖数据
- **关窗兜底保存**：关闭时先由前端落盘，后端在窗口销毁前再兜底写一次

## 安全设计

- 主密码不可找回：遗忘主密码将导致数据永久无法解密，无任何后门或恢复途径
- 磁盘上不存储任何明文，数据文件带格式校验与版本号，被篡改时会拒绝解密
- 解密失败不区分"密码错误"与"文件损坏"，统一提示，不泄露额外信息
- 文件格式：自定义 MAGIC + 版本号 + Argon2 参数 + salt + nonce + AES-GCM 密文

## 升级与兼容性

- **数据格式向下兼容**：v1.1.0 未变更密码库文件格式，v1.0.0 的 `vault.pwbook` 直接用新版打开即可，主密码不变。
- **库路径自动探测**：若旧版以便携模式（库与 EXE 同目录）运行，升级后仍会优先使用该位置；不会因安装目录变化而"新建空库"。
- **更新方式**：下载新版本安装包直接覆盖安装即可（NSIS 同产品升级），无需卸载旧版、无需迁移数据。
- **应用内一键更新**：把新安装包放到 EXE 同目录（或 `%LOCALAPPDATA%\PasswordNote\updates\`），应用启动解锁后自动弹出"发现新版本"，点"立即更新"即静默覆盖安装并自动关闭，装完从桌面图标重新打开。

## 构建

前置要求：Rust 1.77+ 与 Tauri 2 的系统依赖（Windows 需要 WebView2 运行时）。

```bash
# 安装 Tauri CLI
cargo install tauri-cli --version "^2"

# 开发调试
cargo tauri dev

# 构建安装包（Windows 下生成 NSIS 安装程序）
cargo tauri build

# 运行单元测试（加密核心与认证节流模块，共 15 项）
cargo test
```

不安装 Tauri CLI 也可以直接构建调试版可执行文件：

```bash
cd src-tauri
cargo build
```

## 项目结构

```
frontend/             前端界面（纯 HTML/CSS/JS，无框架）
src-tauri/
  src/crypto.rs       AES-256-GCM + Argon2id 加密核心
  src/auth.rs         认证节流（错误计数持久化、锁定倒计时）
  src/secure_mem.rs   mlock 锁页 / munlock 安全内存操作
  src/lib.rs          Tauri 命令与应用状态管理
  src/main.rs         程序入口
```

## 平台

当前仅支持 Windows 桌面端。

## 许可证

本项目基于 [MIT License](LICENSE) 开源。
