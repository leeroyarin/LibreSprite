# SPDX-License-Identifier: GPL-2.0-only

[CmdletBinding()]
param([Parameter(Mandatory)][string]$PackageDir)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$extension = if ($IsWindows) { 'exe' } elseif ($IsMacOS) { 'zip' } else { 'deb' }
$packages = @(Get-ChildItem -LiteralPath $PackageDir -Filter "Pixelee-Studio-*.$extension" -File)
if ($packages.Count -ne 1) { throw 'Expected one native package in PackageDir.' }
$package = $packages[0].FullName
$checksum = (Get-Content -Raw "$package.sha256").Trim().Split(' ')[0]
if ((Get-FileHash -LiteralPath $package).Hash -ne $checksum) { throw 'Package checksum mismatch.' }
$id = 'io.github.leeroyarin.pixeleestudio'

function Run([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE" }
}

if ($IsWindows) {
    $reg = "HKCU:/Software/Classes/$id.Sprite"
    $uninstallKey = "HKCU:/Software/Microsoft/Windows/CurrentVersion/Uninstall/$($id)_is1"
    if ((Test-Path $reg) -or (Test-Path $uninstallKey)) { throw 'An existing Pixelee Studio installation was found.' }
} elseif ($IsLinux) {
    if ((& dpkg-query -W -f='${db:Status-Status}' pixelee-studio 2>$null) -eq 'installed') {
        throw 'An existing Pixelee Studio installation was found.'
    }
    $elevate = (Run id @('-u')) -ne '0'
}
$scratch = Join-Path ([IO.Path]::GetTempPath()) "pixelee-package-test-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $scratch | Out-Null
$installedDeb = $false
try {
    if ($IsWindows) {
        $install = Join-Path $scratch 'Pixelee Studio'
        $setup = Start-Process -FilePath $package -ArgumentList @('/VERYSILENT',
            '/SUPPRESSMSGBOXES', '/NORESTART', "/DIR=""$install""") -Wait -PassThru
        if ($setup.ExitCode) { throw "Installer exited with code $($setup.ExitCode)." }
        $exe = Join-Path $install 'pixelee-studio.exe'
        $notices = Join-Path $install 'licenses'
        $font = Join-Path $install 'data/fonts/OFL.txt'
        $command = (Get-Item -LiteralPath "$reg/shell/open/command").GetValue('')
        if ($command -cne ('"{0}" "%1"' -f $exe)) { throw 'Incorrect Windows shell command.' }
        foreach ($ext in '.ase', '.aseprite') {
            $values = (Get-Item -LiteralPath "HKCU:/Software/Classes/$ext/OpenWithProgids").GetValueNames()
            if ("$id.Sprite" -notin $values) { throw "Missing Open With registration for $ext." }
        }
    } elseif ($IsMacOS) {
        $install = Join-Path $scratch 'Pixelee Studio.app'
        Run ditto @('-x', '-k', $package, $scratch)
        Run codesign @('--verify', '--strict', $install)
        $exe = Join-Path $install 'Contents/MacOS/pixelee-studio'
        $notices = Join-Path $install 'Contents/Resources/licenses'
        $font = Join-Path $install 'Contents/Resources/data/fonts/OFL.txt'
        $plist = Join-Path $install 'Contents/Info.plist'
        if ((Run plutil @('-extract', 'CFBundleIdentifier', 'raw', $plist)) -cne $id) {
            throw 'Incorrect macOS bundle identifier.'
        }
        $types = Run plutil @('-extract', 'UTImportedTypeDeclarations', 'json', '-o', '-', $plist) | ConvertFrom-Json
        $extensions = @($types[0].UTTypeTagSpecification.'public.filename-extension')
        if ('ase' -notin $extensions -or 'aseprite' -notin $extensions) {
            throw 'Missing macOS sprite document type.'
        }
    } elseif ($IsLinux) {
        $argsForInstall = @('install', '-y', '--no-install-recommends', $package)
        if ($elevate) { Run sudo (@('apt-get') + $argsForInstall) } else { Run apt-get $argsForInstall }
        $installedDeb = $true
        $exe = '/usr/bin/pixelee-studio'
        $notices = '/usr/share/doc/pixelee-studio'
        $font = '/usr/share/pixelee-studio/data/fonts/OFL.txt'
        $desktop = "/usr/share/applications/$id.desktop"
        Run desktop-file-validate @($desktop)
        if (!(Select-String -Quiet -LiteralPath $desktop -SimpleMatch 'MimeType=image/x-aseprite;')) {
            throw 'Missing Linux sprite file association.'
        }
    } else {
        throw 'Unsupported package host.'
    }

    $fontFile = Join-Path (Split-Path -Parent $font) 'font.ttf'
    foreach ($file in @($font, $fontFile, (Join-Path $notices 'LICENSE.txt'), (Join-Path $notices 'CONTRIBUTORS.md'),
            (Join-Path $notices 'build-profile.txt'), (Join-Path $notices 'dependency-audit.txt'))) {
        if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing installed payload: $file" }
    }
    $version = Run $exe @('--version')
    if ($version -cnotmatch '^Pixelee Studio \d+\.\d+\.\d+$') { throw "Unexpected version: $version" }
    $png = Join-Path $scratch 'smoke.png'
    Run $exe @('--batch', (Join-Path $root 'data/splash.ase'), '--save-as', $png)
    if (!(Test-Path -LiteralPath $png -PathType Leaf) -or (Get-Item -LiteralPath $png).Length -le 8) {
        throw 'The installed executable did not produce a PNG.'
    }
    $profile = Get-Content -LiteralPath (Join-Path $notices 'build-profile.txt')
    $script = Join-Path $scratch 'profile-smoke.js'
    'if (!app.activeSprite) throw new Error("The batch sprite is missing");' | Set-Content -LiteralPath $script
    if ('Features: desktop,scripting' -in $profile) {
        Run $exe @('--batch', (Join-Path $root 'data/splash.ase'), '--script', $script)
        # The bundled formats register at startup through app_boot.
        $bundled = Join-Path (Split-Path -Parent (Split-Path -Parent $font)) 'scripts/formats/ppm.js'
        if (!(Test-Path -LiteralPath $bundled -PathType Leaf)) { throw "Missing installed payload: $bundled" }
        $ppm = Join-Path $scratch 'smoke.ppm'
        Run $exe @('--batch', (Join-Path $root 'data/splash.ase'), '--save-as', $ppm)
        if (!(Test-Path -LiteralPath $ppm -PathType Leaf) -or [IO.File]::ReadAllBytes($ppm)[0] -ne [byte][char]'P') {
            throw 'The installed executable did not save through the bundled ppm.js format.'
        }
    } elseif ('Features: desktop' -in $profile) {
        & $exe --batch (Join-Path $root 'data/splash.ase') --script $script 2>$null
        if ($LASTEXITCODE -eq 0) { throw 'The desktop-only profile unexpectedly ran a script.' }
    } else {
        throw 'Unrecognized installed build profile.'
    }
    "Installed package verified: $version"
} finally {
    if ($IsWindows) {
        $uninstall = Join-Path $install 'unins000.exe'
        if (Test-Path -LiteralPath $uninstall) {
            $result = Start-Process $uninstall -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') -Wait -PassThru
            if ($result.ExitCode -or (Test-Path $reg) -or (Test-Path $uninstallKey)) {
                throw 'Installer cleanup did not complete.'
            }
        }
    } elseif ($installedDeb) {
        if ($elevate) { Run sudo @('dpkg', '-r', 'pixelee-studio') } else { Run dpkg @('-r', 'pixelee-studio') }
    }
}
