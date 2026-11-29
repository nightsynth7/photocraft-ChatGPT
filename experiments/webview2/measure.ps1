param([Parameter(Mandatory)][ValidateSet('baseline','blank','loaded','active','hidden','reopened')][string]$Phase,
      [ValidateRange(5,180)][int]$Seconds=15)
$ErrorActionPreference = 'Stop'
$editors = @(Get-Process -Name 'PhotoCraft-WebView2' -ErrorAction Stop)
if ($editors.Count -ne 1) { throw 'Open exactly one experiment window.' }
$editor = $editors[0]
# Only descendants of this instance. Do not include unrelated Edge or other WebView2 users.
function Sample {
  $rows = @(Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId -OperationTimeoutSec 8)
  $ids = @([int]$editor.Id)
  do {
    $new = @($rows | Where-Object { $ids -contains [int]$_.ParentProcessId -and $ids -notcontains [int]$_.ProcessId } | ForEach-Object { [int]$_.ProcessId })
    $ids += $new
  } while ($new.Count)
  $processes = @(Get-Process -Id $ids -ErrorAction SilentlyContinue)
  $cpu = @{}
  foreach ($p in $processes) { $cpu[$p.Id] = $p.CPU }
  [pscustomobject]@{ Cpu=$cpu; Working=($processes | Measure-Object WorkingSet64 -Sum).Sum; Private=($processes | Measure-Object PrivateMemorySize64 -Sum).Sum }
}
$a = Sample
$timer=[Diagnostics.Stopwatch]::StartNew()
Start-Sleep -Seconds $Seconds
$b = Sample
$timer.Stop()
$cpuSeconds=0
foreach ($key in $b.Cpu.Keys) { if ($a.Cpu.ContainsKey($key)) { $cpuSeconds += $b.Cpu[$key] - $a.Cpu[$key] } }
$gpu = $null
try {
  $gpu = (Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -OperationTimeoutSec 8 -ErrorAction Stop |
    Where-Object { $_.Name -match '^pid_(\d+)_' -and $b.Cpu.ContainsKey([int]$Matches[1]) } |
    Measure-Object UtilizationPercentage -Maximum).Maximum
} catch { }
[pscustomobject]@{ Phase=$Phase; WallSeconds=[math]::Round($timer.Elapsed.TotalSeconds,2);
  TreeProcesses=$b.Cpu.Count; WorkingSetMiB=[math]::Round($b.Working/1MB,1); PrivateMiB=[math]::Round($b.Private/1MB,1);
  CpuMachinePercent=[math]::Round(100*$cpuSeconds/$timer.Elapsed.TotalSeconds/[Environment]::ProcessorCount,2);
  GpuBusiestEnginePercent=$gpu } | ConvertTo-Json
