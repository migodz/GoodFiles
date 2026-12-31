# Pictures of the installer for people to look at: every important state as a real window, both
# ways through it as a recording, and every state drawn at 100%, 125%, 150% and 200%, because
# the scale of a build server is fixed. Changes settings of the computer it runs on.
param(
  # goodfiles-setup.exe with the feature `simulate`; others know no --simulate and --render.
  [Parameter(Mandatory)][string]$Setup,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
if ($env:CI -ne 'true') { throw 'Runs only in continuous integration.' }
. "$PSScriptRoot/pictures.ps1"
Add-Type -AssemblyName System.Windows.Forms

$null = New-Item -ItemType Directory "$Out/windows", "$Out/drawn" -Force
$Out = Convert-Path $Out
$Setup = Convert-Path $Setup

# As on the computers of most people: room for larger windows, shadows, and round corners, which
# Windows leaves out where it finds no graphics card.
if (Get-Command Set-DisplayResolution -ErrorAction Ignore) { $null = Set-DisplayResolution 1920 1080 -Force }
Add-Type -Namespace Capture -Name Settings -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SystemParametersInfo(
  uint action, uint number, IntPtr value, uint flags);
'@
$null = [Capture.Settings]::SystemParametersInfo(0x1025, 0, [IntPtr]1, 0) # SPI_SETDROPSHADOW
$null = New-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\Dwm ForceEffectMode -Value 2 -PropertyType DWord -Force
# Windows starts it again.
Stop-Process -Name dwm -Force

# Records the window from its appearance to its end: every picture that differs from the one
# before, named by its time, and the important ones on one sheet.
function Save-Recording([string]$State, [string]$Language, [string]$Theme) {
  $to = (New-Item -ItemType Directory "$Out/recorded/$State").FullName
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
  $arguments = '--simulate', $State, '--language', $Language, '--theme', $Theme, '--measure', "`"$to/times.json`""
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
    $frame.Picture.Save(('{0}/{1:D5}.png' -f $to, [int]$frame.Time), [Drawing.Imaging.ImageFormat]::Png)
  }
  Write-Host "$State`: $($taken.Count) pictures in $end ms, $($frames.Count) differ"

  # The two longest pauses are the first page and the last one, see `go_on` in window.rs. While
  # it works, the window changes all the time.
  $changes = @($frames.Time) + $end
  $rests = 2..($changes.Count - 1) | Sort-Object { $changes[$_] - $changes[$_ - 1] } -Bottom 2 | Sort-Object
  $begins = $changes[$rests[0]]
  $ends = $changes[$rests[-1] - 1]
  $times = @($begins - 20) + (0..10 | ForEach-Object { $begins + 33 * $_ }) +
    (1..6 | ForEach-Object { $begins + 400 + ($ends - $begins - 1000) * $_ / 7 }) +
    (0..11 | ForEach-Object { $ends - 495 + 45 * $_ })
  $items = foreach ($time in $times) {
    $frame = $frames | Where-Object Time -le $time | Select-Object -Last 1
    @{ Title = "$([int]($frame.Time - $begins)) ms"; Picture = $frame.Picture }
  }
  Save-Sheet $items 6 300 "$to/$State.jpg"
}

# Something plain behind the windows, which shows their corners and shadows.
$form = "@{ FormBorderStyle = 'None'; WindowState = 'Maximized'; BackColor = 'LightSteelBlue' }"
$behind = Start-Process pwsh -NoNewWindow -PassThru '-NoProfile', '-Command',
  "Add-Type -AssemblyName System.Windows.Forms; [void]([Windows.Forms.Form]$form).ShowDialog()"
Start-Sleep -Seconds 3

try {
  Save-Recording install zh-CN light
  Save-Recording uninstall en dark

  $states = 'install', 'install-focus', 'files', 'installed', 'update-running', 'updated', 'repair',
    'disk-full', 'in-use', 'uninstall', 'uninstall-data', 'uninstalling', 'uninstalled'
  # In turn, because all combinations are drawn below.
  $windows = for ($index = 0; $index -lt $states.Count; $index++) {
    $language, $theme = $index % 2 ? ('en', 'dark') : ('zh-CN', 'light')
    @{ State = $states[$index]; Language = $language; Theme = $theme; Scale = '1' }
  }
  $windows += @{ State = 'install'; Language = 'zh-CN'; Theme = 'light'; Scale = '1.5' }
  $sheet = foreach ($window in $windows) {
    $name = "$($window.State)-$($window.Language)-$($window.Theme)-$([int](100 * $window.Scale))"
    $process = Start-Process $Setup -PassThru '--simulate', $window.State, '--language',
      $window.Language, '--theme', $window.Theme, '--scale', $window.Scale
    # Without it the exit code is lost.
    $null = $process.Handle
    try {
      Save-Window $process "$Out/windows/$name.png" 40
    } finally {
      $process | Stop-Process -ErrorAction Ignore
    }
    @{ Title = $name; File = "$Out/windows/$name.png" }
  }
} finally {
  $behind | Stop-Process -ErrorAction Ignore
}

$since = [Diagnostics.Stopwatch]::StartNew()
# One process for each processor of the server.
$drawing = foreach ($language in 'zh-CN', 'en') {
  foreach ($theme in 'light', 'dark') {
    $process = Start-Process $Setup '--render', "`"$Out/drawn`"", '--language', $language, '--theme', $theme -PassThru
    $null = $process.Handle
    $process
  }
}
foreach ($process in $drawing) {
  if (-not $process.WaitForExit(300000)) { throw '--render takes longer than 5 minutes' }
  if ($process.ExitCode -ne 0) { throw "--render ended with $($process.ExitCode)" }
}
Write-Host "$((Get-ChildItem "$Out/drawn").Count) states drawn in $($since.ElapsedMilliseconds) ms"

Save-Sheet $sheet 6 300 "$Out/windows.jpg"
Write-Pictures "$Out/recorded/install/install.jpg", "$Out/recorded/uninstall/uninstall.jpg", "$Out/windows.jpg",
  "$Out/windows/install-zh-CN-light-100.png", "$Out/windows/installed-en-dark-100.png",
  "$Out/windows/install-zh-CN-light-150.png"
