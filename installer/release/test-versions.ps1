# Packages three versions for lifecycle.ps1 from one build:
#
#   first   the application
#   broken  a newer version whose program ends with an error
#   newer   a still newer version that works
param(
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory)][string]$Application,
  # Folder with the built programs.
  [Parameter(Mandatory)][string]$Programs,
  # A test of gf-setup that acts as the application, see crates/setup/tests.
  [Parameter(Mandatory)][string]$StandIn,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'

$first = [semver]$Version
$versions = @{
  first  = $Version
  broken = "$($first.Major).$($first.Minor).$($first.Patch + 1)"
  newer  = "$($first.Major).$($first.Minor).$($first.Patch + 2)"
}
# TODO: remove the condition once the application calls confirm_start. Until then the launcher
# would take back every update to it.
git -C $PSScriptRoot grep -q confirm_start -- ':/crates/app'
$confirms = $LASTEXITCODE -eq 0
$global:LASTEXITCODE = 0

foreach ($name in 'first', 'broken', 'newer') {
  $folder = "$Out/$name-files"
  Copy-Item $Application $folder -Recurse
  $acts = switch ($name) {
    'broken' { 'fails' }
    'newer' { if (-not $confirms) { 'stays' } }
  }
  if ($acts) {
    Copy-Item $StandIn "$folder/goodfiles.exe"
    Set-Content "$folder/what" $acts -NoNewline
  }
  Write-Output "$name $($versions[$name]): $($acts ? "stand-in that $acts" : 'the application')"
  & "$PSScriptRoot/package.ps1" -Tool "$Programs/goodfiles-release.exe" -Version $versions[$name] `
    -Application $folder -Setup "$Programs/goodfiles-setup.exe" -Out "$Out/$name"
  Remove-Item $folder -Recurse
}
