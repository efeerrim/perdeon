#Requires -Version 5.1
<#
.SYNOPSIS
    Proves perdeon-rescue.ps1 on a real, disposable Windows machine (CI runner).
.DESCRIPTION
    MUTATING: changes the display resolution through ChangeDisplaySettingsEx (temporary, never
    written to the registry) and expects the rescue tool to bring it back. It refuses to start
    outside CI unless -AllowDisplayChanges is given.

    Exit codes: 0 all checks passed, 1 a check failed, 2 refused, 3 not executed because this
    session offers no usable display. Treat 3 as "nothing was proven", not as success.
.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File scripts\rescue\tests\windows\ci-rescue-test.ps1
#>
param(
    [string]$RescueScript = '',
    [string]$PowerShell = 'powershell.exe',
    [switch]$AllowDisplayChanges
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

if (-not $AllowDisplayChanges -and $env:CI -ne 'true') {
    Write-Host 'Refused: this test changes the display resolution. Run it on a CI runner or pass -AllowDisplayChanges.'
    exit 2
}
if (-not $RescueScript) { $RescueScript = Join-Path $PSScriptRoot '..\..\perdeon-rescue.ps1' }
$RescueScript = (Resolve-Path -LiteralPath $RescueScript).Path

$NativeSource = @'
using System;
using System.Runtime.InteropServices;

namespace PerdeonRescueTest
{
    // DEVMODEW, 220 bytes, display variant of the first union.
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct DevMode
    {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
        public ushort SpecVersion;
        public ushort DriverVersion;
        public ushort Size;
        public ushort DriverExtra;
        public uint Fields;
        public int PositionX;
        public int PositionY;
        public uint Orientation;
        public uint FixedOutput;
        public short Color;
        public short Duplex;
        public short YResolution;
        public short TTOption;
        public short Collate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FormName;
        public ushort LogPixels;
        public uint BitsPerPel;
        public uint Width;
        public uint Height;
        public uint DisplayFlags;
        public uint Frequency;
        public uint IcmMethod;
        public uint IcmIntent;
        public uint MediaType;
        public uint DitherType;
        public uint Reserved1;
        public uint Reserved2;
        public uint PanningWidth;
        public uint PanningHeight;
    }

    public static class Display
    {
        private const int CurrentSettings = -1;
        private const uint FieldPelsWidth = 0x80000;
        private const uint FieldPelsHeight = 0x100000;

        [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "EnumDisplaySettingsW")]
        private static extern bool EnumDisplaySettings(string device, int index, ref DevMode mode);

        [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "ChangeDisplaySettingsExW")]
        private static extern int ChangeDisplaySettingsEx(string device, ref DevMode mode, IntPtr window, uint flags, IntPtr parameter);

        private static DevMode Read(int index, out bool found)
        {
            DevMode mode = new DevMode();
            mode.Size = (ushort)Marshal.SizeOf(typeof(DevMode));
            found = EnumDisplaySettings(null, index, ref mode);
            return mode;
        }

        public static string GetResolution()
        {
            bool found;
            DevMode mode = Read(CurrentSettings, out found);
            return found ? mode.Width.ToString() + "x" + mode.Height.ToString() : "";
        }

        // Switches the primary display to another resolution. Returns it, or "" if none works.
        public static string ChangeResolution()
        {
            bool found;
            DevMode current = Read(CurrentSettings, out found);
            if (!found) { return ""; }
            for (int i = 0; i < 1000; i++)
            {
                DevMode mode = Read(i, out found);
                if (!found) { return ""; }
                if (mode.Width < 800 || mode.Height < 600 || mode.BitsPerPel != current.BitsPerPel) { continue; }
                if (mode.Width == current.Width && mode.Height == current.Height) { continue; }
                mode.Fields = FieldPelsWidth | FieldPelsHeight;
                if (ChangeDisplaySettingsEx(null, ref mode, IntPtr.Zero, 0, IntPtr.Zero) == 0)
                {
                    return mode.Width.ToString() + "x" + mode.Height.ToString();
                }
            }
            return "";
        }
    }
}
'@
Add-Type -TypeDefinition $NativeSource
# The rescue tool writes UTF-8 when redirected; decode it as such so the CI log is readable.
try { [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false) } catch { Write-Host 'console encoding left unchanged' }

$work = Join-Path ([System.IO.Path]::GetTempPath()) ('perdeon-rescue-ci-' + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $work
$started = New-Object System.Collections.ArrayList
$failures = 0
$checks = 0

function Write-Check([string]$Name, [bool]$Passed, [string]$Detail = '') {
    $script:checks++
    $verdict = 'PASS'
    if (-not $Passed) {
        $script:failures++
        $verdict = 'FAIL'
    }
    if ($Detail) { $Detail = " [$Detail]" }
    Write-Host "$verdict  $Name$Detail"
}

function Invoke-Rescue([string[]]$Arguments) {
    # Under 5.1 redirected native stderr would otherwise become a terminating error.
    $ErrorActionPreference = 'Continue'
    $output = & $PowerShell -NoProfile -ExecutionPolicy Bypass -File $RescueScript @Arguments 2>&1
    $code = $LASTEXITCODE
    foreach ($line in $output) { Write-Host "        $line" }
    return $code
}

function Start-Hidden([string]$FilePath, [string]$Arguments) {
    $process = Start-Process -FilePath $FilePath -ArgumentList $Arguments -WindowStyle Hidden -PassThru
    # Reading the handle now is what makes ExitCode available later.
    $null = $process.Handle
    $null = $started.Add($process)
    return $process
}

function Start-Bystander { return Start-Hidden $PowerShell '-NoProfile -Command "Start-Sleep -Seconds 600"' }

function Wait-File([string]$Path, [int]$Seconds) {
    $limit = [Diagnostics.Stopwatch]::StartNew()
    while ($limit.Elapsed.TotalSeconds -lt $Seconds) {
        if (Test-Path -LiteralPath $Path) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}

function Get-WatchArguments([string]$RunDir, [string]$Limit) {
    return "-NoProfile -ExecutionPolicy Bypass -File `"$RescueScript`" -Action watch -Dir `"$RunDir`" $Limit"
}

function Start-Watch([string]$RunDir, [string]$Limit) {
    $process = Start-Hidden $PowerShell (Get-WatchArguments $RunDir $Limit)
    if (-not (Wait-File (Join-Path $RunDir 'watch.ready') 60)) { throw 'watch did not arm within 60 seconds' }
    return $process
}

function New-Run([string]$Name) {
    $folder = Join-Path $work $Name
    $code = Invoke-Rescue @('-Action', 'snapshot', '-Dir', $folder)
    if ($code -ne 0) { throw "snapshot for '$Name' failed with exit code $code" }
    return $folder
}

function Set-OtherResolution {
    $resolution = [PerdeonRescueTest.Display]::ChangeResolution()
    if (-not $resolution) { throw 'the resolution could not be changed' }
    Start-Sleep -Milliseconds 500
    Write-Host "        resolution is now $resolution"
}

function Read-Rescued([string]$RunDir) {
    $file = Join-Path $RunDir 'rescued'
    if (-not (Wait-File $file 60)) { return 'missing' }
    return ((Get-Content -LiteralPath $file) -join ' ')
}

function Test-Back([string]$Name, [string]$RunDir) {
    $code = Invoke-Rescue @('-Action', 'verify', '-Dir', $RunDir)
    $now = [PerdeonRescueTest.Display]::GetResolution()
    Write-Check "$Name`: original layout is back" ($code -eq 0 -and $now -eq $original) "verify=$code resolution=$now"
}

$original = [PerdeonRescueTest.Display]::GetResolution()
$exitCode = 1
$baseline = ''
try {
    Write-Host "PowerShell under test: $PowerShell; starting resolution: $original"
    $code = Invoke-Rescue @('-Action', 'selftest')
    if ($code -eq 3) {
        Write-Host 'NOT EXECUTED: this session has no usable native display mechanism.'
        exit 3
    }
    Write-Check 'selftest' ($code -eq 0) "exit=$code"

    $baseline = New-Run 'baseline'
    Write-Check 'verify right after snapshot' ((Invoke-Rescue @('-Action', 'verify', '-Dir', $baseline)) -eq 0)

    if (-not [PerdeonRescueTest.Display]::ChangeResolution()) {
        Write-Host 'NOT EXECUTED: this display offers no second resolution.'
        exit 3
    }
    Start-Sleep -Milliseconds 500
    $code = Invoke-Rescue @('-Action', 'verify', '-Dir', $baseline)
    Write-Check 'verify notices the changed resolution' ($code -eq 4) "exit=$code"
    $code = Invoke-Rescue @('-Action', 'restore', '-Dir', $baseline)
    Write-Check 'restore' ($code -eq 0) "exit=$code"
    Test-Back 'restore' $baseline

    # The harness dies: the test daemon must be stopped and the layout restored.
    $run = New-Run 'parent-death'
    $impostor = Join-Path $work 'perdeon.exe'
    Copy-Item -LiteralPath (Join-Path $env:SystemRoot 'System32\PING.EXE') -Destination $impostor
    $daemon = Start-Hidden $impostor '-n 600 127.0.0.1'
    Set-Content -LiteralPath (Join-Path $run 'daemon.pid') -Value $daemon.Id
    $parent = Start-Bystander
    $watch = Start-Watch $run "-ParentPid $($parent.Id) -TimeoutSec 600"
    Set-OtherResolution
    Start-Sleep -Seconds 2
    Write-Check 'watch waits while the parent lives' (-not (Test-Path -LiteralPath (Join-Path $run 'rescued')))
    Stop-Process -Id $parent.Id -Force
    $rescued = Read-Rescued $run
    Write-Check 'watch acts on parent death' ($rescued -match 'reason=parent-exited outcome=restored') $rescued
    Write-Check 'watch stops the test daemon' ($daemon.WaitForExit(5000))
    Write-Check 'watch exits with 0' ($watch.WaitForExit(15000) -and $watch.ExitCode -eq 0)
    Test-Back 'parent death' $run

    # The harness hangs. daemon.pid points at an unrelated process, which must survive.
    $run = New-Run 'timeout'
    $bystander = Start-Bystander
    Set-Content -LiteralPath (Join-Path $run 'daemon.pid') -Value $bystander.Id
    $watch = Start-Watch $run "-ParentPid $PID -TimeoutSec 6"
    Set-OtherResolution
    $rescued = Read-Rescued $run
    Write-Check 'watch acts on timeout' ($rescued -match 'reason=timeout outcome=restored') $rescued
    Write-Check 'watch leaves unrelated processes alone' (-not $bystander.HasExited)
    Test-Back 'timeout' $run

    # The harness finishes normally: the watch must go away without touching anything.
    $run = New-Run 'done'
    $parent = Start-Bystander
    $watch = Start-Watch $run "-ParentPid $($parent.Id)"
    Set-OtherResolution
    Set-Content -LiteralPath (Join-Path $run 'done') -Value ''
    Stop-Process -Id $parent.Id -Force
    Write-Check 'watch exits on the done marker' ($watch.WaitForExit(15000) -and $watch.ExitCode -eq 0)
    Write-Check 'watch did not act after done' (-not (Test-Path -LiteralPath (Join-Path $run 'rescued')) -and
        [PerdeonRescueTest.Display]::GetResolution() -ne $original)
    $null = Invoke-Rescue @('-Action', 'restore', '-Dir', $run)
    Test-Back 'done marker' $run

    # The watch shares the harness's console and the user closes that window.
    $run = New-Run 'console-close'
    $harness = Join-Path $work 'harness.ps1'
    $quoted = (Get-WatchArguments $run '-ParentPid __PID__').Replace("'", "''")
    Set-Content -LiteralPath $harness -Encoding UTF8 -Value @(
        "Start-Process -FilePath '$PowerShell' -NoNewWindow -ArgumentList ('$quoted'.Replace('__PID__', `"`$PID`"))"
        'Start-Sleep -Seconds 600'
    )
    $parent = Start-Process -FilePath $PowerShell -PassThru -WindowStyle Minimized -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$harness`""
    $null = $started.Add($parent)
    if (-not (Wait-File (Join-Path $run 'watch.ready') 60)) { throw 'watch in a shared console did not arm' }
    Set-OtherResolution
    $parent.Refresh()
    if ($parent.CloseMainWindow()) {
        $rescued = Read-Rescued $run
        Write-Check 'watch survives its console window being closed' ($rescued -match 'reason=parent-exited outcome=restored') $rescued
    } else {
        Write-Host 'NOT EXECUTED: this session gives the console no window to close; ending the parent instead.'
        Stop-Process -Id $parent.Id -Force
        $null = Read-Rescued $run
    }
    Test-Back 'console closed' $run

    $code = Invoke-Rescue @('-Action', 'emergency', '-Dir', $baseline)
    Write-Check 'emergency' ($code -eq 0) "exit=$code"

    # WDAC / AppLocker machines run scripts in Constrained Language Mode.
    $escaped = $RescueScript.Replace("'", "''")
    foreach ($case in @(@('snapshot', 3), @('emergency', 0))) {
        $command = "`$ExecutionContext.SessionState.LanguageMode = 'ConstrainedLanguage'; & '$escaped' -Action $($case[0]) -Dir '$work'; exit `$LASTEXITCODE"
        & $PowerShell -NoProfile -ExecutionPolicy Bypass -Command $command | ForEach-Object { Write-Host "        $_" }
        Write-Check "constrained language mode: $($case[0])" ($LASTEXITCODE -eq $case[1]) "exit=$LASTEXITCODE"
    }

    if ($failures -eq 0) { $exitCode = 0 }
} catch {
    Write-Host "FAIL  aborted: $($_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))"
} finally {
    foreach ($process in $started) { if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue } }
    if ($baseline) { $null = Invoke-Rescue @('-Action', 'restore', '-Dir', $baseline) }
    Get-ChildItem -LiteralPath $work -Recurse -Filter 'watch.log' | ForEach-Object {
        Write-Host "--- $($_.Directory.Name)\watch.log"
        Get-Content -LiteralPath $_.FullName -Encoding UTF8 | ForEach-Object { Write-Host "    $_" }
    }
    Start-Sleep -Milliseconds 500
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Host "$checks checks, $failures failed"
exit $exitCode
