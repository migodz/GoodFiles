# Records the window of the installer from its appearance to its end: every picture that differs
# from the one before, named by its time, and the important ones on one sheet.
param(
  # goodfiles-setup.exe with the feature `simulate`.
  [Parameter(Mandatory)][string]$Setup,
  [Parameter(Mandatory)][ValidateSet('install', 'uninstall')][string]$State,
  [Parameter(Mandatory)][string]$Language,
  [Parameter(Mandatory)][string]$Theme,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/capture.ps1"
. "$PSScriptRoot/pictures.ps1"
Add-Type -AssemblyName System.Windows.Forms

$null = New-Item -ItemType Directory $Out -Force
$Out = Convert-Path $Out
# The window appears in the middle of the screen. With its shadow it is smaller than this.
$area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
$size = [Drawing.Size]::new([Math]::Min(620, $area.Width), [Math]::Min(600, $area.Height))
$x = $area.X + [int](($area.Width - $size.Width) / 2)
$y = $area.Y + [int](($area.Height - $size.Height) / 2)

function Get-Picture {
  $picture = [Drawing.Bitmap]::new($size.Width, $size.Height)
  $graphics = [Drawing.Graphics]::FromImage($picture)
  $time = $clock.ElapsedMilliseconds
  $graphics.CopyFromScreen($x, $y, 0, 0, $size)
  $graphics.Dispose()
  [pscustomobject]@{ Time = $time; Picture = $picture }
}

# --measure lets it run by itself.
$arguments = '--simulate', $State, '--language', $Language, '--theme', $Theme, '--measure', "`"$Out/times.json`""
$clock = [Diagnostics.Stopwatch]::StartNew()
$window = [IntPtr]::Zero
$taken = [Collections.Generic.List[object]]::new()
# The screen without the window.
$taken.Add((Get-Picture))
$process = Start-Process $Setup $arguments -PassThru
$null = $process.Handle
while (-not $process.HasExited) {
  if ($clock.Elapsed.TotalSeconds -gt 30) { throw "$State does not end" }
  if ($window -eq 0) {
    $process.Refresh()
    $window = $process.MainWindowHandle
    # Above all others, where it is, and without activating it.
    if ($window -ne 0) { $null = [Capture.Native]::SetWindowPos($window, [IntPtr]-1, 0, 0, 0, 0, 0x13) }
  }
  $taken.Add((Get-Picture))
}
$end = $clock.ElapsedMilliseconds
if ($process.ExitCode -ne 0) { throw "$State ended with $($process.ExitCode)" }

# Pictures with a change.
$all = [Drawing.Rectangle]::new(0, 0, $size.Width, $size.Height)
$bytes = [byte[]]::new($size.Width * $size.Height * 4)
$before = ''
$frames = @(foreach ($one in $taken) {
  $data = $one.Picture.LockBits($all, 'ReadOnly', 'Format32bppArgb')
  [Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
  $one.Picture.UnlockBits($data)
  $now = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes))
  if ($now -ne $before) { $one }
  $before = $now
})
foreach ($frame in $frames) {
  $frame.Picture.Save(('{0}/{1:D5}.png' -f $Out, [int]$frame.Time), [Drawing.Imaging.ImageFormat]::Png)
}
Write-Host "$State`: $($taken.Count) pictures in $end ms, $($frames.Count) differ"

# The first page and the last one stay for 700 ms, less the time that they take to appear, see
# `go_on` in window.rs. While it works, the window changes much more often.
$changes = @($frames.Time) + $end
$rests = @(for ($index = 2; $index -lt $changes.Count; $index++) {
  if ($changes[$index] - $changes[$index - 1] -gt 300) { $index }
})
if ($rests.Count -lt 2) { throw "$State`: the first and the last page do not rest: $changes" }
$begins = $changes[$rests[0]]
$ends = $changes[$rests[-1] - 1]
$times = @($begins - 20) + (0..10 | ForEach-Object { $begins + 33 * $_ }) +
  (1..6 | ForEach-Object { $begins + 400 + ($ends - $begins - 1000) * $_ / 7 }) +
  (0..11 | ForEach-Object { $ends - 495 + 45 * $_ })
$items = foreach ($time in $times) {
  $frame = $frames | Where-Object Time -le $time | Select-Object -Last 1
  @{ Title = "$([int]($frame.Time - $begins)) ms"; Picture = $frame.Picture }
}
Save-Sheet $items 6 300 "$Out/$State.jpg"
