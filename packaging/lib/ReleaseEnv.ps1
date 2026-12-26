# Shared environment for distributable Windows builds. Dot-source it; a developer's plain
# `cargo build` never uses it.
#
#   . packaging\lib\ReleaseEnv.ps1
#   $BinDir = Build-PerdeonRelease $RepoRoot @("perdeon", "perdeonw")

$PerdeonWindowsTarget = "x86_64-pc-windows-msvc"

# rustc embeds the absolute source path of every panic location, which would publish the build
# machine's user name and directory layout inside each binary. Paths are remapped to neutral roots.
# (rustc already reduces the PDB path in the PE header to its file name.)
function Get-PerdeonReleaseFlags([string]$RepoRoot, [string]$TargetDir) {
    $CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
    $Sysroot = (& rustc --print sysroot)
    if ($LASTEXITCODE -ne 0) { throw "rustc --print sysroot failed" }

    # rustc applies the LAST matching prefix, so the list runs from general to specific.
    $Flags = @(
        "--remap-path-prefix=$($env:USERPROFILE)=/build",
        "--remap-path-prefix=$RepoRoot=/perdeon",
        "--remap-path-prefix=$TargetDir=/perdeon/target",
        "--remap-path-prefix=$Sysroot=/rust",
        "--remap-path-prefix=$CargoHome=/cargo",
        # A clean Windows has no VCRUNTIME140.dll; linking the C runtime statically removes the need
        # for the Visual C++ redistributable.
        "-Ctarget-feature=+crt-static"
    )
    if ($env:RUSTFLAGS) { $Flags += $env:RUSTFLAGS -split "\s+" | Where-Object { $_ } }
    return $Flags
}

# Builds the named programs and returns the directory that holds them.
function Build-PerdeonRelease([string]$RepoRoot, [string[]]$Programs) {
    $TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot "target" }
    $BinDir = Join-Path $TargetDir "$PerdeonWindowsTarget\release"

    # CARGO_ENCODED_RUSTFLAGS replaces RUSTFLAGS and every rustflags key in cargo config files; its
    # separator keeps paths with spaces intact.
    $Previous = $env:CARGO_ENCODED_RUSTFLAGS
    $env:CARGO_ENCODED_RUSTFLAGS = (Get-PerdeonReleaseFlags $RepoRoot $TargetDir) -join [char]0x1f
    try {
        $Arguments = @("build", "--release", "--locked", "--workspace", "--target", $PerdeonWindowsTarget)
        foreach ($Program in $Programs) { $Arguments += @("--bin", $Program) }
        & cargo $Arguments | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $Previous
    }

    foreach ($Program in $Programs) {
        & python (Join-Path $RepoRoot "packaging\windows\check-pe.py") (Join-Path $BinDir "$Program.exe") | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "$Program.exe failed the executable check" }
    }
    return $BinDir
}
