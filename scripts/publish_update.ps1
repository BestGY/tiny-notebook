# 发布更新包（v1.5.11 起）：exe 推 orphan 分支 downloads（历史不累积），update.json 推 master，清单 Ed25519 签名
# 用法: powershell -ExecutionPolicy Bypass -File scripts\publish_update.ps1 -Notes "本次更新说明"
# 私钥: E:\AIWork\keys\tinynotebook-sign.key（离线保管，U盘+备份盘双份；绝不可提交进仓库）
param([string]$Notes = "")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$conf = Get-Content "$root\src-tauri\tauri.conf.json" -Raw -Encoding UTF8 | ConvertFrom-Json
$ver = $conf.version
$setup = Get-ChildItem "$root\src-tauri\target\release\bundle\nsis\*_${ver}_x64-setup.exe" | Select-Object -First 1
if (-not $setup) { Write-Error "未找到 v$ver 安装包，请先 cargo tauri build"; exit 1 }

$openssl = "E:\soft\gyUtil\devUtils\Git\Git\usr\bin\openssl.exe"
$keyfile = "E:\AIWork\keys\tinynotebook-sign.key"
if (-not (Test-Path $keyfile)) { Write-Error "签名私钥不存在: $keyfile（从U盘恢复后重试）"; exit 1 }

$hash = (Get-FileHash $setup.FullName -Algorithm SHA256).Hash.ToLower()
$repo = "https://gitee.com/bestgy2022/tiny-notebook"
# 下载直链指向 orphan 分支（老客户端兼容：url 由清单提供且与清单同主机，域名校验不受影响）
$url = "$repo/raw/downloads/latest-setup.exe"
$released = Get-Date -Format "yyyy-MM-dd HH:mm"
# 中文名文件用码点构造（避开 PS5.1 对无 BOM 脚本的 ANSI 误读问题）
$cnName = [string][char]0x5C0F + [string][char]0x5C0F + [string][char]0x8BB0 + [string][char]0x5F55 + [string][char]0x672C + "-" + [string][char]0x6700 + [string][char]0x65B0 + [string][char]0x7248 + "-setup.exe"

New-Item -ItemType Directory -Force "$root\updates" | Out-Null
Copy-Item $setup.FullName "$root\updates\latest-setup.exe" -Force
Copy-Item $setup.FullName "$root\updates\$cnName" -Force

# ── 清单签名：消息 = version|url|sha256|notes|released（与 lib.rs verify_manifest_signature 严格一致）──
$msg = "$ver|$url|$hash|$Notes|$released"
$msgFile = Join-Path $env:TEMP "tnmanifest.msg"
[System.IO.File]::WriteAllBytes($msgFile, [System.Text.Encoding]::UTF8.GetBytes($msg))
& $openssl pkeyutl -sign -inkey $keyfile -rawin -in $msgFile -out "$msgFile.sig" | Out-Null
if ($LASTEXITCODE -ne 0 -or -not (Test-Path "$msgFile.sig")) { Write-Error "openssl 签名失败"; exit 1 }
$sig = [Convert]::ToBase64String([System.IO.File]::ReadAllBytes("$msgFile.sig"))
Remove-Item $msgFile, "$msgFile.sig" -Force

$manifest = [ordered]@{ version = $ver
               url = $url
               sha256 = $hash
               notes = $Notes
               released = $released
               sig = $sig } | ConvertTo-Json
[System.IO.File]::WriteAllText("$root\updates\update.json", $manifest, (New-Object System.Text.UTF8Encoding $false))

# ── 1) master：只提交 update.json（exe 已从 index 移除，不再进入 master 新历史）──
git -C $root rm --cached --ignore-unmatch "updates/latest-setup.exe" "updates/$cnName" "updates/小小记录本-最新版-setup.exe" | Out-Null
git -C $root add updates/update.json
git -C $root commit -m "发布更新 v$ver（清单已签名；exe 改走 downloads 分支）"

# ── 2) orphan 分支 downloads：plumbing 整替换，历史永远只有一份最新包 ──
$gitDir = (git -C $root rev-parse --git-dir).Trim()
if (-not [System.IO.Path]::IsPathRooted($gitDir)) { $gitDir = Join-Path $root $gitDir }
$g = "git"
$env:GIT_DIR_HINT = $gitDir
$blob1 = & $g "--git-dir=$gitDir" hash-object -w "$root\updates\latest-setup.exe"
$blob2 = & $g "--git-dir=$gitDir" hash-object -w "$root\updates\$cnName"
$entries = "100644 blob $blob1`tlatest-setup.exe`n100644 blob $blob2`t$cnName"
$tree = $entries | & $g "--git-dir=$gitDir" mktree
$commit = "$tree" | & $g "--git-dir=$gitDir" commit-tree -m "downloads v$ver"
& $g "--git-dir=$gitDir" update-ref refs/heads/downloads $commit
if ($LASTEXITCODE -ne 0) { Write-Error "downloads 分支更新失败"; exit 1 }

git -C $root push origin master
git -C $root push origin downloads --force
Write-Host "已发布 v$ver  sha256=$($hash.Substring(0,12))…  sig=$($sig.Substring(0,16))…"
