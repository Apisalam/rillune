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
Push-Location $PSScriptRoot
# Cargo reports progress on stderr. With 'Stop', Windows PowerShell turns those
# lines into errors as soon as the output is redirected (a log file, CI), so cargo
# is judged by its exit code alone.
$ErrorActionPreference='Continue'
try {
    if($Test) {
        & $cargo test --release --locked -j 3
        if($LASTEXITCODE -ne 0) { throw 'Release regression checks failed.' }
    }
    $buildProfile = if($Dist) { @('--profile','dist') } else { @('--release') }
    & $cargo build @buildProfile --locked -j 3
    if($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
} finally {
    Pop-Location
}
