# Build a portable, self-contained Perdeon Windows x64 archive with SHA-256 verification.
# Usage: pwsh -File packaging/windows/build-portable.ps1 [-Version 0.3.0-beta.1]
param(
    [string]$Version = "0.3.0-beta.1"
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$OutDir = Join-Path $RepoRoot "dist\windows"
$Stage = Join-Path $OutDir "Perdeon-$Version-windows-x64-portable"
$ZipPath = "$Stage.zip"
. (Join-Path $PSScriptRoot "..\lib\ReleaseEnv.ps1")

Push-Location $RepoRoot
try {
    $BinDir = Build-PerdeonRelease $RepoRoot @("perdeon", "perdeonw")
    if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
    New-Item -ItemType Directory -Force -Path $Stage | Out-Null

    Copy-Item (Join-Path $BinDir "perdeon.exe") (Join-Path $Stage "perdeon.exe")
    Copy-Item (Join-Path $BinDir "perdeonw.exe") (Join-Path $Stage "perdeonw.exe")
    Copy-Item "contrib\config.example.toml" (Join-Path $Stage "config.example.toml")
    Copy-Item "LICENSE" (Join-Path $Stage "LICENSE")
    Copy-Item "LICENSE-MIT" (Join-Path $Stage "LICENSE-MIT")
    Copy-Item "LICENSE-APACHE" (Join-Path $Stage "LICENSE-APACHE")
    Copy-Item "THIRD_PARTY_LICENSES.md" (Join-Path $Stage "THIRD_PARTY_LICENSES.md")
    if (Test-Path "README.md") { Copy-Item "README.md" (Join-Path $Stage "README.md") }

    if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
    Compress-Archive -Path "$Stage\*" -DestinationPath $ZipPath
    Remove-Item -Recurse -Force $Stage

    $Hash = (Get-FileHash -Algorithm SHA256 $ZipPath).Hash.ToLower()
    "$Hash  $(Split-Path -Leaf $ZipPath)" | Out-File -Encoding ascii "$ZipPath.sha256"
    Write-Host "Built portable archive: $ZipPath"
    Write-Host "SHA-256: $Hash"
} finally {
    Pop-Location
}
