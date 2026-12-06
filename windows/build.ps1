# Build SwiftFox for Windows.
#   powershell -ExecutionPolicy Bypass -File windows\build.ps1
# Output (in the repository's dist\ folder):
#   SwiftFox-<version>-windows-x64-setup.exe     installer (needs Inno Setup 6)
#   SwiftFox-<version>-windows-x64-portable.zip  unzip and run
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path (Split-Path $PSScriptRoot -Parent) "dist"
New-Item -ItemType Directory -Force -Path $dist | Out-Null

Write-Host "==> Building SwiftFox $version"
cargo build --release --locked -p swiftfox
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$exe = Join-Path $PSScriptRoot "target\release\swiftfox.exe"

$zip = Join-Path $dist "SwiftFox-$version-windows-x64-portable.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $exe -DestinationPath $zip
Write-Host "==> Portable: $zip"

$iscc = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iscc) {
    & $iscc /Q "/DAppVersion=$version" installer\SwiftFox.iss
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Write-Host "==> Installer: $dist\SwiftFox-$version-windows-x64-setup.exe"
} else {
    Write-Warning "Inno Setup 6 not found, skipped the installer. Install it with: winget install JRSoftware.InnoSetup"
}
