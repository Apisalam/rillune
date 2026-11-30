<#
    Makes the key the phone app is signed with, once. Android only updates an app from
    packages signed with the same key, so keep a copy of it and of the password somewhere
    safe. Run again with the key already there, it only writes the settings the build reads.

    .\tools\make-phone-key.ps1
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$folder = Join-Path $env:USERPROFILE '.rillune-signing'
$store = Join-Path $folder 'rillune-phone.jks'
$properties = Join-Path $root 'mobile\android\key.properties'
$java = if ($env:JAVA_HOME) { Join-Path $env:JAVA_HOME 'bin\keytool.exe' } else { 'keytool' }
function Read-Secret([string]$ask) {
    $text = [Runtime.InteropServices.Marshal]::SecureStringToBSTR((Read-Host $ask -AsSecureString))
    try { [Runtime.InteropServices.Marshal]::PtrToStringBSTR($text) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($text) }
}
$made = Test-Path -LiteralPath $store
try {
    if ($made) {
        Write-Host "The key is already at $store."
        $env:RILLUNE_KEY = Read-Secret 'Its password'
    } else {
        $env:RILLUNE_KEY = Read-Secret 'A password for the key (6 letters or more)'
        if ($env:RILLUNE_KEY -cne (Read-Secret 'The same password again')) { throw 'The two passwords are different.' }
        if ("$env:RILLUNE_KEY".Length -lt 6) { throw 'That password is too short.' }
        New-Item -ItemType Directory -Force $folder | Out-Null
    }
    # keytool speaks on its error output even when all is well; its exit code decides.
    # The password goes through the environment, so it never shows in a list of processes.
    $ErrorActionPreference = 'Continue'
    if ($made) {
        & $java -list -keystore $store -alias rillune '-storepass:env' RILLUNE_KEY | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'That is not the password of this key.' }
    } else {
        & $java -genkeypair -keystore $store -alias rillune -keyalg RSA -keysize 4096 -validity 36500 -dname 'CN=Rillune' '-storepass:env' RILLUNE_KEY '-keypass:env' RILLUNE_KEY
        if ($LASTEXITCODE -ne 0) { throw 'The key was not made.' }
    }
    $ErrorActionPreference = 'Stop'
    # In a properties file a backslash starts an escape, so it is doubled.
    $secret = $env:RILLUNE_KEY.Replace('\', '\\')
    $lines = @("storeFile=$($store.Replace('\', '/'))", 'keyAlias=rillune', "storePassword=$secret", "keyPassword=$secret", '')
    [IO.File]::WriteAllText($properties, ($lines -join "`n"))
    Write-Host "Done. Keep a copy of $store and of the password somewhere safe."
} finally { Remove-Item Env:RILLUNE_KEY -ErrorAction SilentlyContinue }
