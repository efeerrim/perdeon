# Smoke-test the finished Windows kit exactly as a tester receives it: unpack the ZIP into a folder
# with a space and Turkish letters in its name, then use the .cmd launchers.
#
#   pwsh -File packaging/rc/smoke-kit.ps1 -Archive KIT.zip [-ReportDir DIR]
#
# CHANGES THE DISPLAY LAYOUT of the current session and therefore refuses to run outside CI.
# A stage that refuses to start because the machine has too few displays (exit code 3) is reported
# as "refused", never as passed. Exit codes: 0 ok, 1 a check failed, 2 usage or refused.
param(
    [string]$Archive = "",
    [string]$ReportDir = ""
)

$ErrorActionPreference = "Stop"
if (-not $Archive -or -not (Test-Path -LiteralPath $Archive -PathType Leaf)) {
    Write-Host "Usage: smoke-kit.ps1 -Archive KIT.zip [-ReportDir DIR]"
    exit 2
}
if ($env:CI -ne "true") {
    Write-Host "Refused: this test changes the display layout. It only runs on CI machines."
    exit 2
}

$PowerShell51 = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
$env:PERDEON_KIT_NO_PAUSE = "1"
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
$script:Failed = 0

# Runs a program and judges its exit code.
function Step([string]$Name, [int[]]$Allowed, [string]$Program, [string[]]$Arguments = @()) {
    Write-Host "::group::$Name"
    $global:LASTEXITCODE = -1
    & $Program @Arguments | Out-Host
    $Code = $LASTEXITCODE
    Write-Host "::endgroup::"
    if ($Allowed -notcontains $Code) {
        Write-Host "::error::${Name}: exit code $Code (expected: $Allowed)"
        $script:Failed = 1
    } elseif ($Code -eq 3) {
        Write-Host "::warning::${Name}: refused on this machine (exit code 3); nothing was proven"
    } else {
        Write-Host "ok: $Name (exit code $Code)"
    }
}

# Runs a launcher, then tells from its report how much was really checked: a virtual machine with
# one display skips most of the layout checks.
function Stage([string]$Kind, [string]$Name, [int[]]$Allowed, [string]$Launcher, [string[]]$Arguments = @()) {
    Step $Name $Allowed (Join-Path $Kit $Launcher) $Arguments
    $Report = Get-ChildItem -LiteralPath (Join-Path $Kit "raporlar") -Filter "perdeon-qa-$Kind-*.json" | Select-Object -First 1
    if (-not $Report) {
        Write-Host "::error::${Name}: no report in raporlar"
        $script:Failed = 1
        return
    }
    $Summary = (Get-Content -Raw -Encoding UTF8 -LiteralPath $Report.FullName | ConvertFrom-Json).summary
    Write-Host "checks ($Kind): $($Summary.passed) passed, $($Summary.failed) failed, $($Summary.skipped) skipped"
}

# Capital S with cedilla, dotted capital I, soft g: written as code points to keep this file ASCII.
$Turkish = -join ([char]0x015E, [char]0x0130, [char]0x011F)
$TempRoot = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { $env:TEMP }
$Work = Join-Path $TempRoot "Perdeon Deneme $Turkish $PID"
New-Item -ItemType Directory -Force -Path $Work | Out-Null
try {
    Expand-Archive -LiteralPath $Archive -DestinationPath $Work
    $Kit = (Get-ChildItem -LiteralPath $Work -Directory | Select-Object -First 1).FullName
    $KitScript = Join-Path $PSScriptRoot "kit.py"
    $Consent = @("--non-interactive", "--yes-change-layout")

    $Rescue = Join-Path $Kit "rescue\perdeon-rescue.ps1"
    $RunFile = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File")

    # A kit needs no Python; only this check of the packaging does.
    if (Get-Command python -ErrorAction SilentlyContinue) {
        Step "kit matches its manifest" @(0) "python" @($KitScript, "verify", $Kit)
    } else {
        Write-Host "::warning::no Python here; the manifest was not checked on this machine"
    }
    Step "rescue tool self-test" @(0, 3) $PowerShell51 ($RunFile + @($Rescue, "-Action", "selftest"))
    $RescueTest = Join-Path $PSScriptRoot "..\..\scripts\rescue\tests\windows\ci-rescue-test.ps1"
    if (Test-Path -LiteralPath $RescueTest) {
        Step "rescue tool restores a changed display mode" @(0, 3) $PowerShell51 (
            $RunFile + @($RescueTest, "-RescueScript", $Rescue))
    } else {
        Write-Host "::warning::ci-rescue-test.ps1 is missing; not executed"
    }
    Stage "readonly" "stage 1, read-only" @(0) "1-SALT-OKUNUR-TEST.cmd"
    Stage "layout" "stage 2, display layout" @(0, 3) "2-EKRAN-DUZENI-TESTI.cmd" $Consent
    Stage "pointer" "stage 3, pointer" @(0, 3) "3-IMLEC-TESTI.cmd" $Consent
    if ($ReportDir) {
        New-Item -ItemType Directory -Force -Path $ReportDir | Out-Null
        Get-ChildItem -LiteralPath (Join-Path $Kit "raporlar") -File |
            ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $ReportDir }
    }

    # The rescue launcher has to work when nothing else in the kit does.
    # Windows on ARM and virus scanners can hold a program file for a moment after it has ended. A
    # process of the kit that is still there is a defect, though.
    $Bin = Join-Path $Kit "bin"
    $Left = @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($Kit) })
    if ($Left.Count) {
        Write-Host "::error::still running after the stages: $($Left.Name -join ', ')"
        $script:Failed = 1
    }
    for ($Try = 1; (Test-Path -LiteralPath $Bin) -and $Try -le 30; $Try++) {
        Remove-Item -Recurse -Force -LiteralPath $Bin -ErrorAction SilentlyContinue
        if (Test-Path -LiteralPath $Bin) { Start-Sleep -Seconds 1 }
    }
    if (Test-Path -LiteralPath $Bin) { throw "bin is still in use after 30 seconds" }
    Step "stage 1 explains missing files" @(1) (Join-Path $Kit "1-SALT-OKUNUR-TEST.cmd")
    $Message = (& (Join-Path $Kit "1-SALT-OKUNUR-TEST.cmd") | Out-String)
    if ($Message -notmatch "bulunamad$([char]0x0131)") {
        Write-Host "::error::the launcher does not print readable Turkish text"
        $script:Failed = 1
    }
    Step "rescue launcher without bin" @(0, 3) (Join-Path $Kit "0-KURTARMA.cmd")
    Remove-Item -Recurse -Force -LiteralPath (Join-Path $Kit "rescue")
    Step "rescue launcher explains missing files" @(1) (Join-Path $Kit "0-KURTARMA.cmd")
} finally {
    Remove-Item -Recurse -Force -LiteralPath $Work -ErrorAction SilentlyContinue
}
exit $script:Failed
