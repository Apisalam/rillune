<#
    Build the Windows installer.

    Rillune's version is read from Cargo.toml, the executable is built with Build.ps1 -Dist
    (full link time optimisation, for a smaller program), and Inno Setup packs it into dist\Rillune-Setup-<version>.exe. Inno Setup itself is
    not vendored: if it is not found, the script says how to get it rather than
    failing quietly.

    .\tools\package-windows.ps1 [-SkipBuild] [-Iscc C:\path\to\ISCC.exe]
#>
param(
    [string]$RustBin,
    [string]$Iscc,
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    $version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"' |
        Select-Object -First 1).Matches[0].Groups[1].Value
    if (-not $version) { throw 'Cargo.toml does not say which version this is.' }

    if (-not $SkipBuild) {
        & (Join-Path $root 'Build.ps1') -RustBin $RustBin -Dist
    }
    $release = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
    $exe = Join-Path $release 'dist\rillune.exe'
    if (-not (Test-Path -LiteralPath $exe)) { throw "no built executable at $exe" }

    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    # The package name carries spaces, the program itself does not.
    Copy-Item -LiteralPath $exe -Destination (Join-Path $dist 'Rillune.exe') -Force
    & (Join-Path $PSScriptRoot 'strip-paths.ps1') (Join-Path $dist 'Rillune.exe')
    Write-Output "staged Rillune.exe $version from $exe"

    if (-not $Iscc) {
        # @( ) keeps a single match a list: indexing a lone string gives its first letter.
        $candidates = @(@(
            (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source,
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
        ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) })
        if (-not $candidates) {
            throw 'Inno Setup 6 was not found. Install it (winget install JRSoftware.InnoSetup) and run this again, or pass -Iscc with the path to ISCC.exe.'
        }
        $Iscc = $candidates[0]
    }
    if (-not (Test-Path -LiteralPath $Iscc -PathType Leaf)) { throw "ISCC.exe is not at $Iscc" }
    # An installer left from an earlier run must not pass for this one.
    $setup = Join-Path $dist "Rillune-Setup-$version.exe"
    Remove-Item -LiteralPath $setup, "$setup.sha256" -ErrorAction SilentlyContinue
    # ISCC, like cargo, is judged by its exit code, not by what it writes to stderr.
    $ErrorActionPreference = 'Continue'
    & $Iscc "/DMyAppVersion=$version" (Join-Path $root 'packaging\Rillune.iss')
    if ($LASTEXITCODE -ne 0) { throw 'the installer did not compile' }
    if (-not (Test-Path -LiteralPath $setup)) { throw "Inno Setup reported success but $setup is not there" }
    Write-Output "wrote $setup"
} finally {
    Pop-Location
}
