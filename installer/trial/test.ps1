# Runs the trial on a build server from which the runtime of Visual C++ is taken away first.
# Changes System32, so it refuses to run anywhere else.
param([Parameter(Mandatory)][string]$Application)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
  throw 'Only for build servers that are deleted afterwards.'
}

$env:GOODFILES_EXE = Join-Path (Resolve-Path $Application) 'goodfiles.exe'
$runtime = Get-ChildItem "$env:SystemRoot/System32/*" -Include vcruntime140*.dll, msvcp140*.dll
foreach ($file in $runtime) {
  $null = takeown /f $file.FullName
  $null = icacls $file.FullName /grant '*S-1-5-32-544:F'
  # In use by another program, it can still be renamed.
  Rename-Item $file.FullName "$($file.Name).away"
}
if (Test-Path "$env:SystemRoot/System32/vcruntime140.dll") { throw 'The runtime is still there.' }
Write-Output "Taken away: $($runtime.Name -join ', ')"

node "$PSScriptRoot/check.ts"
pnpm test:host
