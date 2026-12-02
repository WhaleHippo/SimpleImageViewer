[CmdletBinding()]
param(
    [ValidateSet('x86_64-pc-windows-msvc', 'aarch64-pc-windows-msvc')]
    [string]$Target = 'x86_64-pc-windows-msvc',
    [string]$OutputDirectory = 'release'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:OS -ne 'Windows_NT') { throw 'Run this script on Windows with the MSVC C++ build tools installed.' }

$repository = Split-Path -Parent $PSScriptRoot
Push-Location $repository
try {
    & rustup target add $Target
    if ($LASTEXITCODE -ne 0) { throw 'Could not install the Rust Windows target.' }

    # Both the native egui interface and image codecs are compiled by Cargo.
    & cargo build --release --locked --target $Target
    if ($LASTEXITCODE -ne 0) { throw 'Cargo release build failed.' }

    $metadataJson = & cargo metadata --format-version 1 --no-deps --locked
    if ($LASTEXITCODE -ne 0) { throw 'Could not determine the Cargo target directory.' }
    $metadata = $metadataJson | ConvertFrom-Json
    $builtExecutable = Join-Path $metadata.target_directory "$Target/release/simple-image-viewer.exe"
    if (-not (Test-Path -LiteralPath $builtExecutable -PathType Leaf)) { throw "Missing executable: $builtExecutable" }

    $verificationDirectory = Join-Path $metadata.target_directory 'portable-verification'
    New-Item -ItemType Directory -Force -Path $verificationDirectory | Out-Null
    $reportPath = Join-Path $verificationDirectory 'imports.json'
    if (Test-Path -LiteralPath $reportPath) { Remove-Item -LiteralPath $reportPath }
    # The auditor is a host Rust executable, so ARM64 cross-builds can still be
    # inspected on an x64 build PC. No Node.js or SDK inspection tool is needed.
    & cargo run --package pe-audit --release --locked -- $builtExecutable $reportPath
    if ($LASTEXITCODE -ne 0) { throw 'Portable DLL dependency verification failed; no executable was exported.' }

    New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
    $portableExecutable = Join-Path $OutputDirectory 'SimpleImageViewer.exe'
    Copy-Item -LiteralPath $builtExecutable -Destination $portableExecutable -Force
    $hash = (Get-FileHash -LiteralPath $portableExecutable -Algorithm SHA256).Hash.ToLowerInvariant()
    "$hash  SimpleImageViewer.exe" | Set-Content -LiteralPath (Join-Path $verificationDirectory 'SHA256SUMS.txt') -Encoding ascii
    $bytes = (Get-Item -LiteralPath $portableExecutable).Length
    Write-Host "Portable executable: $((Resolve-Path -LiteralPath $portableExecutable).Path) ($bytes bytes)"
    Write-Host "SHA256: $hash"
    Write-Host "Checksum report: $(Join-Path $verificationDirectory 'SHA256SUMS.txt')"
    Write-Host "DLL import report: $reportPath"
    Write-Host 'Distribute only SimpleImageViewer.exe. Rendering uses the Windows graphics driver.'
} finally {
    Pop-Location
}
