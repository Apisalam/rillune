<#
    Signs a release. Writes SHA256SUMS: a first line that names the version, then one line for
    every package the release carries, as sha256sum writes them. Signs it with the key
    tools\make-update-key.ps1 made, checks the signature with the public half the app is built
    with, and attaches SHA256SUMS and SHA256SUMS.sig to the release.

    A copy of Rillune installs an update only when its package is in that list, the list names
    that version, and the signature holds. Until then it says the package is not there yet.

    The hashes are GitHub's own, of the files it holds. Each must equal the .sha256 written
    beside the package when it was built, and the package in dist\ when there is one here;
    otherwise nothing is signed.

    publish-github.ps1 -Release runs it for the Windows installer and the phone app. The Linux
    and Mac packages come from GitHub's Release workflow afterwards: run it again once that has
    finished. Each run signs all that is there. With -DryRun nothing is attached.

    .\tools\sign-release.ps1 [-Tag v0.6.0] [-DryRun]
#>
param(
    [string]$Tag = '',
    [string]$Repo = 'Apisalam/rillune',
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$key = Join-Path $env:USERPROFILE '.rillune-signing\rillune-update.pem'
$public = Join-Path $root 'crates\rillune-core\update-key.pem'
if (-not $Tag) {
    $Tag = 'v' + (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"' |
        Select-Object -First 1).Matches[0].Groups[1].Value
}
$version = $Tag.TrimStart('v')
if ($version -notmatch '^[0-9]+(\.[0-9]+)*$') { throw "$Tag is not a version." }
if (-not (Test-Path -LiteralPath $key)) {
    throw "No signing key at $key. Copy it back from where you kept it (or, for a first release, run tools\make-update-key.ps1)."
}
if (-not (Get-Command openssl -ErrorAction SilentlyContinue)) { throw 'OpenSSL 3 is needed (Git for Windows brings it).' }

# OpenSSL, gh and git speak on stderr when all is well; their exit codes decide.
$ErrorActionPreference = 'Continue'
$mine = (& openssl pkey -in $key -pubout) -join "`n"
if ($LASTEXITCODE -ne 0) { throw "The key at $key could not be read." }
if ($mine.Trim() -ne ((Get-Content -LiteralPath $public) -join "`n").Trim()) {
    throw "The key at $key is not the one the app is built with ($public)."
}

$json = & gh release view $Tag --repo $Repo --json assets
if ($LASTEXITCODE -ne 0) { throw "There is no release $Tag on $Repo." }
$assets = @(($json | Out-String | ConvertFrom-Json).assets | Where-Object { $_.name -notlike 'SHA256SUMS*' })
$packages = @($assets | Where-Object { $_.name -notlike '*.sha256' } | Sort-Object name)
if ($packages.Count -eq 0) { throw "$Tag carries no packages yet." }

$work = Join-Path ([IO.Path]::GetTempPath()) "rillune-sign-$PID"
New-Item -ItemType Directory -Force $work | Out-Null
try {
    # The .sha256 written when each package was built, to hold GitHub's hashes against.
    if ($assets | Where-Object { $_.name -like '*.sha256' }) {
        & gh release download $Tag --repo $Repo --pattern '*.sha256' --dir $work --clobber
        if ($LASTEXITCODE -ne 0) { throw 'The .sha256 files could not be downloaded.' }
    }
    $lines = @("# Rillune $version")
    foreach ($p in $packages) {
        if ("$($p.digest)" -notmatch '^sha256:([0-9a-f]{64})$') { throw "GitHub gives no SHA-256 for $($p.name)." }
        $hash = $Matches[1]
        $built = Join-Path $work "$($p.name).sha256"
        if (Test-Path -LiteralPath $built) {
            $said = ((Get-Content -LiteralPath $built -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
            if ($said -ne $hash) { throw "$($p.name) on GitHub is not the file its .sha256 was written for." }
        }
        $here = Join-Path $root "dist\$($p.name)"
        if (Test-Path -LiteralPath $here) {
            $local = (Get-FileHash -Algorithm SHA256 -LiteralPath $here).Hash.ToLowerInvariant()
            if ($local -ne $hash) { throw "$($p.name) on GitHub is not the one in dist\." }
        }
        $lines += "$hash  $($p.name)"
    }
    $sums = Join-Path $work 'SHA256SUMS'
    $sig = Join-Path $work 'SHA256SUMS.sig'
    $raw = Join-Path $work 'SHA256SUMS.sig.bin'
    # Exactly these bytes are signed: UTF-8 without a byte order mark, one line feed after each line.
    [IO.File]::WriteAllText($sums, (($lines -join "`n") + "`n"), (New-Object Text.UTF8Encoding $false))
    & openssl pkeyutl -sign -inkey $key -rawin -in $sums -out $raw
    if ($LASTEXITCODE -ne 0) { throw 'The list could not be signed.' }
    & openssl pkeyutl -verify -pubin -inkey $public -rawin -in $sums -sigfile $raw | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'The signature does not hold for the public key; nothing was attached.' }
    [IO.File]::WriteAllText($sig, ([Convert]::ToBase64String([IO.File]::ReadAllBytes($raw)) + "`n"), (New-Object Text.UTF8Encoding $false))

    Write-Output (Get-Content -LiteralPath $sums)
    if ($DryRun) {
        $kept = Join-Path $root "dist\signed-$version"
        New-Item -ItemType Directory -Force $kept | Out-Null
        Copy-Item -LiteralPath $sums, $sig -Destination $kept -Force
        Write-Output "Signed $($packages.Count) packages of $Tag; not attached (-DryRun). The list is in $kept."
    } else {
        & gh release upload $Tag $sums $sig --repo $Repo --clobber
        if ($LASTEXITCODE -ne 0) { throw 'The signed list could not be attached.' }
        Write-Output "Signed $($packages.Count) packages of $Tag and attached SHA256SUMS and SHA256SUMS.sig."
    }
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
