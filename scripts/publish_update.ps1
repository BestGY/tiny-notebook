# 发布更新包到 gitee updates/ 目录（cargo tauri build 之后运行）
# 用法: powershell -ExecutionPolicy Bypass -File scripts\publish_update.ps1 -Notes "本次更新说明"
param([string]$Notes = "")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$conf = Get-Content "$root\src-tauri\tauri.conf.json" -Raw -Encoding UTF8 | ConvertFrom-Json
$ver = $conf.version
$setup = Get-ChildItem "$root\src-tauri\target\release\bundle\nsis\*_${ver}_x64-setup.exe" | Select-Object -First 1
if (-not $setup) { Write-Error "未找到 v$ver 安装包，请先 cargo tauri build"; exit 1 }

$hash = (Get-FileHash $setup.FullName -Algorithm SHA256).Hash.ToLower()
$repo = "https://gitee.com/bestgy2022/tiny-notebook"
$manifest = @{ version = $ver
               url = "$repo/raw/master/updates/latest-setup.exe"
               sha256 = $hash
               notes = $Notes
               released = (Get-Date -Format "yyyy-MM-dd HH:mm") } | ConvertTo-Json

New-Item -ItemType Directory -Force "$root\updates" | Out-Null
Copy-Item $setup.FullName "$root\updates\latest-setup.exe" -Force
Copy-Item $setup.FullName "$root\updates\小小记录本-最新版-setup.exe" -Force
[System.IO.File]::WriteAllText("$root\updates\update.json", $manifest, (New-Object System.Text.UTF8Encoding $false))

git -C $root add updates/update.json updates/latest-setup.exe "updates/小小记录本-最新版-setup.exe"
git -C $root commit -m "发布更新 v$ver"
git -C $root push origin master
Write-Host "已发布 v$ver  sha256=$hash"
