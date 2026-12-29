# Builds Flyleaf and packs it into a Windows installer.
#
# Needs: Rust (https://rustup.rs) and Inno Setup 6.3 or newer
#        (winget install JRSoftware.InnoSetup).
# Run from anywhere:  powershell -ExecutionPolicy Bypass -File packaging\windows\build-installer.ps1
# Result:             packaging\windows\out\Flyleaf-<version>-setup.exe

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")

$manifest = Get-Content (Join-Path $root "Cargo.toml") -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "No version found in Cargo.toml" }
$version = $Matches[1]

$iscc = (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source
if (-not $iscc) {
    $folders = @(${env:ProgramFiles(x86)}, $env:ProgramFiles, "$env:LOCALAPPDATA\Programs") | Where-Object { $_ }
    $iscc = $folders |
        ForEach-Object { Get-ChildItem (Join-Path $_ "Inno Setup *\ISCC.exe") -ErrorAction SilentlyContinue } |
        Select-Object -First 1 -ExpandProperty FullName
}
if (-not $iscc) { throw "Inno Setup was not found. Install it with: winget install JRSoftware.InnoSetup" }

Push-Location $root
try {
    cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    & $iscc "/DAppVersion=$version" (Join-Path $PSScriptRoot "flyleaf.iss")
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }
} finally {
    Pop-Location
}
Write-Host "Installer written to packaging\windows\out\Flyleaf-$version-setup.exe"
