# 生成 A 方案（日记本+锁扣）应用图标：多尺寸 PNG + 手工组装 icon.ico（PNG 条目，Win10/11 兼容）
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$OUT = 'E:\AIWork\QoderWorkFile\diary\diary-rs\src-tauri\icons'
New-Item -ItemType Directory -Force $OUT | Out-Null

function Draw-Icon([int]$S) {
  $bmp = New-Object System.Drawing.Bitmap($S, $S, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
  $g.Clear([System.Drawing.Color]::Transparent)

  $k = $S / 256.0   # 256 设计稿等比缩放
  $amber = [System.Drawing.Color]::FromArgb(255, 245, 158, 11)      # #f59e0b 主题主色
  $dark  = [System.Drawing.Color]::FromArgb(255, 30, 27, 22)       # 深棕描边

  $cap = [System.Drawing.Drawing2D.LineCap]::Round
  $pen = New-Object System.Drawing.Pen($dark, [single](14 * $k))
  $pen.StartCap = $cap; $pen.EndCap = $cap
  $penA = New-Object System.Drawing.Pen($amber, [single](14 * $k))
  $penA.StartCap = $cap; $penA.EndCap = $cap

  # —— 笔记本主体（圆角矩形描边）——
  $path = New-Object System.Drawing.Drawing2D.GraphicsPath
  $x = 36 * $k; $y = 24 * $k; $w = 184 * $k; $h = 208 * $k; $r = 18 * $k
  $path.AddArc($x, $y, $r * 2, $r * 2, 180, 90)
  $path.AddArc($x + $w - $r * 2, $y, $r * 2, $r * 2, 270, 90)
  $path.AddArc($x + $w - $r * 2, $y + $h - $r * 2, $r * 2, $r * 2, 0, 90)
  $path.AddArc($x, $y + $h - $r * 2, $r * 2, $r * 2, 90, 90)
  $path.CloseFigure()
  $g.DrawPath($pen, $path)
  $path.Dispose()

  # —— 左侧装订线三道短横 ——
  $sx0 = 36 * $k; $sx1 = 72 * $k
  foreach ($sy in @(76, 128, 180)) { $g.DrawLine($pen, $sx0, $sy * $k, $sx1, $sy * $k) }

  # —— 锁扣：琥珀色锁梁（半圆弧）+ 锁牌（圆角矩形）——
  $shackle = New-Object System.Drawing.Pen($amber, [single](12 * $k))
  $shackle.StartCap = $cap; $shackle.EndCap = $cap
  $cx = 148 * $k; $cy = 138 * $k; $sr = 22 * $k
  $g.DrawArc($shackle, [single]($cx - $sr), [single]($cy - $sr), [single]($sr * 2), [single]($sr * 2), 180, 180)
  # 锁梁两腿
  $g.DrawLine($shackle, [single]($cx - $sr), [single]$cy, [single]($cx - $sr), [single]($cy + 14 * $k))
  $g.DrawLine($shackle, [single]($cx + $sr), [single]$cy, [single]($cx + $sr), [single]($cy + 14 * $k))

  $penPlate = New-Object System.Drawing.Pen($amber, [single](12 * $k))
  $plate = New-Object System.Drawing.Drawing2D.GraphicsPath  $px = 122 * $k; $py = 148 * $k; $pw = 52 * $k; $ph = 44 * $k; $pr = 10 * $k
  $plate.AddArc($px, $py, $pr * 2, $pr * 2, 180, 90)
  $plate.AddArc($px + $pw - $pr * 2, $py, $pr * 2, $pr * 2, 270, 90)
  $plate.AddArc($px + $pw - $pr * 2, $py + $ph - $pr * 2, $pr * 2, $pr * 2, 0, 90)
  $plate.AddArc($px, $py + $ph - $pr * 2, $pr * 2, $pr * 2, 90, 90)
  $plate.CloseFigure()
  $g.DrawPath($penPlate, $plate)
  # 锁孔（点）
  $brush = New-Object System.Drawing.SolidBrush($amber)
  $g.FillEllipse($brush, [single]($cx - 5 * $k), [single]($py + 16 * $k), [single](10 * $k), [single](10 * $k))

  $g.Dispose(); $pen.Dispose(); $penA.Dispose(); $shackle.Dispose(); $penPlate.Dispose(); $plate.Dispose(); $brush.Dispose()
  return $bmp
}

function Bitmap-ToPngBytes($bmp) {
  $ms = New-Object System.IO.MemoryStream
  $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
  $bytes = $ms.ToArray(); $ms.Dispose()
  return ,$bytes
}

# 多尺寸：256/128/64/48/32/16（16 用小号加粗比例已由 k 缩放处理）
$sizes = @(256, 128, 64, 48, 32, 16)
$pngs = @()
foreach ($s in $sizes) {
  $big = Draw-Icon 256
  if ($s -eq 256) { $small = $big }
  else {
    $small = New-Object System.Drawing.Bitmap($s, $s, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $gg = [System.Drawing.Graphics]::FromImage($small)
    $gg.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $gg.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $gg.DrawImage($big, 0, 0, $s, $s)
    $gg.Dispose()
  }
  $pngs += ,(Bitmap-ToPngBytes $small)
  $big.Dispose(); if ($small -ne $big) { $small.Dispose() }
  Write-Host "rendered $s"
}

# 组装 ICO（PNG 压缩条目）
$fs = [System.IO.File]::Create("$OUT\icon.ico")
$bw = New-Object System.IO.BinaryWriter($fs)
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
  $s = $sizes[$i]; $b = $pngs[$i]
  $bw.Write([byte]($(if ($s -ge 256) { 0 } else { $s })))
  $bw.Write([byte]($(if ($s -ge 256) { 0 } else { $s })))
  $bw.Write([byte]0); $bw.Write([byte]0)
  $bw.Write([uint16]1); $bw.Write([uint16]32)
  $bw.Write([uint32]$b.Length); $bw.Write([uint32]$offset)
  $offset += $b.Length
}
foreach ($b in $pngs) { $bw.Write($b) }
$bw.Close(); $fs.Close()
Write-Host "icon.ico = $((Get-Item "$OUT\icon.ico").Length) bytes"
