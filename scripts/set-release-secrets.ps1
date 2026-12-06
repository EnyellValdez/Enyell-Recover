# Sets the two repository secrets the Release workflow needs to sign updates:
#   TAURI_SIGNING_PRIVATE_KEY           from %USERPROFILE%\.tauri\enyell-recover.key
#   TAURI_SIGNING_PRIVATE_KEY_PASSWORD  from %USERPROFILE%\.tauri\enyell-recover.password.txt
#
# Run it yourself, once, from the repository folder:
#   powershell -ExecutionPolicy Bypass -File scripts\set-release-secrets.ps1
# It signs in to GitHub in your browser if needed and hands the files to the GitHub CLI.
# The values are never printed.

$ErrorActionPreference = "Stop"
$repo = "EnyellValdez/Enyell-Recover"

$gh = (Get-Command gh -ErrorAction SilentlyContinue).Source
if (-not $gh) { $gh = "C:\Program Files\GitHub CLI\gh.exe" }
if (-not (Test-Path $gh)) { throw "GitHub CLI not found. Install it with: winget install GitHub.cli" }

& $gh auth status --hostname github.com *> $null
if ($LASTEXITCODE -ne 0) {
    Write-Host "Sign in to GitHub in the browser window that opens."
    & $gh auth login --hostname github.com --git-protocol https --web
    if ($LASTEXITCODE -ne 0) { throw "GitHub sign-in did not finish." }
}

$dir = Join-Path $env:USERPROFILE ".tauri"
$key = Join-Path $dir "enyell-recover.key"
$password = Join-Path $dir "enyell-recover.password.txt"
foreach ($f in $key, $password) {
    if (-not (Test-Path $f)) { throw "Missing $f" }
}

# Text piped to a program uses $OutputEncoding (ASCII in Windows PowerShell 5.1).
$OutputEncoding = New-Object System.Text.UTF8Encoding $false
(Get-Content -Raw $key).Trim() | & $gh secret set TAURI_SIGNING_PRIVATE_KEY --repo $repo
if ($LASTEXITCODE -ne 0) { throw "Could not set TAURI_SIGNING_PRIVATE_KEY." }
(Get-Content -Raw $password).Trim() | & $gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo $repo
if ($LASTEXITCODE -ne 0) { throw "Could not set TAURI_SIGNING_PRIVATE_KEY_PASSWORD." }

Write-Host ""
Write-Host "Secrets set on ${repo}:"
& $gh secret list --repo $repo
