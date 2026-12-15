# SPDX-License-Identifier: GPL-2.0-only

[CmdletBinding()]
param(
    [string]$Target,
    [ValidateSet('desktop', 'desktop,scripting')]
    [string]$Features = 'desktop',
    [switch]$AuditOnly
)

$ErrorActionPreference = 'Stop'

if (-not $Target) {
    $hostVersion = rustc -vV
    if ($LASTEXITCODE -ne 0) {
        throw 'Could not identify the native Rust target.'
    }
    $Target = ($hostVersion | Select-String '^host: (.+)$').Matches.Groups[1].Value
    if (-not $Target) {
        throw 'Rust did not report a native target.'
    }
}

$releaseArgs = @('--locked', '--package', 'pixelee-studio', '--target', $Target, '--no-default-features', '--features', $Features)

$script:PermittedAtoms = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
foreach ($atom in @('MIT', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', 'GPL-2.0-only', 'Unicode-3.0', 'BSL-1.0')) {
    [void]$script:PermittedAtoms.Add($atom)
}

function Test-SpdxExpression([string]$Declaration) {
    if ([string]::IsNullOrWhiteSpace($Declaration)) {
        return $false
    }
    $normalized = $Declaration.Trim()
    if ($normalized -ceq 'MIT/Apache-2.0') {
        $normalized = 'MIT OR Apache-2.0'
    }

    $tokens = [System.Collections.Generic.List[string]]::new()
    $matches = [regex]::Matches($normalized, '\(|\)|[^\s()]+')
    foreach ($m in $matches) {
        $tokens.Add($m.Value)
    }
    if ($tokens.Count -eq 0) {
        return $false
    }

    $state = [pscustomobject]@{ Index = 0; Tokens = $tokens; Valid = $true }

    function Parse-Or($st) {
        $val = Parse-And $st
        while ($st.Valid -and $st.Index -lt $st.Tokens.Count -and $st.Tokens[$st.Index] -ceq 'OR') {
            $st.Index++
            $rhs = Parse-And $st
            $val = $val -or $rhs
        }
        return $val
    }

    function Parse-And($st) {
        $val = Parse-Primary $st
        while ($st.Valid -and $st.Index -lt $st.Tokens.Count -and $st.Tokens[$st.Index] -ceq 'AND') {
            $st.Index++
            $rhs = Parse-Primary $st
            $val = $val -and $rhs
        }
        return $val
    }

    function Parse-Primary($st) {
        if (-not $st.Valid -or $st.Index -ge $st.Tokens.Count) {
            $st.Valid = $false
            return $false
        }
        $tok = $st.Tokens[$st.Index]
        if ($tok -ceq '(') {
            $st.Index++
            $val = Parse-Or $st
            if (-not $st.Valid -or $st.Index -ge $st.Tokens.Count -or $st.Tokens[$st.Index] -cne ')') {
                $st.Valid = $false
                return $false
            }
            $st.Index++
            return $val
        }
        if ($tok -ceq ')' -or $tok -ceq 'AND' -or $tok -ceq 'OR' -or $tok -ceq 'WITH') {
            $st.Valid = $false
            return $false
        }
        $st.Index++
        if ($st.Index -lt $st.Tokens.Count -and $st.Tokens[$st.Index] -ceq 'WITH') {
            # Reject unapproved license exceptions in the desktop release gate.
            $st.Index += 2
            if ($st.Index -gt $st.Tokens.Count) {
                $st.Valid = $false
            }
            return $false
        }
        return $script:PermittedAtoms.Contains($tok)
    }

    $result = Parse-Or $state
    return ($state.Valid -and $state.Index -eq $state.Tokens.Count -and $result)
}

function Get-LicenseRows([string]$Edges) {
    $rows = cargo tree @releaseArgs --edges $Edges --prefix none --format '{p}|{l}' --color never
    if ($LASTEXITCODE -ne 0 -or -not $rows) {
        throw "Could not resolve the $Edges dependency graph for $Target ($Features)."
    }
    $rows -replace ' \(\*\)$', '' | Sort-Object -Unique
}

function Confirm-LicenseRows([string[]]$Rows, [string]$Kind) {
    $rejected = foreach ($row in $Rows) {
        $package, $declaration = $row -split '\|', 2
        if (-not $package -or -not (Test-SpdxExpression $declaration)) {
            $row
        }
    }
    if ($rejected) {
        throw "$Kind package license requires review for $Target ($Features): $($rejected -join ', ')"
    }
}

$runtime = @(Get-LicenseRows 'normal,no-proc-macro')
$all = @(Get-LicenseRows 'normal,build')
$buildOnly = @($all | Where-Object { $_ -notin $runtime })
Confirm-LicenseRows $runtime 'Runtime'
Confirm-LicenseRows $buildOnly 'Build only'

"Pixelee Studio desktop profile ($Features) for $Target ($($runtime.Count) runtime, $($buildOnly.Count) build-only packages)"
'Runtime dependencies'
$runtime
'Build-only dependencies'
$buildOnly

if (-not $AuditOnly) {
    cargo build @releaseArgs --release --bin pixelee-studio
    if ($LASTEXITCODE -ne 0) {
        throw "Could not build the audited desktop profile for $Target."
    }
    if ($Features -eq 'desktop,scripting') {
        # The bundled scripts sit beside the binary, where the Scripts menu
        # and the app_boot formats look for them.
        $root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
        $targetDir = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }
        $data = Join-Path $targetDir "$Target/release/data"
        $scripts = Join-Path $data 'scripts'
        if (Test-Path -LiteralPath $scripts) { Remove-Item -LiteralPath $scripts -Recurse -Force }
        New-Item -ItemType Directory -Force -Path $data | Out-Null
        Copy-Item -LiteralPath (Join-Path $root 'data/scripts') -Destination $data -Recurse
    }
}
