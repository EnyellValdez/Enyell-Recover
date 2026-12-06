<#
  ENYELL RECOVER 2026 — Scenario lab generator
  Created by Enyell Valdez · Developed by ENYELL STUDIOS

  Creates small fixed-size VHD disks formatted by Windows itself, fills them with known
  files, deletes part of them (normal delete, whole folders, emptied Recycle Bin, quick
  format) and detaches them. A fixed VHD is a raw disk image followed by a 512-byte footer,
  so the engine reads it directly — without administrator rights.

  Requires administrator rights (diskpart). Touches only the VHD files it creates.
#>
param([string]$Out = (Join-Path $PSScriptRoot "images"))

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $Out | Out-Null
$log = Join-Path $Out "lab.log"
"=== lab run $(Get-Date -Format s) ===" | Out-File $log -Encoding utf8

function Log($m) { $m | Out-File $log -Append -Encoding utf8; Write-Host $m }

function Free-Letter {
  $used = (Get-PSDrive -PSProvider FileSystem).Name
  foreach ($l in [char[]]"ZYXWVUTSRQPONMLKJIH") { if ($used -notcontains [string]$l) { return [string]$l } }
  throw "no free drive letter"
}

function Run-Diskpart([string[]]$lines) {
  $s = Join-Path $env:TEMP ("er-dp-" + [guid]::NewGuid() + ".txt")
  $lines | Out-File $s -Encoding ascii
  $o = diskpart /s $s 2>&1 | Out-String
  Remove-Item $s
  Log $o
  if ($LASTEXITCODE -ne 0) { throw "diskpart failed ($LASTEXITCODE)" }
}

function New-LabDisk($name, $fs, $label, $sizeMb) {
  $vhd = Join-Path $Out "$name.vhd"
  if (Test-Path $vhd) { throw "$vhd already exists; delete the lab images first" }
  $letter = Free-Letter
  Run-Diskpart @(
    "create vdisk file=`"$vhd`" maximum=$sizeMb type=fixed",
    "select vdisk file=`"$vhd`"",
    "attach vdisk",
    "convert mbr",
    "create partition primary",
    "format fs=$fs quick label=$label",
    "assign letter=$letter"
  )
  Start-Sleep -Seconds 2
  return @{ Vhd = $vhd; Root = "$($letter):\" ; Letter = $letter }
}


# Windows keeps new data in its write cache. Without a flush, files deleted (or a volume
# formatted) seconds after being written may never reach the disk, which does not match a
# real drive where files existed long before they were lost.
function Flush-Lab($disk) {
  Write-VolumeCache -DriveLetter $disk.Letter
  Start-Sleep -Seconds 1
}
function Close-LabDisk($disk) {
  Run-Diskpart @("select vdisk file=`"$($disk.Vhd)`"", "detach vdisk")
}

$samples = @{
  jpg1 = "C:\Windows\Web\4K\Wallpaper\Windows\img0_1024x768.jpg"
  jpg2 = "C:\Windows\Web\4K\Wallpaper\Windows\img0_1366x768.jpg"
  png1 = "C:\Windows\System32\@edptoastimage.png"
  pdf  = "C:\Program Files\Git\ucrt64\share\doc\zlib\zlib\crc-doc.1.0.pdf"
  wav  = "C:\Program Files\Git\usr\share\mintty\sounds\ambient-drip-lo.wav"
  gif  = "C:\Program Files\Git\ucrt64\lib\tk8.6\demos\images\earth.gif"
}

function Populate($root) {
  $dirs = "docs","photos","audio","project\src","project\assets"
  foreach ($d in $dirs) { New-Item -ItemType Directory -Force (Join-Path $root $d) | Out-Null }
  Copy-Item $samples.pdf  (Join-Path $root "docs\manual.pdf")
  "ENYELL RECOVER lab document`r`nLinea 2: recuperacion de datos." | Out-File (Join-Path $root "docs\notas.txt") -Encoding utf8
  Copy-Item $samples.jpg1 (Join-Path $root "photos\vacaciones.jpg")
  Copy-Item $samples.jpg2 (Join-Path $root "photos\familia.jpg")
  Copy-Item $samples.png1 (Join-Path $root "photos\icono.png")
  Copy-Item $samples.gif  (Join-Path $root "photos\tierra.gif")
  Copy-Item $samples.wav  (Join-Path $root "audio\gota.wav")
  "fn main() {`r`n    println!(`"ENYELL RECOVER`");`r`n}" | Out-File (Join-Path $root "project\src\main.rs") -Encoding ascii
  "[package]`r`nname = `"lab`"`r`nversion = `"0.1.0`"" | Out-File (Join-Path $root "project\Cargo.toml") -Encoding ascii
  Copy-Item $samples.png1 (Join-Path $root "project\assets\logo.png")
  "Apache License copy without extension" | Out-File (Join-Path $root "LICENSE_SIN_EXTENSION") -Encoding ascii
  $rng = New-Object System.Random 2026
  $big = New-Object byte[] (1536 * 1024); $rng.NextBytes($big)
  [IO.File]::WriteAllBytes((Join-Path $root "datos.bin"), $big)
  "secreto" | Out-File (Join-Path $root "oculto.txt") -Encoding ascii
  attrib +h (Join-Path $root "oculto.txt")
}

function Manifest($root, $name, $deleted) {
  # Skip the protected system folders before descending: even an administrator cannot list
  # "System Volume Information", and with ErrorActionPreference=Stop that would abort the lab.
  $top = Get-ChildItem $root -Force | Where-Object { $_.Name -notmatch '^(System Volume Information|\$RECYCLE\.BIN)$' }
  $files = @($top | Where-Object { -not $_.PSIsContainer }) + @($top | Where-Object { $_.PSIsContainer } | ForEach-Object { Get-ChildItem $_.FullName -Recurse -File -Force })
  $items = $files | ForEach-Object {
    $rel = $_.FullName.Substring($root.Length).Replace('\', '/')
    [pscustomobject]@{
      path    = "/" + $rel
      size    = $_.Length
      sha256  = (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower()
      deleted = [bool]($deleted | Where-Object { ("/" + $rel).StartsWith($_) })
    }
  }
  $items | ConvertTo-Json -Depth 3 | Out-File (Join-Path $Out "$name.manifest.json") -Encoding utf8
}

$toDelete = @("/photos/vacaciones.jpg", "/docs/", "/project/", "/LICENSE_SIN_EXTENSION", "/datos.bin", "/oculto.txt")

function Delete-Set($root) {
  Remove-Item (Join-Path $root "photos\vacaciones.jpg") -Force
  Remove-Item (Join-Path $root "docs") -Recurse -Force
  Remove-Item (Join-Path $root "project") -Recurse -Force
  Remove-Item (Join-Path $root "LICENSE_SIN_EXTENSION") -Force
  Remove-Item (Join-Path $root "datos.bin") -Force
  Remove-Item (Join-Path $root "oculto.txt") -Force
}

try {
  foreach ($cfg in @(
      @{ name = "ntfs";  fs = "ntfs";  label = "LABNTFS" },
      @{ name = "fat32"; fs = "fat32"; label = "LABFAT32" },
      @{ name = "exfat"; fs = "exfat"; label = "LABEXFAT" })) {
    Log "--- $($cfg.name) ---"
    $d = New-LabDisk $cfg.name $cfg.fs $cfg.label 64
    try {
      Populate $d.Root
      Flush-Lab $d
      $del = $toDelete
      if ($cfg.fs -eq "ntfs") {
        # Recycle Bin scenario: send to the bin, then empty it.
        Add-Type -AssemblyName Microsoft.VisualBasic
        [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile((Join-Path $d.Root "audio\gota.wav"), 'OnlyErrorDialogs', 'SendToRecycleBin')
        $del = $toDelete + "/audio/gota.wav"
        # The wav is gone from the volume now; record it from the original sample.
      }
      Manifest $d.Root $cfg.name $del
      if ($cfg.fs -eq "ntfs") {
        $m = Get-Content (Join-Path $Out "ntfs.manifest.json") -Raw | ConvertFrom-Json
        $m += [pscustomobject]@{ path = "/audio/gota.wav"; size = (Get-Item $samples.wav).Length; sha256 = (Get-FileHash $samples.wav -Algorithm SHA256).Hash.ToLower(); deleted = $true }
        $m | ConvertTo-Json -Depth 3 | Out-File (Join-Path $Out "ntfs.manifest.json") -Encoding utf8
        Clear-RecycleBin -DriveLetter $d.Letter -Force -ErrorAction SilentlyContinue
      }
      Delete-Set $d.Root
      Flush-Lab $d
      Start-Sleep -Seconds 1
    } finally { Close-LabDisk $d }
  }

  # Formatted drive scenario: FAT32 full of files, then quick-formatted as NTFS.
  Log "--- formatted ---"
  $d = New-LabDisk "formatted" "fat32" "OLDUSB" 64
  try {
    Populate $d.Root
    Flush-Lab $d
    Manifest $d.Root "formatted" @("/")
    Run-Diskpart @("select vdisk file=`"$($d.Vhd)`"", "select partition 1", "format fs=ntfs quick label=NEWUSB")
  } finally { Close-LabDisk $d }
  Log "LAB OK"
} catch {
  Log "LAB FAILED: $_"
  exit 1
}
