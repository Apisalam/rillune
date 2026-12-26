<#
    Builds the phone app: the player core for each kind of phone, then the app around it.

    .\tools\build-mobile.ps1 [-Abi arm64-v8a] [-Debug]
#>
param([string]$Abi = 'arm64-v8a', [switch]$Debug)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = @{ 'arm64-v8a' = 'android-arm64'; 'armeabi-v7a' = 'android-arm'; 'x86_64' = 'android-x64' }[$Abi]
if (-not $target) { throw "No such phone: $Abi" }
if (-not $env:ANDROID_HOME) { throw 'Set ANDROID_HOME to the Android SDK.' }
if (-not $env:ANDROID_NDK_HOME) { throw 'Set ANDROID_NDK_HOME to the NDK inside it.' }
# The C++ part of the sound code comes with its own standard library.
$env:CXXSTDLIB = 'c++_static'
# TIDAL is offered only in a build that is told so. Your own client ID, from developer.tidal.com,
# goes into tidal-client-id.txt beside this project's Cargo.toml (git never sees that file).
if(-not $env:RILLUNE_TIDAL_CLIENT_ID) {
    $own=Join-Path $root 'tidal-client-id.txt'
    if(Test-Path -LiteralPath $own) {
        $id=(Get-Content -LiteralPath $own | Where-Object { $_.Trim() -and -not $_.Trim().StartsWith('#') } | Select-Object -First 1)
        # Without an ID in it, TIDAL is there and asks for one in Settings.
        $env:RILLUNE_TIDAL_CLIENT_ID=if($id) { $id.Trim() } else { 'set-in-settings' }
    }
}
Push-Location $root
try {
    # Only the phone being built for: a package with every kind is twice the size.
    Remove-Item -Recurse -Force mobile/android/app/src/main/jniLibs -ErrorAction SilentlyContinue
    $ErrorActionPreference = 'Continue'
    & cmd /c "cargo ndk -t $Abi -P 26 -o mobile/android/app/src/main/jniLibs build --profile dist -p rillune-mobile"
    if ($LASTEXITCODE -ne 0) { throw 'The player core did not build.' }
    & (Join-Path $PSScriptRoot 'strip-paths.ps1') "mobile/android/app/src/main/jniLibs/$Abi/librillune_mobile.so"
    if ($LASTEXITCODE -ne 0 -and -not $?) { throw 'The paths could not be taken out.' }
    # FFmpeg as packaging/ffmpeg-android.sh makes it, and no other.
    $ffmpeg = ".tools/ffmpeg-android/$Abi/libffmpeg.so"
    if (-not (Test-Path $ffmpeg)) { throw "$ffmpeg is missing. The workflow FFmpeg builds it: packaging/ffmpeg-android.sh." }
    $wanted = (Select-String -Path 'packaging/ffmpeg-android.sha256' -Pattern "^([0-9a-f]{64})  $Abi/").Matches[0].Groups[1].Value
    if ((Get-FileHash $ffmpeg -Algorithm SHA256).Hash -ne $wanted) { throw "$ffmpeg is not the one this version was made with." }
    Copy-Item $ffmpeg "mobile/android/app/src/main/jniLibs/$Abi/libffmpeg.so" -Force
    # Dart keeps the full path of one generated file in the app. Built through a drive letter
    # of its own, it says R:/mobile/... and not where this checkout happens to be.
    $drive = $null
    if ($root.Length -gt 3) {
        $drive = @('R:', 'Q:', 'P:', 'O:') | Where-Object { -not (Test-Path "$_\") } | Select-Object -First 1
        if ($drive) { & subst $drive $root | Out-Null }
    }
    Push-Location $(if ($drive) { "$drive\mobile" } else { 'mobile' })
    # The names only a debugger reads stay here, beside the package.
    $kind = if ($Debug) { '--debug' } else { '--release --split-debug-info=build/symbols' }
    # Kotlin's incremental caches cannot span two drives (the packages stay where they are).
    & cmd /c "flutter build apk $kind --target-platform $target --android-project-arg=kotlin.incremental=false"
    $code = $LASTEXITCODE
    Pop-Location
    if ($drive) { & subst $drive /d | Out-Null }
    if ($code -ne 0) { throw 'The app did not build.' }
    # A package for the release, only when it is signed with the publisher's own key.
    if (-not $Debug -and $Abi -eq 'arm64-v8a' -and (Test-Path mobile/android/key.properties) -and -not (Select-String -Quiet -Path mobile/android/key.properties -Pattern '^kind=development')) {
        $version = (Select-String -Path 'Cargo.toml' -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
        New-Item -ItemType Directory -Force dist | Out-Null
        Copy-Item mobile/build/app/outputs/flutter-apk/app-release.apk "dist/Rillune-$version.apk" -Force
        Write-Output "dist\Rillune-$version.apk"
    }
} finally { Pop-Location }
