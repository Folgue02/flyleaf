# Builds Flyleaf and packs it into a Windows installer.
#
# Needs: Rust (https://rustup.rs) and NSIS (winget install NSIS.NSIS).
# Run from anywhere:  powershell -ExecutionPolicy Bypass -File packaging\windows\build-installer.ps1
# Result:             packaging\windows\out\Flyleaf-<version>-setup.exe

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")

$manifest = Get-Content (Join-Path $root "Cargo.toml") -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "No version found in Cargo.toml" }
$version = $Matches[1]

$makensis = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source
if (-not $makensis) {
    $makensis = @(${env:ProgramFiles(x86)}, $env:ProgramFiles) | Where-Object { $_ } |
        ForEach-Object { Join-Path $_ "NSIS\makensis.exe" } |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $makensis) { throw "NSIS was not found. Install it with: winget install NSIS.NSIS" }

Push-Location $root
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    New-Item -ItemType Directory -Force (Join-Path $PSScriptRoot "out") | Out-Null
    $program = Join-Path $root "target\release\flyleaf.exe"
    & $makensis "/DVERSION=$version" "/DPROGRAM=$program" (Join-Path $PSScriptRoot "flyleaf.nsi")
    if ($LASTEXITCODE -ne 0) { throw "NSIS failed" }
} finally {
    Pop-Location
}
Write-Host "Installer written to packaging\windows\out\Flyleaf-$version-setup.exe"
