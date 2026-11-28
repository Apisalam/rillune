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
$env:PATH=$RustBin+';'+$env:PATH
Push-Location $PSScriptRoot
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
