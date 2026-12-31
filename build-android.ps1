<#
.SYNOPSIS
    Cross-compile verus-miner as a JNI library for Android (API 21+) and
    optionally build the debug APK.

.DESCRIPTION
    Builds libverus_miner.so for arm64-v8a, armeabi-v7a and x86_64 using
    cargo-ndk, copies them into android/app/src/main/jniLibs and (with -Apk)
    runs Gradle to assemble android/app/build/outputs/apk/debug/app-debug.apk.

    Requirements:
      * Rust targets: aarch64-linux-android, armv7-linux-androideabi,
        x86_64-linux-android (rustup target add ...)
      * cargo-ndk (cargo install cargo-ndk)
      * Android NDK r27d (set ANDROID_NDK_HOME or install into
        %LOCALAPPDATA%\Android\Sdk\ndk\<version>)
      * Android SDK platform 35 + build-tools (for -Apk)

.EXAMPLE
    .\build-android.ps1
    .\build-android.ps1 -Apk
    .\build-android.ps1 -Abi arm64-v8a -Platform 21
#>
param(
    [string[]]$Abi = @("arm64-v8a", "armeabi-v7a", "x86_64"),
    [int]$Platform = 21,
    [switch]$Apk,
    [switch]$Clean
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

$sdkCandidates = @(
    $env:ANDROID_HOME,
    $env:ANDROID_SDK_ROOT,
    (Join-Path $env:LOCALAPPDATA "Android\Sdk")
) | Where-Object { $_ -and (Test-Path $_) }
$sdk = $sdkCandidates | Select-Object -First 1

function Test-Ndk([string]$path) {
    if (-not $path) { return $false }
    return (Test-Path (Join-Path $path "source.properties")) -and
           (Test-Path (Join-Path $path "toolchains\llvm\prebuilt"))
}

$ndkCandidates = @()
if ($env:ANDROID_NDK_HOME) { $ndkCandidates += $env:ANDROID_NDK_HOME }
if ($env:ANDROID_NDK_ROOT) { $ndkCandidates += $env:ANDROID_NDK_ROOT }
if ($sdk -and (Test-Path (Join-Path $sdk "ndk"))) {
    $ndkCandidates += Get-ChildItem (Join-Path $sdk "ndk") -Directory |
        Sort-Object Name -Descending |
        ForEach-Object { $_.FullName }
}
$ndk = $ndkCandidates | Where-Object { Test-Ndk $_ } | Select-Object -First 1
if (-not $ndk) {
    throw "Android NDK not found. Set ANDROID_NDK_HOME or extract NDK r27d into `"$sdk\ndk\`"."
}
$env:ANDROID_NDK_HOME = $ndk
if ($sdk) { $env:ANDROID_HOME = $sdk }
Write-Host "NDK: $ndk"
if ($sdk) { Write-Host "SDK: $sdk" }

if (-not (Get-Command cargo-ndk -ErrorAction SilentlyContinue)) {
    throw "cargo-ndk is not installed. Run: cargo install cargo-ndk"
}

$jniDir = Join-Path $root "android\app\src\main\jniLibs"
if ($Clean) {
    if (Test-Path $jniDir) { Remove-Item -Recurse -Force $jniDir }
    cargo clean --target-dir (Join-Path $root "target\android-ndk") 2>$null
}

$cargoArgs = @("ndk")
foreach ($a in $Abi) {
    $cargoArgs += @("-t", $a)
}
$cargoArgs += @("-P", "$Platform", "-o", $jniDir, "build", "--release", "--lib")

Write-Host "Running: cargo $($cargoArgs -join ' ')"
# cargo writes progress/diagnostics to stderr; Windows PowerShell 5 turns stderr
# into terminating errors when $ErrorActionPreference is Stop, so relax it here
# and rely on the exit code instead.
$oldPref = $ErrorActionPreference
$ErrorActionPreference = "Continue"
& cargo @cargoArgs 2>&1 | ForEach-Object { "$_" } | Write-Host
$cargoExit = $LASTEXITCODE
$ErrorActionPreference = $oldPref
if ($cargoExit -ne 0) {
    throw "cargo ndk failed with exit code $cargoExit"
}

foreach ($a in $Abi) {
    $so = Join-Path $jniDir "$a\libverus_miner.so"
    if (-not (Test-Path $so)) {
        throw "Expected library not found: $so"
    }
    $size = (Get-Item $so).Length
    Write-Host ("  {0,-13} {1,10:N0} bytes  {2}" -f $a, $size, $so)
}

if ($Apk) {
    if (-not $sdk) {
        throw "Android SDK not found; cannot build the APK."
    }
    $localProps = Join-Path $root "android\local.properties"
    $sdkDir = $sdk -replace '\\', '/'
    Set-Content -Path $localProps -Value "sdk.dir=$sdkDir" -Encoding ASCII

    $gradlew = Join-Path $root "android\gradlew.bat"
    if (-not (Test-Path $gradlew)) {
        throw "Gradle wrapper not found at $gradlew"
    }

    # AGP 8.7 needs JDK 17+; prefer Android Studio's bundled JBR when present.
    $jbr = "C:\Program Files\Android\Android Studio\jbr"
    $oldJavaHome = $env:JAVA_HOME
    if (Test-Path (Join-Path $jbr "bin\java.exe")) {
        $env:JAVA_HOME = $jbr
    }

    try {
        Push-Location (Join-Path $root "android")
        & .\gradlew.bat --no-daemon assembleDebug
        $gradleExit = $LASTEXITCODE
        Pop-Location
    } finally {
        $env:JAVA_HOME = $oldJavaHome
    }
    if ($gradleExit -ne 0) {
        throw "Gradle build failed with exit code $gradleExit"
    }
    # Note: $Apk is the [switch] parameter above; PowerShell variable names are
    # case-insensitive, so use a different name for the output path.
    $apkPath = Join-Path $root "android\app\build\outputs\apk\debug\app-debug.apk"
    if (Test-Path $apkPath) {
        Write-Host "APK: $apkPath"
    }
}
