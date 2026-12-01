<#
    Takes the folders of the computer it was built on out of a finished program. The compilers
    write them into messages nobody sees; nobody needs to know them. Every one is replaced by
    a text of the same length, so that nothing in the file moves.

    .\tools\strip-paths.ps1 dist\Rillune.exe
#>
param([Parameter(Mandatory)][string]$File)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$latin = [Text.Encoding]::GetEncoding(28591)
$path = (Resolve-Path -LiteralPath $File).Path
$text = $latin.GetString([IO.File]::ReadAllBytes($path))
$length = $text.Length
$folders = @($root, $env:CARGO_HOME, $env:RUSTUP_HOME, $env:CARGO_TARGET_DIR, $env:ANDROID_NDK_HOME, $env:USERPROFILE) |
    Where-Object { $_ -and $_.Length -gt 3 } | Sort-Object Length -Descending -Unique
foreach ($folder in $folders) {
    foreach ($spelt in @($folder, $folder.Replace('\', '/'), $folder.Replace('\', '\\'))) {
        $new = ('src' + ('.' * $spelt.Length)).Substring(0, $spelt.Length)
        $wide = $latin.GetString([Text.Encoding]::Unicode.GetBytes($spelt))
        $text = $text.Replace($spelt, $new).Replace($wide, $latin.GetString([Text.Encoding]::Unicode.GetBytes($new)))
    }
}
if ($text.Length -ne $length) { throw 'The file would have changed its length.' }
[IO.File]::WriteAllBytes($path, $latin.GetBytes($text))
foreach ($folder in $folders) { if ($text.Contains($folder)) { throw "$folder is still in $File." } }
Write-Output "no folder of this computer is in $(Split-Path -Leaf $path)"
