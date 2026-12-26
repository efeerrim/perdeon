# Build the Windows x64 release-candidate test kit from the current checkout.
# Usage: pwsh -File packaging/rc/build-kit-windows.ps1
# Needs the Rust MSVC toolchain and Python 3. Output: dist/rc/Perdeon-<label>-test-windows-x64.zip
$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
. (Join-Path $PSScriptRoot "..\lib\ReleaseEnv.ps1")

Push-Location $RepoRoot
try {
    $BinDir = Build-PerdeonRelease $RepoRoot @("perdeon", "perdeonw", "perdeon-qa")
    & python packaging/rc/kit.py assemble --platform windows-x64 --target $PerdeonWindowsTarget --bin-dir $BinDir
    if ($LASTEXITCODE -ne 0) { throw "kit assembly failed" }
} finally {
    Pop-Location
}
