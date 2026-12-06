# Builds every image derived from the logo (assets/brand/enyell-recover-logo.png):
#   - apps/desktop/public/logo.png             logo shown in the app (sidebar, About)
#   - apps/desktop/src-tauri/installer/*.bmp   installer art (NSIS and MSI/WiX)
# The app icons themselves come from:  npx tauri icon ..\..\assets\brand\enyell-recover-logo.png
#
# Run from the repository root:  powershell -ExecutionPolicy Bypass -File scripts\make-brand-assets.ps1

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$logoPath = Join-Path $root "assets\brand\enyell-recover-logo.png"
$public = Join-Path $root "apps\desktop\public"
$installer = Join-Path $root "apps\desktop\src-tauri\installer"
New-Item -ItemType Directory -Force $installer | Out-Null

$logo = [System.Drawing.Image]::FromFile($logoPath)

$graphite = [System.Drawing.Color]::FromArgb(255, 0x17, 0x18, 0x1B)
$ink = [System.Drawing.Color]::FromArgb(255, 0xE7, 0xE4, 0xDD)
$mute = [System.Drawing.Color]::FromArgb(255, 0x9A, 0x96, 0x8D)
$faint = [System.Drawing.Color]::FromArgb(255, 0x6A, 0x67, 0x60)
$rule = [System.Drawing.Color]::FromArgb(255, 0x2B, 0x2E, 0x34)
$white = [System.Drawing.Color]::White

function New-Canvas([int]$w, [int]$h, $bg) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
    $g.Clear($bg)
    return @($bmp, $g)
}

function Draw-Text($g, [string]$text, [string]$family, [float]$size, $style, $color, [float]$cx, [float]$y) {
    $font = New-Object System.Drawing.Font($family, $size, $style, [System.Drawing.GraphicsUnit]::Pixel)
    $brush = New-Object System.Drawing.SolidBrush($color)
    $fmt = New-Object System.Drawing.StringFormat
    $fmt.Alignment = [System.Drawing.StringAlignment]::Center
    $g.DrawString($text, $font, $brush, [System.Drawing.RectangleF]::new($cx - 200, $y, 400, $size * 1.6), $fmt)
    $font.Dispose(); $brush.Dispose()
}

# The dark brand panel: logo, wordmark, studio. Used by the NSIS welcome/finish pages and
# the left part of the MSI welcome dialog (both 164 px wide).
function Draw-Panel($g, [int]$h) {
    $g.DrawImage($logo, 22, 44, 120, 120)
    Draw-Text $g "ENYELL RECOVER" "Segoe UI Semibold" 15 ([System.Drawing.FontStyle]::Regular) $ink 82 180
    Draw-Text $g "2026" "Segoe UI" 13 ([System.Drawing.FontStyle]::Regular) $mute 82 200
    $pen = New-Object System.Drawing.Pen($rule, 1)
    $g.DrawLine($pen, 32, $h - 46, 132, $h - 46)
    $pen.Dispose()
    Draw-Text $g "ENYELL STUDIOS" "Segoe UI" 11 ([System.Drawing.FontStyle]::Regular) $faint 82 ($h - 38)
}

function Save-Bmp($bmp, [string]$name) {
    $bmp.Save((Join-Path $installer $name), [System.Drawing.Imaging.ImageFormat]::Bmp)
}

# NSIS sidebar (welcome and finish pages): 164 x 314.
$c = New-Canvas 164 314 $graphite; Draw-Panel $c[1] 314; Save-Bmp $c[0] "nsis-sidebar.bmp"; $c[1].Dispose(); $c[0].Dispose()

# NSIS header (inner pages, drawn on white): 150 x 57, logo on the right.
$c = New-Canvas 150 57 $white; $c[1].DrawImage($logo, 97, 4, 49, 49); Save-Bmp $c[0] "nsis-header.bmp"; $c[1].Dispose(); $c[0].Dispose()

# MSI banner (inner dialogs; the title is printed in dark text on the left): 493 x 58.
$c = New-Canvas 493 58 $white; $c[1].DrawImage($logo, 437, 5, 48, 48); Save-Bmp $c[0] "wix-banner.bmp"; $c[1].Dispose(); $c[0].Dispose()

# MSI dialog (welcome and finish; text is printed in dark on the right part): 493 x 312.
$c = New-Canvas 493 312 $white
$c[1].FillRectangle((New-Object System.Drawing.SolidBrush($graphite)), 0, 0, 164, 312)
Draw-Panel $c[1] 312
Save-Bmp $c[0] "wix-dialog.bmp"; $c[1].Dispose(); $c[0].Dispose()

# Logo shown inside the app (keeps transparency): 256 x 256 PNG.
$png = New-Object System.Drawing.Bitmap(256, 256, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$g = [System.Drawing.Graphics]::FromImage($png)
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
$g.DrawImage($logo, 0, 0, 256, 256)
$png.Save((Join-Path $public "logo.png"), [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose(); $png.Dispose()

$logo.Dispose()
Write-Output "brand assets written to $public and $installer"
