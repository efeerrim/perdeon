# Prove the Inno Setup installer on a throwaway Windows machine: silent install, sign-in entry,
# upgrade over itself, and an uninstall that leaves the user's own files alone.
#
#   pwsh -File packaging/windows/smoke-installer.ps1 -Setup Perdeon-...-setup.exe
#
# Installs software and writes to the current user's profile, so it refuses to run outside CI.
param(
    [string]$Setup = ""
)

$ErrorActionPreference = "Stop"
if (-not $Setup -or -not (Test-Path -LiteralPath $Setup -PathType Leaf)) {
    Write-Host "Usage: smoke-installer.ps1 -Setup SETUP.exe"
    exit 2
}
if ($env:CI -ne "true") {
    Write-Host "Refused: this test installs software. It only runs on CI machines."
    exit 2
}

$AppDir = Join-Path $env:LOCALAPPDATA "Programs\Perdeon"
$ConfigDir = Join-Path $env:APPDATA "Perdeon"
$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$Silent = @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")

function Assert([bool]$Condition, [string]$What) {
    if (-not $Condition) { throw "FAILED: $What" }
    Write-Host "ok: $What"
}

function Invoke-Setup([string]$Path) {
    $Process = Start-Process -FilePath $Path -ArgumentList $Silent -PassThru -Wait
    Assert ($Process.ExitCode -eq 0) "$(Split-Path -Leaf $Path) exits with 0"
}

function Get-RunEntry { return (Get-ItemProperty -Path $RunKey -ErrorAction SilentlyContinue).Perdeon }

Assert (-not (Test-Path $AppDir)) "machine is clean before the test"
New-Item -ItemType Directory -Force -Path $ConfigDir | Out-Null
$UserFiles = @{
    "config.toml" = "# written by the user before installation`r`n"
    "poster.dat"  = "user artwork"
}
foreach ($Name in $UserFiles.Keys) {
    [IO.File]::WriteAllText((Join-Path $ConfigDir $Name), $UserFiles[$Name])
}
function Assert-UserFiles([string]$When) {
    foreach ($Name in $UserFiles.Keys) {
        $Path = Join-Path $ConfigDir $Name
        Assert ((Test-Path $Path) -and [IO.File]::ReadAllText($Path) -ceq $UserFiles[$Name]) "$Name unchanged after $When"
    }
}

Invoke-Setup $Setup
foreach ($Name in "perdeon.exe", "perdeonw.exe", "config.example.toml", "LICENSE", "THIRD_PARTY_LICENSES.md",
        "media\ffmpeg.exe", "media\ffprobe.exe", "media\ffplay.exe", "media\NOTICE.txt",
        "media\FFmpeg-LGPL.txt", "media\SDL2-LICENSE.txt") {
    Assert (Test-Path (Join-Path $AppDir $Name)) "$Name installed"
}
& (Join-Path $AppDir "perdeon.exe") --version | Out-Host
Assert ($LASTEXITCODE -eq 0) "installed perdeon.exe runs"
Assert ((Get-RunEntry) -eq "`"$AppDir\perdeonw.exe`" daemon") "sign-in entry starts the background agent"
Assert-UserFiles "install"
Assert (-not (Test-Path (Join-Path $AppDir "perdeon-direct"))) "silent installs use their own updater"

# Hold an image in use. A silent upgrade must back off without closing anything.
$Locked = [System.IO.File]::OpenRead((Join-Path $AppDir "perdeonw.exe"))
try {
    $Deferred = Start-Process -FilePath $Setup -ArgumentList $Silent -PassThru -Wait
    Assert ($Deferred.ExitCode -ne 0) "upgrade deferred while Perdeon is in use"
} finally {
    $Locked.Dispose()
}

Invoke-Setup $Setup
Assert-UserFiles "upgrade"

Invoke-Setup (Join-Path $AppDir "unins000.exe")
# The uninstaller finishes from a temporary copy of itself.
$Deadline = (Get-Date).AddSeconds(30)
while ((Test-Path (Join-Path $AppDir "perdeon.exe")) -and (Get-Date) -lt $Deadline) { Start-Sleep -Milliseconds 500 }
Assert (-not (Test-Path (Join-Path $AppDir "perdeon.exe"))) "program files removed"
Assert ($null -eq (Get-RunEntry)) "sign-in entry removed"
Assert-UserFiles "uninstall"
Write-Host "Installer smoke test PASSED."
