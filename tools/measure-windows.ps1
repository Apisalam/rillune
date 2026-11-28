# What Rillune costs on Windows, measured rather than claimed.
#
# Runs the release build twice against a copy of your library (so nothing you have is
# changed): once left alone, once playing with the output muted. For each run it
# samples the process's CPU time and working set over a window and writes the numbers
# to evidence/windows-cost.json. The budgets are the ones in the plan: idle near zero,
# playback under 4 % of one core.
#
#   .\tools\measure-windows.ps1 [-Seconds 15]

param(
    [int]$Seconds = 15,
    [string]$Exe = (Join-Path $PSScriptRoot '..\target\release\rillune.exe')
)
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path $Exe).Path
$source = Join-Path $env:LOCALAPPDATA 'Rillune-GPUI\library.sqlite'
$cores = [Environment]::ProcessorCount

function Measure-Run([string]$name, [hashtable]$env, [string]$arguments = '') {
    $data = Join-Path $env:TEMP "rillune-measure-$name"
    if (Test-Path $data) { Remove-Item -Recurse -Force $data }
    New-Item -ItemType Directory -Force $data | Out-Null
    if (Test-Path $source) { Copy-Item $source (Join-Path $data 'library.sqlite') }
    $info = New-Object System.Diagnostics.ProcessStartInfo $exe
    if ($arguments) { $info.Arguments = $arguments }
    $info.UseShellExecute = $false
    $info.EnvironmentVariables['RILLUNE_DATA_DIR'] = $data
    foreach ($k in $env.Keys) { $info.EnvironmentVariables[$k] = $env[$k] }
    $p = [System.Diagnostics.Process]::Start($info)
    try {
        # Let the window open, the library load and any song start.
        Start-Sleep -Seconds 8
        $p.Refresh()
        $cpu0 = $p.TotalProcessorTime.TotalMilliseconds
        $samples = @()
        for ($i = 0; $i -lt $Seconds; $i++) {
            Start-Sleep -Seconds 1
            $p.Refresh()
            $samples += $p.WorkingSet64
        }
        $p.Refresh()
        $cpu1 = $p.TotalProcessorTime.TotalMilliseconds
        $busy = ($cpu1 - $cpu0) / ($Seconds * 1000.0)
        [ordered]@{
            run              = $name
            seconds          = $Seconds
            cpuPercentOfCore = [math]::Round($busy * 100, 2)
            cpuPercentOfAll  = [math]::Round($busy * 100 / $cores, 2)
            workingSetMBMax  = [math]::Round((($samples | Measure-Object -Maximum).Maximum) / 1MB, 1)
            workingSetMBEnd  = [math]::Round($samples[-1] / 1MB, 1)
            threads          = $p.Threads.Count
        }
    } finally {
        if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() }
        Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
    }
}

$idle = Measure-Run 'idle' @{}
$playing = Measure-Run 'playing' @{ RILLUNE_PLAY = '1'; RILLUNE_MUTE = '1' }
# The same, with the visualiser held still, to show what the bars themselves cost.
$still = Measure-Run 'playing-without-visualizer' @{ RILLUNE_PLAY = '1'; RILLUNE_MUTE = '1'; RILLUNE_NO_VIZ = '1' }
# The classic skin's own lightweight window, which starts no GPU renderer.
$liteIdle = Measure-Run 'classic-light-idle' @{} '--lite'
$litePlaying = Measure-Run 'classic-light-playing' @{ RILLUNE_PLAY = '1'; RILLUNE_MUTE = '1' } '--lite'
$report = [ordered]@{
    machine = @{ cores = $cores; os = [Environment]::OSVersion.VersionString }
    idle    = $idle
    playing = $playing
    playingWithoutVisualizer = $still
    classicLightIdle = $liteIdle
    classicLightPlaying = $litePlaying
    budgets = @{
        idleUnderPercentOfCore    = 1.0
        playingUnderPercentOfCore = 4.0
        idleOk                    = ($idle.cpuPercentOfCore -lt 1.0)
        playingOk                 = ($playing.cpuPercentOfCore -lt 4.0)
    }
}
$out = Join-Path $PSScriptRoot '..\evidence\windows-cost.json'
$report | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8 $out
$report | ConvertTo-Json -Depth 4
