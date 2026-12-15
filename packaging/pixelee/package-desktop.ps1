# SPDX-License-Identifier: GPL-2.0-only

[CmdletBinding()]
param(
    [ValidateSet('desktop', 'desktop,scripting')]
    [string]$Features = 'desktop',
    [string]$OutputDir = 'target/pixelee-packages',
    [string]$InnoCompiler = 'ISCC.exe'
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$output = [IO.Path]::GetFullPath($OutputDir)
$id = 'io.github.leeroyarin.pixeleestudio'
$stage = Join-Path $output "stage-$([guid]::NewGuid())"

function Invoke-Native([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE" }
}

function Copy-Into([string]$Directory, [string[]]$Files) {
    New-Item -ItemType Directory -Force -Path $Directory | Out-Null
    Copy-Item -LiteralPath $Files -Destination $Directory
}

# Scripting builds ship LibreSprite's bundled scripts, whose app_boot
# formats register at startup.
function Copy-Scripts([string]$Data) {
    if ($Features -ne 'desktop,scripting') { return }
    New-Item -ItemType Directory -Force -Path $Data | Out-Null
    Copy-Item -LiteralPath (Join-Path $root 'data/scripts') -Destination $Data -Recurse
}

function Copy-Notices([string]$Directory, [string[]]$Audit, [string]$Target) {
    Copy-Into $Directory @('LICENSE.txt', 'CONTRIBUTORS.md', 'README.md')
    $Audit | Set-Content -Encoding utf8 (Join-Path $Directory 'dependency-audit.txt')

    $featureArgs = ($Features.Split(',') | ForEach-Object { "pixelee-studio/$_" }) -join ','
    $metadata = Invoke-Native cargo @('metadata', '--locked', '--format-version', '1',
        '--filter-platform', $Target, '--features', $featureArgs) | ConvertFrom-Json
    $packageKeys = @($Audit | ForEach-Object {
        if ($_ -match '^(\S+) v(\S+).*?\|') { "$($Matches[1])@$($Matches[2])" }
    })
    foreach ($package in $metadata.packages) {
        $key = "$($package.name)@$($package.version)"
        if ($key -notin $packageKeys -or $package.name -eq 'pixelee-studio') { continue }
        $source = Split-Path -Parent $package.manifest_path
        $notices = @(Get-ChildItem -LiteralPath $source -File |
            Where-Object { $_.Name -match '^(LICENSE|LICENCE|COPYING|COPYRIGHT|NOTICE)(?:$|[-_.])' } |
            Select-Object -ExpandProperty FullName)
        if ($package.license_file) {
            $notices += Join-Path $source $package.license_file
        }
        if ($package.name -eq 'sdl3-src') {
            $sdlLicense = Join-Path $source 'SDL/LICENSE.txt'
            if (Test-Path -LiteralPath $sdlLicense) { $notices += $sdlLicense }
        }
        $notices = @($notices | Sort-Object -Unique)
        if ($notices.Count) {
            Copy-Into (Join-Path $Directory "dependencies/$key") $notices
        }
    }
}

Push-Location $root
try {
    $targetLine = Invoke-Native rustc @('-vV') | Select-String '^host: (.+)$'
    $target = $targetLine.Matches[0].Groups[1].Value
    if ($IsWindows -and $target -ne 'x86_64-pc-windows-msvc') {
        throw 'The Windows installer requires the native x86_64-pc-windows-msvc target.'
    }
    $targetDir = if ($env:CARGO_TARGET_DIR) { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }
    $audit = @(& (Join-Path $PSScriptRoot 'build-desktop.ps1') -Target $target -Features $Features)
    $name = if ($IsWindows) { 'pixelee-studio.exe' } else { 'pixelee-studio' }
    $binary = Join-Path $targetDir "$target/release/$name"
    $productVersion = Invoke-Native $binary @('--version')
    if ($productVersion -cnotmatch '^Pixelee Studio (\d+\.\d+\.\d+)$') {
        throw "Unexpected release identity: $productVersion"
    }
    $version = $Matches[1]
    $artifact = "Pixelee-Studio-$version-$target-$($Features.Replace(',', '-'))"
    $revision = Invoke-Native git @('rev-parse', 'HEAD')
    $profile = @("Product: $productVersion", "Application ID: $id", "Revision: $revision", "Target: $target", "Features: $Features")
    $fonts = @('data/fonts/font.ttf', 'data/fonts/OFL.txt')

    if ($IsWindows) {
        $payload = Join-Path $stage 'payload'
        Copy-Into $payload @($binary)
        Copy-Into (Join-Path $payload 'data/fonts') $fonts
        Copy-Scripts (Join-Path $payload 'data')
        $notices = Join-Path $payload 'licenses'
        Copy-Notices $notices $audit $target
        $profile | Set-Content -Encoding utf8 (Join-Path $notices 'build-profile.txt')
        Invoke-Native $InnoCompiler @("/DPayloadDir=$payload", "/DVersion=$version",
            "/O$output", "/F$artifact", (Join-Path $PSScriptRoot 'windows/PixeleeStudio.iss'))
        $package = Join-Path $output "$artifact.exe"
    } elseif ($IsMacOS) {
        $app = Join-Path $stage 'Pixelee Studio.app'
        $resources = Join-Path $app 'Contents/Resources'
        Copy-Into (Join-Path $app 'Contents/MacOS') @($binary)
        Invoke-Native chmod @('755', (Join-Path $app 'Contents/MacOS/pixelee-studio'))
        Copy-Into (Join-Path $resources 'data/fonts') $fonts
        Copy-Scripts (Join-Path $resources 'data')
        $notices = Join-Path $resources 'licenses'
        Copy-Notices $notices $audit $target
        $profile | Set-Content -Encoding utf8 (Join-Path $notices 'build-profile.txt')
        (Get-Content -Raw (Join-Path $PSScriptRoot 'macos/Info.plist')).Replace('@VERSION@', $version) |
            Set-Content -Encoding utf8 (Join-Path $app 'Contents/Info.plist')
        Invoke-Native plutil @('-lint', (Join-Path $app 'Contents/Info.plist'))
        Invoke-Native codesign @('--sign', '-', $app)
        Invoke-Native codesign @('--verify', '--strict', $app)
        $package = Join-Path $output "$artifact.zip"
        Invoke-Native ditto @('-c', '-k', '--keepParent', $app, $package)
    } elseif ($IsLinux) {
        $payload = Join-Path $stage 'payload'
        Copy-Into (Join-Path $payload 'usr/bin') @($binary)
        $installedBinary = Join-Path $payload 'usr/bin/pixelee-studio'
        Invoke-Native chmod @('755', $installedBinary)
        $share = Join-Path $payload 'usr/share'
        Copy-Into (Join-Path $share 'pixelee-studio/data/fonts') $fonts
        Copy-Scripts (Join-Path $share 'pixelee-studio/data')
        Copy-Into (Join-Path $share 'applications') @("packaging/pixelee/linux/$id.desktop")
        Copy-Into (Join-Path $share 'metainfo') @("packaging/pixelee/linux/$id.metainfo.xml")
        Copy-Into (Join-Path $share 'icons/hicolor/64x64/apps') @("packaging/pixelee/linux/$id.png")
        Copy-Into (Join-Path $share 'thumbnailers') @('packaging/pixelee/linux/pixelee-studio.thumbnailer')
        Copy-Into (Join-Path $share 'mime/packages') @('desktop/mime/aseprite.xml')
        Rename-Item -LiteralPath (Join-Path $share 'mime/packages/aseprite.xml') -NewName "$id.xml"
        $metadataFiles = @("applications/$id.desktop", "metainfo/$id.metainfo.xml",
            'thumbnailers/pixelee-studio.thumbnailer', "mime/packages/$id.xml")
        foreach ($file in $metadataFiles) {
            $path = Join-Path $share $file
            $text = [IO.File]::ReadAllText($path).Replace([string][char]13 + [char]10, [string][char]10)
            [IO.File]::WriteAllText($path, $text)
        }
        $notices = Join-Path $share 'doc/pixelee-studio'
        Copy-Notices $notices $audit $target
        $profile | Set-Content -Encoding utf8 (Join-Path $notices 'build-profile.txt')
        New-Item -ItemType Directory -Force (Join-Path $stage 'debian'), (Join-Path $payload 'DEBIAN') | Out-Null
        Push-Location $stage
        try {
            @(
                'Source: pixelee-studio'
                'Maintainer: Pixelee Studio contributors <https://github.com/leeroyarin/LibreSprite/issues>'
                ''
                'Package: pixelee-studio'
                'Architecture: any'
                'Description: Pixel art and sprite animation editor'
            ) | Set-Content -Encoding utf8 'debian/control'
            $sharedDeps = Invoke-Native dpkg-shlibdeps @('-O', $installedBinary)
            $sharedDeps = $sharedDeps -replace '^shlibs:Depends=', ''
            if (!$sharedDeps) { throw 'Could not resolve Debian shared-library dependencies.' }
            $architecture = Invoke-Native dpkg @('--print-architecture')
            @(
                'Package: pixelee-studio'
                "Version: $version"
                "Architecture: $architecture"
                'Maintainer: Pixelee Studio contributors <https://github.com/leeroyarin/LibreSprite/issues>'
                "Depends: $sharedDeps, libgl1, libx11-6, libxext6, libxrandr2, libxcursor1, libxfixes3, libxi6, libxkbcommon0"
                'Recommends: zenity'
                'Section: graphics'
                'Priority: optional'
                'Description: Pixel art and sprite animation editor'
            ) | Set-Content -Encoding utf8 (Join-Path $payload 'DEBIAN/control')
            $package = Join-Path $output "$artifact.deb"
            Invoke-Native dpkg-deb @('--root-owner-group', '--build', $payload, $package)
        } finally {
            Pop-Location
        }
    } else {
        throw 'This packager requires a native Windows, macOS, or Debian-family Linux build host.'
    }

    $checksum = (Get-FileHash -Algorithm SHA256 -LiteralPath $package).Hash.ToLowerInvariant()
    "$checksum  $(Split-Path -Leaf $package)" | Set-Content -Encoding utf8 "$package.sha256"
    Get-Item -LiteralPath $package, "$package.sha256"
} finally {
    Pop-Location
}
