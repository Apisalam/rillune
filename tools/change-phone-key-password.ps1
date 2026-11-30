<#
    Gives the key the phone app is signed with a new password, typed here and shown nowhere.
    The key itself stays the same, so installed apps go on updating.

    .\tools\change-phone-key-password.ps1
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$store = Join-Path $env:USERPROFILE '.rillune-signing\rillune-phone.jks'
$properties = Join-Path $root 'mobile\android\key.properties'
$java = @("$env:JAVA_HOME\bin\keytool.exe", 'E:\dev\jdk\bin\keytool.exe', (Get-Command keytool -ErrorAction SilentlyContinue).Source) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
if (-not $java) { throw 'keytool was not found. Set JAVA_HOME to a JDK.' }
function Read-Secret([string]$ask) {
    $text = [Runtime.InteropServices.Marshal]::SecureStringToBSTR((Read-Host $ask -AsSecureString))
    try { [Runtime.InteropServices.Marshal]::PtrToStringBSTR($text) } finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($text) }
}
$was = Get-Content -LiteralPath $properties | Where-Object { $_ -match '^storePassword=' } | Select-Object -First 1
if (-not $was) { throw "There is no password in $properties. Run tools\make-phone-key.ps1 first." }
try {
    $env:RILLUNE_OLD = $was.Substring('storePassword='.Length).Replace('\\', '\')
    $env:RILLUNE_NEW = Read-Secret 'A new password for the key (8 letters or more)'
    if ("$env:RILLUNE_NEW".Length -lt 8) { throw 'That password is too short.' }
    if ($env:RILLUNE_NEW -cne (Read-Secret 'The same password again')) { throw 'The two passwords are different.' }
    Copy-Item -LiteralPath $store "$store.before" -Force
    # keytool speaks on its error output even when all is well; its exit code decides.
    $ErrorActionPreference = 'Continue'
    & $java -storepasswd -keystore $store '-storepass:env' RILLUNE_OLD '-new:env' RILLUNE_NEW 2>&1 | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The password was not changed.' }
    & $java -list -keystore $store -alias rillune '-storepass:env' RILLUNE_NEW 2>&1 | Out-Null
    if ($LASTEXITCODE -ne 0) { Copy-Item -LiteralPath "$store.before" $store -Force; throw 'The key does not open with the new password. Everything is as it was.' }
    $ErrorActionPreference = 'Stop'
    $secret = $env:RILLUNE_NEW.Replace('\', '\\')
    $lines = @("storeFile=$($store.Replace('\', '/'))", 'keyAlias=rillune', "storePassword=$secret", "keyPassword=$secret", '')
    [IO.File]::WriteAllText($properties, ($lines -join "`n"))
    Remove-Item -LiteralPath "$store.before" -Force
    Write-Host 'Done. Keep a copy of the key and of the new password somewhere safe.'
} finally { Remove-Item Env:RILLUNE_OLD, Env:RILLUNE_NEW -ErrorAction SilentlyContinue }
