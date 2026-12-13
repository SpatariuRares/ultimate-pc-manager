# Idle CPU and memory of a running app (#378, #379), on Windows.
# Waits a warm-up, samples CPU % of one core and resident memory (working set)
# at a fixed interval, then prints average/min/max and the private working set.
# The steps and the results table are in docs/reviews/idle-usage.md.
#
#   powershell -File scripts\measure-idle.ps1 <pid>          # 15 s warm-up, 30 samples every 2 s
#   powershell -File scripts\measure-idle.ps1                # find ultimate-pc-manager by name
#   powershell -File scripts\measure-idle.ps1 -Name foo      # find another process by name
#   powershell -File scripts\measure-idle.ps1 -Warmup 1 -Interval 1 -Count 5 <pid>   # quick check
#   "1.0 102400", "3.0 204800" | powershell -File scripts\measure-idle.ps1 -Stats
#
# -Stats reads "<cpu %> <rss KB>" lines from the pipeline and prints only the
# summary, so the arithmetic can be checked on fixed samples.
# Environment defaults: MEASURE_WARMUP, MEASURE_INTERVAL, MEASURE_COUNT.
#
# CPU: the TotalProcessorTime delta over each interval, as % of one core (the
# same unit as `ps -o %cpu=` on macOS). Runs on Windows PowerShell 5.1 and 7.
[CmdletBinding()]
param(
  [Parameter(Position = 0)] [int] $ProcessId = 0,
  [string] $Name = 'ultimate-pc-manager',
  [double] $Warmup = $(if ($env:MEASURE_WARMUP) { [double] $env:MEASURE_WARMUP } else { 15 }),
  [double] $Interval = $(if ($env:MEASURE_INTERVAL) { [double] $env:MEASURE_INTERVAL } else { 2 }),
  [int] $Count = $(if ($env:MEASURE_COUNT) { [int] $env:MEASURE_COUNT } else { 30 }),
  [switch] $Stats,
  [Parameter(ValueFromPipeline = $true)] [string[]] $Sample
)

begin {
  $ErrorActionPreference = 'Stop'
  $inv = [System.Globalization.CultureInfo]::InvariantCulture
  $piped = New-Object System.Collections.Generic.List[string]

  function Fail([string] $Message) {
    [Console]::Error.WriteLine("measure-idle: $Message")
    exit 2
  }

  # Summary of "<cpu %> <rss KB>" lines.
  function Write-Stats([string[]] $Lines) {
    $cpu = New-Object System.Collections.Generic.List[double]
    $rss = New-Object System.Collections.Generic.List[double]
    foreach ($line in $Lines) {
      $f = $line.Trim() -split '\s+'
      if ($f.Count -lt 2) { continue }
      $cpu.Add([double]::Parse($f[0], $inv))
      $rss.Add([double]::Parse($f[1], $inv) / 1024)
    }
    if ($cpu.Count -eq 0) {
      [Console]::Error.WriteLine('measure-idle: no samples')
      exit 1
    }
    $c = $cpu | Measure-Object -Average -Minimum -Maximum
    $r = $rss | Measure-Object -Average -Minimum -Maximum
    'Samples: {0}' -f $c.Count
    [string]::Format($inv, 'CPU (% of one core): avg {0:F1}, min {1:F1}, max {2:F1}', $c.Average, $c.Minimum, $c.Maximum)
    [string]::Format($inv, 'RSS (MB): avg {0:F1}, min {1:F1}, peak {2:F1}', $r.Average, $r.Minimum, $r.Maximum)
  }
}

process {
  if ($Sample) { foreach ($s in $Sample) { $piped.Add($s) } }
}

end {
  if ($Stats) {
    Write-Stats $piped.ToArray()
    exit 0
  }

  if ($ProcessId -eq 0) {
    $found = Get-Process -Name $Name -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $found) { Fail "no running process named $Name (pass a PID)" }
    $ProcessId = $found.Id
  }
  $proc = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
  if (-not $proc) { Fail "no process with PID $ProcessId" }

  "Process $ProcessId ($($proc.ProcessName)) on Windows: warm-up ${Warmup}s, $Count samples every ${Interval}s"
  Start-Sleep -Milliseconds ([int] ($Warmup * 1000))

  $lines = New-Object System.Collections.Generic.List[string]
  $proc.Refresh()
  $prevCpu = $proc.TotalProcessorTime.TotalSeconds
  $prevAt = [Diagnostics.Stopwatch]::StartNew()
  for ($i = 0; $i -lt $Count; $i++) {
    Start-Sleep -Milliseconds ([int] ($Interval * 1000))
    $proc.Refresh()
    if ($proc.HasExited) { Fail "process $ProcessId exited during sampling" }
    $nowCpu = $proc.TotalProcessorTime.TotalSeconds
    $elapsed = $prevAt.Elapsed.TotalSeconds
    $prevAt.Restart()
    $pct = ($nowCpu - $prevCpu) * 100 / $elapsed
    $prevCpu = $nowCpu
    $lines.Add([string]::Format($inv, '{0:F1} {1}', $pct, [int64] ($proc.WorkingSet64 / 1024)))
  }
  Write-Stats $lines.ToArray()

  $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$ProcessId" -ErrorAction SilentlyContinue |
    Select-Object -First 1
  if ($perf) {
    [string]::Format($inv, 'Footprint: private working set {0:F1} MB', $perf.WorkingSetPrivate / 1MB)
  } else {
    'Footprint: unavailable (performance counters not readable)'
  }
}
