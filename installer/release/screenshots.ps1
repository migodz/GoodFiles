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
. "$PSScriptRoot/capture.ps1"
. "$PSScriptRoot/pictures.ps1"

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

function Start-Form([string]$Properties) {
  $script = "Add-Type -AssemblyName System.Windows.Forms; [void]([Windows.Forms.Form]@{ $Properties }).ShowDialog()"
  $script = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))
  Start-Process pwsh '-NoProfile', '-EncodedCommand', $script -NoNewWindow -PassThru
}

# Something plain behind the windows, which shows their corners and shadows.
$behind = Start-Form "FormBorderStyle = 'None'; WindowState = 'Maximized'; BackColor = 'LightSteelBlue'"
Start-Sleep -Seconds 3

try {
  & "$PSScriptRoot/record.ps1" -Setup $Setup -State install -Language zh-CN -Theme light -Out "$Out/recorded/install"
  & "$PSScriptRoot/record.ps1" -Setup $Setup -State uninstall -Language en -Theme dark -Out "$Out/recorded/uninstall"

  # What Windows gives to any window here, to compare corners and shadows with.
  $ordinary = Start-Form "Text = 'Any window'; Width = 300; Height = 200"
  try {
    Save-Window $ordinary "$Out/windows/reference.png" 40
  } finally {
    $ordinary | Stop-Process -ErrorAction Ignore
  }

  $states = 'install', 'install-focus', 'files', 'installed', 'update-running', 'updated', 'repair',
    'disk-full', 'in-use', 'uninstall', 'uninstall-data', 'uninstalling', 'uninstalled'
  $windows = foreach ($state in $states) {
    @{ State = $state; Language = 'zh-CN'; Theme = 'light'; Scale = '1' }
    @{ State = $state; Language = 'en'; Theme = 'dark'; Scale = '1' }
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
  "$Out/windows/reference.png", "$Out/windows/install-zh-CN-light-100.png", "$Out/windows/installed-en-dark-100.png",
  "$Out/windows/files-en-dark-100.png", "$Out/windows/install-zh-CN-light-150.png"
