# Invoked by release packaging on the build machine only. End users need no MSYS2 or PATH changes.
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$Msys = if ($env:PERDEON_MSYS2_ROOT) { $env:PERDEON_MSYS2_ROOT } else { 'C:\msys64' }
$Bash = Join-Path $Msys 'usr\bin\bash.exe'
if (!(Test-Path $Bash)) { throw "Cannot find the MSYS2 build environment at $Msys" }
$PreviousSystem = $env:MSYSTEM
$PreviousDirectory = $env:CHERE_INVOKING
Push-Location $Root
try {
    $env:MSYSTEM = 'UCRT64'
    $env:CHERE_INVOKING = '1'
    if ($env:GITHUB_ACTIONS -eq 'true') {
        & $Bash -lc 'pacman -S --needed --noconfirm make diffutils nasm mingw-w64-ucrt-x86_64-gcc mingw-w64-ucrt-x86_64-pkgconf'
        if ($LASTEXITCODE -ne 0) { throw 'MSYS2 build tools unavailable' }
    }
    & $Bash -lc 'bash packaging/media/build.sh dist/media/windows'
    if ($LASTEXITCODE -ne 0) { throw 'Building private video tools failed' }
    # Verify that a clean machine can launch each helper without MinGW DLLs on PATH.
    $OldPath = $env:Path
    try {
        $env:Path = "$env:SystemRoot\System32"
        foreach ($Tool in 'ffmpeg', 'ffprobe', 'ffplay') {
            & ".\dist\media\windows\$Tool.exe" -version | Out-Null
            if ($LASTEXITCODE -ne 0) { throw "$Tool needs an external DLL" }
        }
    } finally { $env:Path = $OldPath }
} finally {
    $env:MSYSTEM = $PreviousSystem
    $env:CHERE_INVOKING = $PreviousDirectory
    Pop-Location
}
