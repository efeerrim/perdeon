#Requires -Version 7.2
<#
.SYNOPSIS
    Static checks for the Windows rescue scripts. Runs in the container (run-in-container.sh).
.DESCRIPTION
    Encoding, parser, PSScriptAnalyzer including the Windows PowerShell 5.1 compatibility rules,
    and the embedded C# compiled as C# 5 against the .NET Framework 4.6.2 reference assemblies.
#>
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$failures = 0

function Write-Result([string]$Name, $Problems) {
    $list = @($Problems)
    if ($list.Count -eq 0) { Write-Host "PASS  $Name"; return }
    $script:failures++
    Write-Host "FAIL  $Name"
    foreach ($problem in $list) { Write-Host "      $problem" }
}

# Windows 10 1607 / Server 2016, Windows PowerShell 5.1.
$desktopProfile = 'win-8_x64_10.0.14393.0_5.1.14393.2791_x64_4.0.30319.42000_framework'
$settings = @{
    Severity     = @('Error', 'Warning', 'Information')
    ExcludeRules = @(
        # The tools talk to a person or a CI log and have no pipeline output.
        'PSAvoidUsingWriteHost'
        # Internal helpers; -WhatIf on a rescue path would be a trap.
        'PSUseShouldProcessForStateChangingFunctions'
        'PSUseSingularNouns'
        'PSAvoidUsingPositionalParameters'
        # Reports script parameters that are read inside functions.
        'PSReviewUnusedParameter'
    )
    Rules        = @{
        PSUseCompatibleSyntax   = @{ Enable = $true; TargetVersions = @('5.1', '7.0') }
        PSUseCompatibleCommands = @{ Enable = $true; TargetProfiles = @($desktopProfile) }
        PSUseCompatibleTypes    = @{
            Enable         = $true
            TargetProfiles = @($desktopProfile)
            IgnoreTypes    = @('PerdeonRescue.Ccd', 'PerdeonRescue.Desktop', 'PerdeonRescue.DisplayState', 'PerdeonRescueTest.Display')
        }
    }
}

# Roslyn ships inside PowerShell 7; the first Add-Type call loads it.
Add-Type -TypeDefinition 'public class LoadRoslyn {}'
$references = [Microsoft.CodeAnalysis.MetadataReference[]]@(
    Get-ChildItem /opt/net462/*.dll | ForEach-Object { [Microsoft.CodeAnalysis.MetadataReference]::CreateFromFile($_.FullName) })

foreach ($path in (Join-Path $PSScriptRoot '../../perdeon-rescue.ps1'), (Join-Path $PSScriptRoot 'ci-rescue-test.ps1')) {
    $name = Split-Path -Leaf $path
    $path = (Resolve-Path $path).Path
    $bytes = [System.IO.File]::ReadAllBytes($path)
    $problems = @()
    $hasBom = $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF
    if (-not $hasBom -and @($bytes | Where-Object { $_ -gt 127 }).Count -gt 0) { $problems += 'non-ASCII text needs UTF-8 with BOM' }
    Write-Result "$name encoding" $problems

    $tokens = $null
    $errors = $null
    $ast = [System.Management.Automation.Language.Parser]::ParseFile($path, [ref]$tokens, [ref]$errors)
    Write-Result "$name parser" @($errors | ForEach-Object { "$($_.Extent.StartLineNumber): $($_.Message)" })

    $findings = @(Invoke-ScriptAnalyzer -Path $path -Settings $settings)
    Write-Result "$name PSScriptAnalyzer (5.1 profile)" @($findings | ForEach-Object { "$($_.Line): $($_.RuleName): $($_.Message)" })

    # The embedded C# is a single-quoted here-string assigned to $NativeSource.
    $assignment = $ast.Find({ param($node)
            $node -is [System.Management.Automation.Language.AssignmentStatementAst] -and "$($node.Left)" -eq '$NativeSource' }, $true)
    $options = [Microsoft.CodeAnalysis.CSharp.CSharpParseOptions]::new([Microsoft.CodeAnalysis.CSharp.LanguageVersion]::CSharp5)
    $tree = [Microsoft.CodeAnalysis.CSharp.CSharpSyntaxTree]::ParseText($assignment.Right.Expression.Value, $options)
    $compileOptions = [Microsoft.CodeAnalysis.CSharp.CSharpCompilationOptions]::new([Microsoft.CodeAnalysis.OutputKind]::DynamicallyLinkedLibrary)
    $compilation = [Microsoft.CodeAnalysis.CSharp.CSharpCompilation]::Create('Check', [Microsoft.CodeAnalysis.SyntaxTree[]]@($tree), $references, $compileOptions)
    $result = $compilation.Emit([System.IO.MemoryStream]::new())
    Write-Result "$name embedded C# 5 on .NET Framework 4.6.2" @($result.Diagnostics | Where-Object { [int]$_.Severity -ge 2 } | ForEach-Object { "$_" })
}

if ($failures -gt 0) { exit 1 }
