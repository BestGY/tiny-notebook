# 发布更新（v1.5.11 起）：核心逻辑在 publish_update.py（避开 PS5.1 中文路径/参数编码坑）
# 用法: powershell -ExecutionPolicy Bypass -File scripts\publish_update.ps1 -Notes "本次更新说明"
param([string]$Notes = "")
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
& python "$root\scripts\publish_update.py" $Notes
if ($LASTEXITCODE -ne 0) { Write-Error "发布失败（详见上方 python 输出）"; exit 1 }
