<#
    Makes the key the phone app is signed with, once. Android only updates an app from
    packages signed with the same key, so keep a copy of both files somewhere safe.

    .\tools\make-phone-key.ps1
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$folder = Join-Path $env:USERPROFILE '.rillune-signing'
$store = Join-Path $folder 'rillune-phone.jks'
$properties = Join-Path $root 'mobile\android\key.properties'
if (Test-Path $store) { throw "There is a key already: $store" }
$java = if ($env:JAVA_HOME) { Join-Path $env:JAVA_HOME 'bin\keytool.exe' } else { 'keytool' }
$first = Read-Host 'A password for the key (6 letters or more)' -AsSecureString
$again = Read-Host 'The same password again' -AsSecureString
$read = { param($s) [Runtime.InteropServices.Marshal]::PtrToStringBSTR([Runtime.InteropServices.Marshal]::SecureStringToBSTR($s)) }
$env:RILLUNE_KEY = & $read $first
try {
    if ($env:RILLUNE_KEY -ne (& $read $again)) { throw 'The two passwords are different.' }
    if ($env:RILLUNE_KEY.Length -lt 6) { throw 'That password is too short.' }
    New-Item -ItemType Directory -Force $folder | Out-Null
    # The password goes through the environment, so it never shows in a list of processes.
    & $java -genkeypair -keystore $store -alias rillune -keyalg RSA -keysize 4096 -validity 36500 -dname 'CN=Rillune' '-storepass:env' RILLUNE_KEY '-keypass:env' RILLUNE_KEY
    if ($LASTEXITCODE -ne 0) { throw 'The key was not made.' }
    $text = "storeFile=$($store -replace '\', '/')`nkeyAlias=rillune`nstorePassword=$($env:RILLUNE_KEY)`nkeyPassword=$($env:RILLUNE_KEY)`n"
    [IO.File]::WriteAllText($properties, $text)
    Write-Host "The key is at $store. Keep a copy of it and of the password somewhere safe."
} finally { Remove-Item Env:RILLUNE_KEY -ErrorAction SilentlyContinue }
