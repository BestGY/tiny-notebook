# 小小记录本 (TinyNotebook)

极简本地加密纯文本记事本，基于 Tauri 2 + Rust 构建。默认零联网、零遥测，所有数据仅保存在本机（更新检查为可选项，需自行填写更新源地址才生效）。

## 下载

直接下载 Windows 安装包（推荐）：
- 国内：[Gitee 发行版](https://gitee.com/bestgy2022/tiny-notebook/releases) 或稳定直链 [`updates/小小记录本-最新版-setup.exe`](https://gitee.com/bestgy2022/tiny-notebook/raw/downloads/latest-setup.exe)
- 海外：[GitHub Releases](https://github.com/BestGY/tiny-notebook/releases)（附件 `TinyNotebook-<版本>-setup.exe`）

也可以按下方说明从源码自行构建。

## 界面预览

![本地加密记事本](promo/01_cover.png)

| 多标签编辑与自动保存 | 端到端加密分享 |
|:---:|:---:|
| ![编辑器](screenshots/editor.png) | ![分享](promo/04_share.png) |

## 特性

- **强加密存储**：AES-256-GCM 认证加密 + Argon2id 密钥派生（256 MB 内存 / 5 轮 / 4 线程，离线爆破成本较旧版提高约 6 倍；旧文件按原参数兼容解密）
- **二因子密钥文件（可选）**：设置中一键启用，解锁需"主密码 + 本机密钥文件"，密钥文件经 Windows DPAPI 绑定当前账户——数据库被拷走时连爆破入口都没有；换机通过导出迁移包自动携带
- **弱口令硬拦截**：常见弱口令黑名单、纯数字、重复/连续序列直接拒绝设置（离线破解不受"5 次锁定"保护，弱口令是唯一软肋）
- **密钥保护**：密钥使用 `mlock` 锁页防止换出到磁盘，使用后 `zeroize` 安全清零
- **防暴力破解**：主密码连续错误 5 次锁定 10 分钟，重启程序不重置计数
- **原子保存**：写临时文件后原子替换，避免保存中途崩溃损坏数据文件
- **数据迁移**：支持加密迁移包的导出与导入（跨设备转移记录），导入前自动保存现场备份，可一键回退
- **备份恢复**：内置数据文件备份与恢复
- **修改主密码**：校验原密码后用新密码重加密全库，同步刷新备份快照
- **纯文本编辑 + 多标签页**：底部标签栏（类 Excel），按主题分类记录；新建 Ctrl+T / 双击重命名 / ✕ 删除（带确认），所有标签统一加密存储、一起进备份与迁移包；支持搜索 / 替换（Ctrl+H）、字号调节（Ctrl+= / - / 0）与自动锁定
- **安全分享（端到端加密便签）**：选中文本一键加密成密文串，经微信/邮件等任意渠道转发，对方用本应用解密。
  基于 X25519 + ML-KEM-512 混合密钥封装（NIST FIPS 203 抗量子标准）+ AES-256-GCM；
  默认短密文（TNS0，约 200 字符），可勾选抗量子模式（TNS1，约 1100 字符）；
  联系人公钥指纹核对防中间人；分享身份私钥随密码本加密存储，改密/迁移自动跟随
- **单实例保护**：重复启动弹窗提示并退出，避免多进程互相覆盖数据
- **签名更新链**：应用内自动更新的清单必须携带官方 Ed25519 签名（公钥内置、私钥离线保管），配合强制 HTTPS、清单与安装包同源、安装前重扫——即使发布账号或 TLS 被攻破也无法投毒更新
- **隐私防护**：窗口防截屏/录屏（SetWindowDisplayAffinity）、复制敏感内容 30 秒自动清剪贴板、失焦隐私遮罩、CSP 禁止注入脚本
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
- **应用内一键更新（双通道，v1.5.12 起清单强制 Ed25519 验签）**：
  - 本地通道：把新安装包放到 EXE 同目录（或 `%LOCALAPPDATA%\PasswordNote\updates\`），自动检测提示
  - 远程通道：设置中填写更新源地址（如 Gitee 仓库 `updates/update.json` 的 raw 链接）后，启动自动检查；**地址留空 = 完全不联网**，保持零联网默认。发现新版点"立即更新"即应用内下载 → SHA-256 校验 → 静默覆盖安装
  - 发布方流程：构建后运行 `python scripts/publish_update.py "说明"`（或 ps1 壳）——自动算哈希、用离线私钥签名清单、update.json 推 master、安装包推 downloads 分支（orphan，历史不累积）

## 构建

前置要求：Rust 1.77+ 与 Tauri 2 的系统依赖（Windows 需要 WebView2 运行时）。

```bash
# 安装 Tauri CLI
cargo install tauri-cli --version "^2"

# 开发调试
cargo tauri dev

# 构建安装包（Windows 下生成 NSIS 安装程序）
cargo tauri build

# 运行单元测试（加密/认证/分享/更新解析，共 26 项）
cargo test

# 前端纯逻辑测试（多标签解析/搜索 Unicode 边界/锁定契约，29 断言）
node scripts/test_frontend.js

# 发版前命令注册自检（35 个 IPC 命令防漏注册）
python scripts/check_commands.py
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
  src/crypto.rs       AES-256-GCM + Argon2id 加密核心（含统一文件头解析）
  src/auth.rs         认证节流（错误计数持久化、锁定倒计时）+ 口令强度黑名单
  src/share.rs        X25519+ML-KEM-512 混合加密分享
  src/secure_mem.rs   mlock 锁页 / munlock 安全内存操作
  src/state.rs        应用状态（路径解析、会话密钥、锁定清零）
  src/encoding.rs     base64 编解码
  src/platform.rs     Windows 平台层（防截屏/剪贴板/DPAPI/单实例）
  src/commands/       IPC 命令按域拆分（vault/backup/migration/settings/share/keyfile/update）
  src/lib.rs          应用入口与命令注册表
  src/main.rs         程序入口
```

## 平台

当前仅支持 Windows 桌面端。

## 许可证

本项目基于 [MIT License](LICENSE) 开源。
