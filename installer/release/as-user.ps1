# Runs a script without the rights of an administrator, which every program of a build server has
# otherwise, and fails when the script does:
#
#   as-user.ps1 { ./script.ps1 -Name value }
#
# The script must bring its own values, except those from the environment.
param([Parameter(Mandatory)][scriptblock]$Script)
$ErrorActionPreference = 'Stop'

$folder = (New-Item -ItemType Directory "$env:RUNNER_TEMP\as-user-$(New-Guid)").FullName
$summary = $env:GITHUB_STEP_SUMMARY
# That of the job can only be written with these rights.
$env:GITHUB_STEP_SUMMARY = "$folder\summary.md"
Set-Content "$folder\script.ps1" "`$ErrorActionPreference = 'Stop'", $Script
# `runas` neither waits nor tells how the program ends.
Set-Content "$folder\run.cmd" '@pwsh -NoProfile -File "%~dp0script.ps1" > "%~dp0log.txt" 2>&1',
  '@echo %errorlevel% > "%~dp0code.txt"'
try {
  runas.exe /trustlevel:0x20000 "cmd.exe /c `"$folder\run.cmd`""
  if ($LASTEXITCODE) { throw "runas ended with $LASTEXITCODE" }
  $limit = [DateTime]::UtcNow.AddMinutes(8)
  while (-not ($code = Get-Content "$folder\code.txt" -ErrorAction Ignore)) {
    if ([DateTime]::UtcNow -gt $limit) { break }
    Start-Sleep -Milliseconds 500
  }
} finally {
  $env:GITHUB_STEP_SUMMARY = $summary
}
Get-Content "$folder\log.txt" | Out-Host
if (Test-Path "$folder\summary.md") { Get-Content "$folder\summary.md" | Out-File $summary -Append }
if (-not $code) { throw 'The script does not end' }
if ([int]$code) { throw "The script ended with $([int]$code)" }
