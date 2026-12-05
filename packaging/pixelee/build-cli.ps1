# SPDX-License-Identifier: GPL-2.0-only

[CmdletBinding()]
param(
    [string]$Target,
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

# Keep audit and build on the same headless profile. Cargo.lock also contains
# the optional development graphs, so a lockfile search is insufficient.
$releaseArgs = @('--locked', '--package', 'pixelee-studio', '--target', $Target, '--no-default-features')

function Get-LicenseRows([string]$Edges) {
    $rows = cargo tree @releaseArgs --edges $Edges --prefix none --format '{p}|{l}' --color never
    if ($LASTEXITCODE -ne 0 -or -not $rows) {
        throw "Could not resolve the $Edges dependency graph for $Target."
    }
    $rows -replace ' \(\*\)$', '' | Sort-Object -Unique
}

function Confirm-LicenseRows([string[]]$Rows, [string]$Kind) {
    $rejected = foreach ($row in $Rows) {
        $package, $declaration = $row -split '\|', 2
        if ($Kind -eq 'Build only' -and $package -match '^unicode-ident v' -and
            $declaration -ceq '(MIT OR Apache-2.0) AND Unicode-3.0') {
            # Cargo uses this proc-macro dependency at build time only.
            continue
        }

        if ($declaration -ceq 'MIT/Apache-2.0') {
            $declaration = 'MIT OR Apache-2.0'
        }
        $choices = $declaration -csplit ' OR '
        $permitted = $choices -cmatch '^(MIT|BSD-2-Clause|BSD-3-Clause|ISC|Zlib|GPL-2\.0-only)$'
        if (-not $permitted -or $declaration -cmatch '[()]|\bAND\b') {
            $row
        }
    }
    if ($rejected) {
        throw "$Kind package license requires review for $($Target): $($rejected -join ', ')"
    }
}

$runtime = @(Get-LicenseRows 'normal,no-proc-macro')
$all = @(Get-LicenseRows 'normal,build')
$buildOnly = @($all | Where-Object { $_ -notin $runtime })
Confirm-LicenseRows $runtime 'Runtime'
Confirm-LicenseRows $buildOnly 'Build only'

"Pixelee Studio CLI release profile for $Target ($($runtime.Count) runtime, $($buildOnly.Count) build-only packages)"
'Runtime dependencies'
$runtime
'Build-only dependencies'
$buildOnly

if (-not $AuditOnly) {
    cargo build @releaseArgs --release --bin pixelee-studio
    if ($LASTEXITCODE -ne 0) {
        throw "Could not build the audited CLI profile for $Target."
    }
}
