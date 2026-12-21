# 按定版图标（Assets/icon.svg：白底蓝灰极简线条 + 蓝色播放三角 + 底部进度条）
# 绘制 16/32/48/256 多尺寸 PNG 并组装为 .ico，供 exe ApplicationIcon 使用。
param([Parameter(Mandatory=$true)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

function New-RoundedRect([float]$x,[float]$y,[float]$w,[float]$h,[float]$r) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $r * 2
    $path.AddArc($x, $y, $d, $d, 180, 90)
    $path.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $path.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $path.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    return $path
}

function Draw-IconPng([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.Clear([System.Drawing.Color]::Transparent)
    $s = $size / 96.0
    $bg = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(0xF8,0xFA,0xFC))
    $blue = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(0x25,0x63,0xEB))
    $framePen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(0x33,0x41,0x55), [float](5*$s))
    $trackPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(0xE2,0xE8,0xF0), [float](7*$s))
    $fillPen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(0x25,0x63,0xEB), [float](7*$s))
    $trackPen.StartCap = 'Round'; $trackPen.EndCap = 'Round'
    $fillPen.StartCap = 'Round'; $fillPen.EndCap = 'Round'
    $g.FillPath($bg, (New-RoundedRect 0 0 $size $size ([float](19*$s))))
    $g.DrawPath($framePen, (New-RoundedRect ([float](14*$s)) ([float](16*$s)) ([float](68*$s)) ([float](50*$s)) ([float](8*$s))))
    $tri = @(
        (New-Object System.Drawing.PointF([float](42*$s), [float](30*$s))),
        (New-Object System.Drawing.PointF([float](62*$s), [float](41*$s))),
        (New-Object System.Drawing.PointF([float](42*$s), [float](52*$s))))
    $g.FillPolygon($blue, $tri)
    $g.DrawLine($trackPen, [float](16*$s), [float](78*$s), [float](80*$s), [float](78*$s))
    $g.DrawLine($fillPen, [float](16*$s), [float](78*$s), [float](44*$s), [float](78*$s))
    $g.FillEllipse($blue, [float](38*$s), [float](72*$s), [float](12*$s), [float](12*$s))
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    return $ms.ToArray()
}

$sizes = @(16, 32, 48, 256)
$pngs = @($sizes | ForEach-Object { , (Draw-IconPng $_) })
$dir = Split-Path -Parent $Out
if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
$fs = [System.IO.File]::Create($Out)
$bw = New-Object System.IO.BinaryWriter($fs)
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $dim = if ($sizes[$i] -ge 256) { 0 } else { $sizes[$i] }
    $bw.Write([byte]$dim); $bw.Write([byte]$dim); $bw.Write([byte]0); $bw.Write([byte]0)
    $bw.Write([uint16]1); $bw.Write([uint16]32)
    $bw.Write([uint32]$pngs[$i].Length); $bw.Write([uint32]$offset)
    $offset += $pngs[$i].Length
}
foreach ($png in $pngs) { $bw.Write($png) }
$bw.Flush(); $bw.Dispose(); $fs.Dispose()
Write-Host "app.ico generated: $Out"
