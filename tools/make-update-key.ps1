<#
    Makes the key Rillune's releases are signed with, once (Ed25519, with OpenSSL).

    The private half stays in your profile, beside the phone's key, and never goes into the
    repository: whoever has it can make an update that every copy of Rillune accepts, so keep a
    copy of it somewhere safe. Lose it, and the copies out there can only be updated by hand.
    The public half is written to crates/rillune-core/update-key.pem, which the app is built
    with and checks every update against.

    Run again with the key already there, it only writes the public half again.

    .\tools\make-update-key.ps1
#>
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$folder = Join-Path $env:USERPROFILE '.rillune-signing'
$key = Join-Path $folder 'rillune-update.pem'
$public = Join-Path $root 'crates\rillune-core\update-key.pem'
if (-not (Get-Command openssl -ErrorAction SilentlyContinue)) { throw 'OpenSSL 3 is needed (Git for Windows brings it).' }

if (Test-Path -LiteralPath $key) {
    Write-Host "The key is already at $key."
} else {
    New-Item -ItemType Directory -Force $folder | Out-Null
    & openssl genpkey -algorithm ed25519 -out $key
    if ($LASTEXITCODE -ne 0) { throw 'The key was not made.' }
    Write-Host "Made $key. Keep a copy of it somewhere safe."
}

# The public half, as OpenSSL writes it. The app reads the 32 bytes at its end.
$pem = & openssl pkey -in $key -pubout
if ($LASTEXITCODE -ne 0) { throw 'The key could not be read.' }
[IO.File]::WriteAllText($public, (($pem -join "`n") + "`n"))
Write-Host "Wrote the public half to $public."
