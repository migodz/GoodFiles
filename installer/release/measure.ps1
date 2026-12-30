# Measures how fast the window of the installer appears and how evenly it moves, and writes a
# table into the summary of the job. Nothing else may run at the same time.
param(
  # An optimized goodfiles-setup.exe with the feature `simulate`.
  [Parameter(Mandatory)][string]$Setup,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
$null = New-Item -ItemType Directory $Out -Force
$Out = Convert-Path $Out

$table = '### Speed of the installer', '',
  '| Milliseconds | First frame | First page | Page turns: interval P50, P95, max | drawing P95 | Progress: interval P50, P95, max | drawing P95 |',
  '| --- | ---: | ---: | ---: | ---: | ---: | ---: |'
foreach ($state in 'install', 'uninstall') {
  # The very first one starts with nothing in memory, as for most people.
  foreach ($round in 1..3) {
    $file = "$Out/$state-$round.json"
    $process = Start-Process $Setup '--simulate', $state, '--measure', "`"$file`"" -PassThru
    $null = $process.Handle
    if (-not $process.WaitForExit(60000)) { throw "$state does not end" }
    if ($process.ExitCode -ne 0) { throw "$state ended with $($process.ExitCode)" }
    $times = Get-Content $file -Raw | ConvertFrom-Json
    if (-not $times.optimized) { throw 'Only an optimized program says anything about speed' }
    $moving = foreach ($part in $times.turns, $times.progress) {
      "$($part.intervalMs.p50), $($part.intervalMs.p95), $($part.intervalMs.max)"
      $part.drawingMs.p95
    }
    $table += "| $state $round | $($times.startToFirstFrameMs) | $($times.startToFirstPageMs) | $($moving -join ' | ') |"
  }
}
$table += '', "Screen: $($times.refreshHz) Hz, scale $($times.scale)", ''
$table | Tee-Object -FilePath $env:GITHUB_STEP_SUMMARY -Append | Out-Host
