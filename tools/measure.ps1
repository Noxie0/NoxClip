# What the recorder costs while you play: processor, memory and video encoder.
# Start it, go back into the game, and look at the result afterwards.
#
#   pwsh -File tools/measure.ps1                     60 seconds of NoxClip
#   pwsh -File tools/measure.ps1 -Secs 120
#   pwsh -File tools/measure.ps1 -Name nvcontainer   ShadowPlay, for comparison
#
# Processor is in percent of one core. Several processes of a name are added up.
param([string]$Name = 'noxclip-recorder', [int]$Secs = 60)
$ErrorActionPreference = 'Stop'

function Read-Processes { @(Get-Process $Name -ErrorAction Ignore) }
function Get-CpuMs($list) { ($list | ForEach-Object { try { $_.TotalProcessorTime.TotalMilliseconds } catch { 0 } } | Measure-Object -Sum).Sum }

$first = Read-Processes
if (-not $first) { throw "$Name does not run." }
$ids = $first.Id
$cpu = Get-CpuMs $first
$watch = [Diagnostics.Stopwatch]::StartNew()
$memory = @(); $encoder = @()
while ($watch.Elapsed.TotalSeconds -lt $Secs) {
    $memory += (Read-Processes | Where-Object Id -in $ids | Measure-Object WorkingSet64 -Sum).Sum / 1MB
    # These names are the same in every language of Windows.
    $engines = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction Ignore |
        Where-Object { $_.Name -match 'engtype_VideoEncode' -and $_.Name -match '^pid_(\d+)_' -and [int]$Matches[1] -in $ids }
    $encoder += ($engines | Measure-Object UtilizationPercentage -Sum).Sum
    Start-Sleep -Milliseconds 1000
}
$last = @(Read-Processes | Where-Object Id -in $ids)
if ($last.Count -ne $ids.Count) { Write-Warning 'A process ended or was started again meanwhile; the numbers are too low.' }
$used = (Get-CpuMs $last) - $cpu
$round = { param($n) [math]::Round($n, 1) }
[pscustomobject]@{
    Program         = "$Name ($($ids.Count))"
    Seconds         = & $round $watch.Elapsed.TotalSeconds
    'CPU % of core' = & $round ($used / $watch.Elapsed.TotalMilliseconds * 100)
    'RAM MB avg'    = & $round ($memory | Measure-Object -Average).Average
    'RAM MB max'    = & $round ($memory | Measure-Object -Maximum).Maximum
    'Encoder % avg' = & $round ($encoder | Measure-Object -Average).Average
} | Format-List
