param(
    [string]$RustBin,
    [switch]$Test,
    # Build the size-optimised profile the installer ships (target\dist).
    [switch]$Dist
)
$ErrorActionPreference='Stop'
if(-not $RustBin) {
    $compiler=Get-Command rustc.exe -ErrorAction SilentlyContinue
    if(-not $compiler) { throw 'Pass the bin directory of an existing Rust toolchain with -RustBin.' }
    $RustBin=Split-Path $compiler.Source
}
$cargo=Join-Path $RustBin 'cargo.exe'
if(-not (Test-Path -LiteralPath $cargo)) { throw 'cargo.exe was not found in the supplied directory.' }
$env:RUSTC=Join-Path $RustBin 'rustc.exe'
$env:RUSTDOC=Join-Path $RustBin 'rustdoc.exe'
$env:CARGO_HOME=Join-Path $PSScriptRoot '.cargo-home'
# The project keeps its own rustup toolchains beside the cargo home.
$rustup=Join-Path $PSScriptRoot '.rustup-home'
if(-not $env:RUSTUP_HOME -and (Test-Path -LiteralPath $rustup)) { $env:RUSTUP_HOME=$rustup }
$env:PATH=$RustBin+';'+$env:PATH
# TIDAL is offered only in a build that is told so. Your own client ID, from developer.tidal.com,
# goes into tidal-client-id.txt beside this project's Cargo.toml (git never sees that file).
if(-not $env:RILLUNE_TIDAL_CLIENT_ID) {
    $own=Join-Path $PSScriptRoot 'tidal-client-id.txt'
    if(Test-Path -LiteralPath $own) {
        $id=(Get-Content -LiteralPath $own | Where-Object { $_.Trim() -and -not $_.Trim().StartsWith('#') } | Select-Object -First 1)
        # Without an ID in it, TIDAL is there and asks for one in Settings.
        $env:RILLUNE_TIDAL_CLIENT_ID=if($id) { $id.Trim() } else { 'set-in-settings' }
    }
}
Push-Location $PSScriptRoot
# Cargo reports progress on stderr. With 'Stop', Windows PowerShell turns those
# lines into errors as soon as the output is redirected (a log file, CI), so cargo
# is judged by its exit code alone.
$ErrorActionPreference='Continue'
try {
    if($Test) {
        # The whole workspace: on its own, cargo tests the root package and not the core.
        & $cargo test --workspace --release --locked -j 3
        if($LASTEXITCODE -ne 0) { throw 'Release regression checks failed.' }
    }
    # Spreading an array of arguments over '@' is what a shell is for, but Windows
    # PowerShell keeps a one-element array as a string and then spreads it letter by
    # letter, so the two builds are simply named here.
    if($Dist) { & $cargo build --profile dist --locked -j 3 } else { & $cargo build --release --locked -j 3 }
    if($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
} finally {
    Pop-Location
}
