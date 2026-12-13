param(
    [Parameter(Mandatory)][string]$Sdk,
    [Parameter(Mandatory)][string]$Gradle,
    [ValidateSet('arm64-v8a', 'x86_64')][string]$Abi = 'arm64-v8a',
    [string]$NdkVersion = '28.2.13676358',
    [string]$TargetDir
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$sdkPath = (Resolve-Path -LiteralPath $Sdk).Path
$ndk = Join-Path $sdkPath "ndk/$NdkVersion/toolchains/llvm/prebuilt/windows-x86_64/bin"
$clang = Join-Path $ndk 'clang.exe'
if (!(Test-Path -LiteralPath $clang -PathType Leaf)) { throw "NDK $NdkVersion clang was not found in $sdkPath" }

$target = if ($Abi -eq 'arm64-v8a') { 'aarch64-linux-android' } else { 'x86_64-linux-android' }
$linker = "CARGO_TARGET_$($target.Replace('-', '_').ToUpperInvariant())_LINKER"
$linkFlags = "CARGO_TARGET_$($target.Replace('-', '_').ToUpperInvariant())_RUSTFLAGS"
$artifactRoot = if ($TargetDir) { [IO.Path]::GetFullPath($TargetDir) } else { Join-Path $repo 'target' }
$android = Join-Path $PSScriptRoot 'android'
$nativeDir = Join-Path $android "app/build/rustJniLibs/$Abi"
$previousSdk = $env:ANDROID_HOME
$previousLinker = [Environment]::GetEnvironmentVariable($linker)
$previousFlags = [Environment]::GetEnvironmentVariable($linkFlags)

Push-Location $repo
try {
    $env:ANDROID_HOME = $sdkPath
    [Environment]::SetEnvironmentVariable($linker, $clang)
    [Environment]::SetEnvironmentVariable($linkFlags, "$previousFlags -C link-arg=--target=$($target)23".Trim())
    cargo build --locked -p pixelee-android --target $target --target-dir $artifactRoot
    if ($LASTEXITCODE) { throw "Rust Android build failed with exit code $LASTEXITCODE" }
    New-Item -ItemType Directory -Force -Path $nativeDir | Out-Null
    Copy-Item -LiteralPath (Join-Path $artifactRoot "$target/debug/libpixelee_android.so") -Destination $nativeDir -Force
    & $Gradle -p $android --no-daemon "-PpixeleeNdkVersion=$NdkVersion" assembleDebug
    if ($LASTEXITCODE) { throw "APK assembly failed with exit code $LASTEXITCODE" }
    Get-Item -LiteralPath (Join-Path $android 'app/build/outputs/apk/debug/app-debug.apk')
} finally {
    Pop-Location
    $env:ANDROID_HOME = $previousSdk
    [Environment]::SetEnvironmentVariable($linker, $previousLinker)
    [Environment]::SetEnvironmentVariable($linkFlags, $previousFlags)
}
