# Pictures of the installer for people to look at: the main states as real windows, and every
# state drawn at 100%, 125%, 150% and 200%, because the scale of a build server is fixed.
param(
  # A debug build of goodfiles-setup.exe; others know no --simulate and --render.
  [Parameter(Mandatory)][string]$Setup,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/capture.ps1"

$null = New-Item -ItemType Directory "$Out/windows", "$Out/drawn"
$Out = Convert-Path $Out
$Setup = Convert-Path $Setup
$drawing = Start-Process $Setup '--render', "`"$Out/drawn`"" -PassThru
$null = $drawing.Handle

$states = 'install', 'files', 'installed', 'update-running', 'updated', 'repair', 'disk-full',
  'in-use', 'uninstall', 'uninstalling', 'uninstalled'
foreach ($state in $states) {
  foreach ($language in 'zh-CN', 'en') {
    foreach ($theme in 'light', 'dark') {
      $process = Start-Process $Setup '--simulate', $state, '--language', $language, '--theme', $theme -PassThru
      # Without it the exit code is lost.
      $null = $process.Handle
      try {
        Save-Window $process "$Out/windows/$state-$language-$theme.png"
      } finally {
        $process | Stop-Process -ErrorAction Ignore
      }
    }
  }
}

if (-not $drawing.WaitForExit(300000)) { throw '--render takes longer than 5 minutes' }
if ($drawing.ExitCode -ne 0) { throw "--render ended with $($drawing.ExitCode)" }
