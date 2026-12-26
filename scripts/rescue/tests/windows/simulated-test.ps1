#Requires -Version 7.2
<#
.SYNOPSIS
    Runs perdeon-rescue.ps1 end to end against the simulated CCD in fake-ccd.c.
.DESCRIPTION
    Runs in the container (run-in-container.sh) and covers what a single-monitor CI runner cannot:
    mirroring, two adapters, reboots, unplugged monitors, driver refusals and locked sessions.
    A pass proves the tool's logic against the documented API contract, not Windows itself.
#>
param([string]$Filter = '*')

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$rescue = (Resolve-Path (Join-Path $PSScriptRoot '../../perdeon-rescue.ps1')).Path
$work = Join-Path ([System.IO.Path]::GetTempPath()) ('sim-' + [Guid]::NewGuid().ToString('N'))
$system32 = Join-Path $work 'windows/System32'
$null = New-Item -ItemType Directory -Path $system32

$env:LD_LIBRARY_PATH = '/sim/native'
$env:PATH = "/sim/bin:$env:PATH"
$env:SystemRoot = Join-Path $work 'windows'
$env:FAKE_CCD_STATE = Join-Path $work 'ccd.state'

# FAIL bits of fake-ccd.c
$failSupplied = 1; $failVirtual = 2; $failCurrent = 4; $failExtend = 8; $failAccess = 16; $failStrict = 32
$plainDriver = 64; $noSourceMode = 128

$script:checks = 0
$script:failures = 0
$script:output = ''

function Install-Tool([string]$Name, [string]$Body) {
    $path = Join-Path $system32 $Name
    Set-Content -LiteralPath $path -Value "#!/bin/sh`n$Body"
    chmod +x $path
}

function Assert([string]$Name, [bool]$Passed, [string]$Detail = '') {
    $script:checks++
    if ($Passed) { Write-Host "  PASS  $Name"; return }
    $script:failures++
    Write-Host "  FAIL  $Name $Detail"
    foreach ($line in $script:output -split "`n") { Write-Host "        | $line" }
}

function Invoke-Rescue {
    $script:output = (& pwsh -NoProfile -File $rescue @args 2>&1 | Out-String).TrimEnd()
    return $LASTEXITCODE
}

function Get-Display { return "$(fakeccd show)" }
function Get-Layout { return (Get-Display) -replace '^[^\[]*', '' }
function Get-Counter([string]$Name) { return [int]([regex]::Match((Get-Display), "$Name=(\d+)").Groups[1].Value) }

function Wait-For([scriptblock]$Condition, [int]$Seconds = 30) {
    $limit = [Diagnostics.Stopwatch]::StartNew()
    while ($limit.Elapsed.TotalSeconds -lt $Seconds) {
        if (& $Condition) { return $true }
        Start-Sleep -Milliseconds 100
    }
    return $false
}

# setsid + exec through sh lets init reap the process, so a dead PID really disappears.
function Start-Orphan([string]$Command) {
    $file = Join-Path $work ([Guid]::NewGuid().ToString('N'))
    sh -c "setsid sh -c 'echo `$`$ > $file; exec $Command' > /dev/null 2>&1 &"
    $null = Wait-For { (Test-Path $file) -and (Get-Content $file) }
    return [int](Get-Content $file)
}

function Test-Running([int]$Id) { return [bool](Get-Process -Id $Id -ErrorAction SilentlyContinue) }

function Start-Watch([string]$RunDir, [string]$Limit) {
    $id = Start-Orphan "sh -c `"pwsh -NoProfile -File $rescue -Action watch -Dir $RunDir $Limit; echo \`$? > $RunDir/exit`""
    if (-not (Wait-For { Test-Path "$RunDir/watch.ready" })) { throw 'watch did not arm' }
    return $id
}

function Get-WatchExit([string]$RunDir) {
    if (-not (Wait-For { (Test-Path "$RunDir/exit") -and (Get-Content "$RunDir/exit") } 60)) { return -1 }
    return [int](Get-Content "$RunDir/exit")
}

function Read-Rescued([string]$RunDir) { return ((Get-Content "$RunDir/rescued") -join ' ') }

# Each scenario starts from a fresh machine with a snapshot taken, unless it is about snapshots.
function Test-Scenario([string]$Name, [scriptblock]$Body, [int]$SecondAdapter = 0) {
    if ($Name -notlike $Filter) { return }
    Write-Host $Name
    fakeccd init $SecondAdapter
    Install-Tool 'DisplaySwitch.exe' "echo `"`$@`" >> $work/displayswitch.log; exec fakeccd topology 4"
    Install-Tool 'taskkill.exe' 'exec kill -TERM "$2"'
    $env:LOCALAPPDATA = Join-Path $work ([Guid]::NewGuid().ToString('N'))
    $script:run = Join-Path $env:LOCALAPPDATA 'PerdeonTest/run one'
    $script:run = $script:run.Replace(' ', '-')
    $script:original = Get-Layout
    $code = Invoke-Rescue -Action snapshot -Dir $script:run
    if ($code -ne 0) { Assert 'snapshot' $false "exit=$code"; return }
    try { & $Body } catch { Assert 'no exception' $false "$_ line $($_.InvocationInfo.ScriptLineNumber)" }
    Assert 'never writes the display database' ((Get-Counter 'saved') -eq 0)
}

# Restoring is not enough: a broken first method would be hidden by a fallback that works.
function Assert-Method([string]$Method) {
    $used = [regex]::Matches($script:output, '\((\S+)(?: \S+)?, kod 0\)') | ForEach-Object { $_.Groups[1].Value }
    Assert "method is $Method" (@($used)[-1] -eq $Method) "used: $used"
}

function Assert-Restored([string]$Name = 'restored exactly') { Assert $Name ((Get-Layout) -eq $script:original) (Get-Display) }

Test-Scenario 'usage errors' {
    Assert 'no action' ((Invoke-Rescue) -eq 2)
    Assert 'unknown action' ((Invoke-Rescue -Action explode) -eq 2)
    Assert 'unknown option' ((Invoke-Rescue -Action verify -Frobnicate 1) -eq 2)
    Assert 'bad pid' ((Invoke-Rescue -Action watch -ParentPid abc) -eq 2)
    Assert 'watch without a limit' ((Invoke-Rescue -Action watch -Dir $run) -eq 2)
    Assert 'usage is Turkish and intact' ($output -match 'Kullanım: .*SANİYE')
}

Test-Scenario 'snapshot' {
    Assert 'snapshot output' ($output -match 'Ekran 1 \(DISPLAY1\): 2560x1440, 144 Hz, konum 0,0.*ana ekran' -and $output -match '59\.94 Hz, konum -1080,-240, dönüş 90 derece') $output
    Assert 'verify' ((Invoke-Rescue -Action verify -Dir $run) -eq 0)
    Assert 'refuses to overwrite' ((Invoke-Rescue -Action snapshot -Dir $run) -eq 1)
    $bytes = [System.IO.File]::ReadAllBytes("$run/snapshot.meta")
    Assert 'meta starts with format=1, no BOM' ([Text.Encoding]::ASCII.GetString($bytes, 0, 8) -eq 'format=1')
    Assert 'default directory' ((Invoke-Rescue -Action snapshot) -eq 0 -and $output -match 'PerdeonTest.\d{8}-\d{6}')
    Assert 'newest is found' ((Invoke-Rescue -Action verify) -eq 0)
    Assert 'nothing was applied' ((Get-Counter 'applies') -eq 0)
}

Test-Scenario 'no snapshot anywhere' {
    $env:LOCALAPPDATA = Join-Path $work 'empty'
    Assert 'restore fails' ((Invoke-Rescue -Action restore) -eq 1)
    Assert 'points to emergency' ($output -match 'emergency')
}

Test-Scenario 'selftest' {
    Assert 'passes' ((Invoke-Rescue -Action selftest) -eq 0)
    Assert 'changes nothing' ((Get-Counter 'applies') -eq 0)
    Assert 'no step failed' ($output -match 'GEÇTİ' -and $output -notmatch 'KALDI')
}

Test-Scenario 'mirrored by the test' {
    fakeccd topology 2
    Assert 'verify differs' ((Invoke-Rescue -Action verify -Dir $run) -eq 4)
    Assert 'reports mirroring' ($output -match 'FARK .*yansıtma')
    fakeccd clip
    Assert 'restore' ((Invoke-Rescue -Action restore -Dir $run) -eq 0) $output
    Assert-Restored
    Assert 'Windows remembers extend again' ((Get-Counter 'recent') -eq 4)
    Assert 'pointer released' ((Get-Counter 'clipped') -eq 0)
    $applies = Get-Counter 'applies'
    Assert 'second restore' ((Invoke-Rescue -Action restore -Dir $run) -eq 0)
    Assert 'second restore does not flicker' ((Get-Counter 'applies') -eq $applies)
}

Test-Scenario 'layout is right but Windows remembers mirroring' {
    fakeccd topology 2
    fakeccd active-from 4
    Assert 'verify passes' ((Invoke-Rescue -Action verify -Dir $run) -eq 0)
    Assert 'verify warns' ($output -match 'UYARI .*kayıtta genişlet, şimdi çoğalt') $output
    Assert 'restore' ((Invoke-Rescue -Action restore -Dir $run) -eq 0)
    Assert 'topology reset' ((Get-Counter 'recent') -eq 4)
}

Test-Scenario 'mirrored across two adapters' -SecondAdapter 1 {
    fakeccd topology 2
    Assert 'verify differs' ((Invoke-Rescue -Action verify -Dir $run) -eq 4)
    Assert 'reports mirroring' ($output -match 'FARK .*yansıtma')
    Assert 'restore' ((Invoke-Rescue -Action restore -Dir $run) -eq 0)
    Assert-Restored
}

Test-Scenario 'single field changes' {
    $cases = @(
        @('move 1 -1080 0', 'konum'), @('size 0 1920 1080', 'çözünürlük'), @('rate 1 60000 1000', 'yenileme'))
    foreach ($case in $cases) {
        Invoke-Expression "fakeccd $($case[0])"
        Assert "$($case[1]) is noticed" ((Invoke-Rescue -Action verify -Dir $run) -eq 4 -and $output -match "FARK .*: $($case[1]) ")
        Assert "$($case[1]) is restored" ((Invoke-Rescue -Action restore -Dir $run) -eq 0)
        Assert-Method 'supplied-virtual'
        Assert-Restored
    }
    fakeccd rate 1 59940 1000
    Assert 'rounding of 59.94 Hz is not a difference' ((Invoke-Rescue -Action verify -Dir $run) -eq 0)
}

Test-Scenario 'driver without virtual mode support' {
    fakeccd fail $plainDriver
    Remove-Item $run -Recurse
    Assert 'snapshot knows the resolution' ((Invoke-Rescue -Action snapshot -Dir $run) -eq 0 -and $output -match 'Ekran 1 \(DISPLAY1\): 2560x1440, 144 Hz') $output
    Assert 'selftest passes' ((Invoke-Rescue -Action selftest) -eq 0) $output
    fakeccd size 0 800 600
    Assert 'a changed resolution is noticed' ((Invoke-Rescue -Action verify -Dir $run) -eq 4 -and $output -match 'FARK .*: çözünürlük ') $output
    Assert 'restore' ((Invoke-Rescue -Action restore -Dir $run) -eq 0) $output
    Assert-Method 'supplied-virtual'
    Assert-Restored
}

Test-Scenario 'an unreadable resolution is never reported as unchanged' {
    fakeccd fail $noSourceMode
    Assert 'verify fails' ((Invoke-Rescue -Action verify -Dir $run) -notin 0, 4) $output
    Remove-Item $run -Recurse
    Assert 'no snapshot is taken' ((Invoke-Rescue -Action snapshot -Dir $run) -eq 1 -and -not (Test-Path "$run/snapshot.meta")) $output
    Assert 'selftest fails' ((Invoke-Rescue -Action selftest) -eq 1) $output
}

Test-Scenario 'reboot changed the adapter ids' -SecondAdapter 1 {
    fakeccd reboot
    fakeccd size 0 1280 720
    Assert 'restore' ((Invoke-Rescue -Action restore -Dir $run) -eq 0) $output
    Assert-Method 'supplied-virtual'
    Assert-Restored
}

Test-Scenario 'a monitor was unplugged' {
    fakeccd active-from 1
    fakeccd size 0 1280 720
    fakeccd available 1 0
    Assert 'restore reports the difference' ((Invoke-Rescue -Action restore -Dir $run) -eq 1)
    Assert 'names the missing monitor' ($output -match 'FARK .*durum kayıtta açık, şimdi kapalı')
    Assert-Method 'supplied-virtual'
    Assert 'remaining monitor is right' ((Get-Layout) -match '^\[0 0,0 2560x1440 144000/1000 r1\]$')
}

Test-Scenario 'one of two mirrored monitors was unplugged' {
    fakeccd topology 2
    Remove-Item $run -Recurse
    $null = Invoke-Rescue -Action snapshot -Dir $run
    fakeccd active-from 1
    fakeccd available 1 0
    Assert 'restore reports the difference' ((Invoke-Rescue -Action restore -Dir $run) -eq 1)
    Assert-Method 'supplied-virtual'
}

Test-Scenario 'the driver wants adjustments' {
    fakeccd size 0 1280 720
    fakeccd fail $failStrict
    Assert 'restore' ((Invoke-Rescue -Action restore -Dir $run) -eq 0)
    Assert-Method 'supplied-virtual'
    Assert-Restored
}

Test-Scenario 'fallbacks in order' {
    foreach ($case in @(
            @($failVirtual, 'supplied-legacy'),
            @($failSupplied, 'database-current'),
            @(($failSupplied + $failCurrent), 'extend'),
            @(($failSupplied + $failCurrent + $failExtend), 'displayswitch'))) {
        fakeccd init 0
        fakeccd size 0 1280 720
        if ($case[1] -eq 'displayswitch') { Install-Tool 'DisplaySwitch.exe' 'fakeccd fail 0; exec fakeccd topology 4' }
        fakeccd fail $case[0]
        Assert "$($case[1]): restore" ((Invoke-Rescue -Action restore -Dir $run) -eq 0)
        Assert-Method $case[1]
        Assert-Restored
    }
}

Test-Scenario 'nothing works' {
    fakeccd size 0 1280 720
    fakeccd fail ($failSupplied + $failCurrent + $failExtend)
    Install-Tool 'DisplaySwitch.exe' 'exit 0'
    fakeccd active-from 2
    Assert 'restore fails' ((Invoke-Rescue -Action restore -Dir $run) -eq 1)
    Assert 'gives a manual way out' ($output -match "Windows tuşu \+ P")
    Assert 'emergency fails' ((Invoke-Rescue -Action emergency -Dir $run) -eq 1)
}

Test-Scenario 'watch: parent dies' {
    Copy-Item /bin/sleep "$work/perdeon"
    $daemon = Start-Orphan "$work/perdeon 600"
    Set-Content "$run/daemon.pid" $daemon
    $parent = Start-Orphan 'sleep 600'
    $null = Start-Watch $run "-ParentPid $parent -TimeoutSec 600"
    fakeccd topology 2
    fakeccd clip
    Start-Sleep -Seconds 2
    Assert 'waits while the parent lives' (-not (Test-Path "$run/rescued"))
    kill -KILL $parent
    Assert 'exit code' ((Get-WatchExit $run) -eq 0)
    Assert 'rescued file' ((Read-Rescued $run) -match '^reason=parent-exited outcome=restored .*daemon=stopped verify=0 ') (Read-Rescued $run)
    Assert 'daemon stopped' (-not (Test-Running $daemon))
    Assert 'pointer released' ((Get-Counter 'clipped') -eq 0)
    Assert-Restored
}

Test-Scenario 'watch: daemon ignores the polite request' {
    Install-Tool 'taskkill.exe' 'echo "ERROR: could not be terminated" >&2; exit 1'
    Copy-Item /bin/sleep "$work/perdeon" -Force
    $daemon = Start-Orphan "$work/perdeon 600"
    Set-Content "$run/daemon.pid" $daemon
    $null = Start-Watch $run '-TimeoutSec 1'
    Assert 'exit code' ((Get-WatchExit $run) -eq 0)
    Assert 'rescued file' ((Read-Rescued $run) -match '^reason=timeout outcome=already-ok .*daemon=killed ') (Read-Rescued $run)
    Assert 'daemon killed' (-not (Test-Running $daemon))
}

Test-Scenario 'watch: daemon.pid was recycled' {
    $stranger = Start-Orphan 'sleep 600'
    Set-Content "$run/daemon.pid" $stranger
    $null = Start-Watch $run '-TimeoutSec 1'
    fakeccd topology 2
    Assert 'exit code' ((Get-WatchExit $run) -eq 0)
    Assert 'stranger survives' (Test-Running $stranger)
    kill -KILL $stranger
    Copy-Item /bin/sleep "$work/perdeon" -Force
    $later = Start-Orphan "$work/perdeon 600"
    (Get-Item "$run/daemon.pid").LastWriteTime = [DateTime]::Now.AddMinutes(-5)
    Set-Content "$run/daemon.pid" $later
    (Get-Item "$run/daemon.pid").LastWriteTime = [DateTime]::Now.AddMinutes(-5)
    $null = Invoke-Rescue -Action emergency -Dir $run
    Assert 'a younger perdeon survives' (Test-Running $later)
    Assert 'and is mentioned' ($output -match "Perdeon hâlâ çalışıyor \(PID $later\)")
    kill -KILL $later
}

Test-Scenario 'an unreadable daemon.pid never blocks the rescue' {
    $null = New-Item -ItemType Directory "$run/daemon.pid"
    $null = Start-Watch $run '-TimeoutSec 1'
    fakeccd topology 2
    Assert 'watch exit code' ((Get-WatchExit $run) -eq 0)
    Assert-Restored
    fakeccd topology 2
    $env:LOCALAPPDATA = ''
    Assert 'emergency without a profile directory' ((Invoke-Rescue -Action emergency) -eq 0)
    Assert-Restored 'extended again'
}

Test-Scenario 'watch: done marker' {
    $parent = Start-Orphan 'sleep 600'
    $null = Start-Watch $run "-ParentPid $parent"
    fakeccd topology 2
    Set-Content "$run/done" ''
    kill -KILL $parent
    Assert 'exit code' ((Get-WatchExit $run) -eq 0)
    Assert 'did not act' (-not (Test-Path "$run/rescued") -and (Get-Counter 'applies') -eq 1)
}

Test-Scenario 'watch: parent was dead from the start' {
    $parent = Start-Orphan 'true'
    $null = Start-Watch $run "-ParentPid $parent"
    Assert 'exit code' ((Get-WatchExit $run) -eq 0)
    Assert 'acted' ((Read-Rescued $run) -match '^reason=parent-exited outcome=already-ok')
}

Test-Scenario 'watch: screen is locked when the time is up' {
    $null = Start-Watch $run '-TimeoutSec 1'
    fakeccd topology 2
    fakeccd fail $failAccess
    Start-Sleep -Seconds 18
    Assert 'keeps waiting' (-not (Test-Path "$run/rescued"))
    fakeccd fail 0
    Assert 'exit code' ((Get-WatchExit $run) -eq 0)
    Assert-Restored
}

Test-Scenario 'watch: snapshot is missing' {
    Remove-Item "$run/snapshot.meta"
    Assert 'fails' ((Invoke-Rescue -Action watch -Dir $run -TimeoutSec 1) -eq 1)
    Assert 'never arms' (-not (Test-Path "$run/watch.ready"))
}

Test-Scenario 'emergency' {
    fakeccd topology 2
    fakeccd clip
    Copy-Item /bin/sleep "$work/perdeon" -Force
    $daemon = Start-Orphan "$work/perdeon 600"
    Set-Content "$run/daemon.pid" $daemon
    Assert 'exit code' ((Invoke-Rescue -Action emergency) -eq 0) $output
    Assert 'daemon found without -Dir and stopped' (-not (Test-Running $daemon))
    Assert 'pointer released' ((Get-Counter 'clipped') -eq 0)
    Assert-Restored 'extended again'
}

Test-Scenario 'emergency: extend is refused' {
    fakeccd topology 2
    fakeccd fail $failExtend
    Install-Tool 'DisplaySwitch.exe' 'fakeccd fail 0; exec fakeccd topology 4'
    Assert 'exit code' ((Invoke-Rescue -Action emergency) -eq 0) $output
    Assert-Restored 'extended again'
}

Test-Scenario 'emergency: one monitor' {
    fakeccd active-from 1
    fakeccd available 1 0
    Assert 'exit code' ((Invoke-Rescue -Action emergency) -eq 0) $output
    Assert 'left alone' ((Get-Counter 'applies') -eq 0)
}

Test-Scenario 'no access to the session' {
    fakeccd fail $failAccess
    foreach ($action in 'snapshot', 'restore', 'verify', 'selftest') {
        Assert "$action is unsupported" ((Invoke-Rescue -Action $action -Dir $run) -eq 3)
    }
    Assert 'explains remote desktop' ($output -match 'Uzak Masaüstü')
}

Test-Scenario 'constrained language mode' {
    fakeccd topology 2
    Copy-Item /bin/sleep "$work/perdeon" -Force
    $daemon = Start-Orphan "$work/perdeon 600"
    Set-Content "$run/daemon.pid" $daemon
    foreach ($case in @(@('snapshot', 3), @('watch', 3), @('emergency', 0))) {
        $command = "`$ExecutionContext.SessionState.LanguageMode = 'ConstrainedLanguage'; & '$rescue' -Action $($case[0]) -Dir '$run' -TimeoutSec 5; exit `$LASTEXITCODE"
        $script:output = (& pwsh -NoProfile -Command $command 2>&1 | Out-String)
        Assert "$($case[0])" ($LASTEXITCODE -eq $case[1]) "exit=$LASTEXITCODE"
        if ($case[0] -eq 'snapshot') { Assert 'explains the restriction' ($output -match 'kısıtlı modda') }
    }
    Assert 'daemon stopped' (-not (Test-Running $daemon))
    Assert-Restored 'extended again'
}

Test-Scenario 'native library is missing' {
    $env:LD_LIBRARY_PATH = ''
    try {
        Assert 'verify is unsupported' ((Invoke-Rescue -Action verify -Dir $run) -eq 3)
        fakeccd topology 2
        Assert 'emergency falls back to DisplaySwitch' ((Invoke-Rescue -Action emergency) -eq 0) $output
        Assert-Restored 'extended again'
    } finally { $env:LD_LIBRARY_PATH = '/sim/native' }
}

Test-Scenario 'Turkish culture' {
    $command = "[cultureinfo]::CurrentCulture = 'tr-TR'; [cultureinfo]::CurrentUICulture = 'tr-TR'; & '$rescue' -Action VERIFY -Dir '$run'; exit `$LASTEXITCODE"
    $script:output = (& pwsh -NoProfile -Command $command 2>&1 | Out-String)
    Assert 'verify matches a snapshot from another culture' ($LASTEXITCODE -eq 0) "exit=$LASTEXITCODE"
    fakeccd rate 1 60000 1000
    $script:output = (& pwsh -NoProfile -Command $command 2>&1 | Out-String)
    Assert 'notices 60 instead of 59.94 Hz' ($LASTEXITCODE -eq 4 -and $output -match '59\.94 Hz') "exit=$LASTEXITCODE"
}

Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "$($script:checks) checks, $($script:failures) failed (simulated CCD, not real Windows)"
if ($script:failures -gt 0) { exit 1 }
