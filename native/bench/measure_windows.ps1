# Memory of an editor's whole process tree on Windows, measured from outside.
#
#   measure_windows.ps1 -Label NAME -Exe PATH -Args @(...) [-Wait 30] [-Runs 3]
#
# Starts the exe, waits, then sums over it and every descendant:
#   private_ws_mib  private working set (Task Manager's "Memory" column), the headline number
#   ws_mib          working set, counting shared pages once per process (an upper bound)
#   commit_mib      private bytes (commit charge)
# Prints one TSV row per run and the medians.
param(
  [Parameter(Mandatory)] [string] $Label,
  [Parameter(Mandatory)] [string] $Exe,
  [string[]] $ExeArgs = @(),
  [int] $Wait = 30,
  [int] $Runs = 3,
  [string] $Before = ""
)
$ErrorActionPreference = "Stop"

function Get-Tree([int] $root) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
  $ids = [System.Collections.Generic.List[int]]::new()
  $ids.Add($root)
  $i = 0
  while ($i -lt $ids.Count) {
    $parent = $ids[$i]
    foreach ($p in $all) { if ($p.ParentProcessId -eq $parent -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
    $i++
  }
  return $ids
}

function Measure-Tree([int] $root) {
  $ids = Get-Tree $root
  $perf = Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { $ids -contains [int]$_.IDProcess }
  $priv = ($perf | Measure-Object -Property WorkingSetPrivate -Sum).Sum
  $procs = $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
  $ws = ($procs | Measure-Object -Property WorkingSet64 -Sum).Sum
  $commit = ($procs | Measure-Object -Property PrivateMemorySize64 -Sum).Sum
  [pscustomobject]@{ n = @($procs).Count; priv = $priv / 1MB; ws = $ws / 1MB; commit = $commit / 1MB }
}

function Median($xs) { $s = @($xs | Sort-Object); $m = [math]::Floor($s.Count / 2); if ($s.Count % 2) { $s[$m] } else { ($s[$m - 1] + $s[$m]) / 2 } }

"label`trun`tprocesses`tprivate_ws_mib`tws_mib`tcommit_mib"
$rows = @()
for ($r = 1; $r -le $Runs; $r++) {
  if ($Before) { Invoke-Expression $Before }
  $p = Start-Process -FilePath $Exe -ArgumentList $ExeArgs -PassThru
  Start-Sleep -Seconds $Wait
  $m = Measure-Tree $p.Id
  $rows += $m
  "{0}`t{1}`t{2}`t{3:N1}`t{4:N1}`t{5:N1}" -f $Label, $r, $m.n, $m.priv, $m.ws, $m.commit
  Get-Tree $p.Id | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
  Start-Sleep -Seconds 3
}
"{0}`tmedian`t{1}`t{2:N1}`t{3:N1}`t{4:N1}" -f $Label, (Median ($rows | ForEach-Object n)), (Median ($rows | ForEach-Object priv)), (Median ($rows | ForEach-Object ws)), (Median ($rows | ForEach-Object commit))
