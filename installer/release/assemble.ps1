# Puts together the folder that a version consists of: programs, interface, launcher, licences.
param(
  # Folder with the built programs.
  [Parameter(Mandatory)][string]$Programs,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Resolve-Path "$PSScriptRoot/../.."

$null = New-Item -ItemType Directory $Out, "$Out/launcher"
# Programs that later modules add come along by themselves.
$apart = 'goodfiles-launcher.exe', 'goodfiles-release.exe', 'goodfiles-setup.exe'
Get-ChildItem "$Programs/goodfiles*.exe" -Exclude $apart | Copy-Item -Destination $Out
Copy-Item "$Programs/goodfiles-launcher.exe" "$Out/launcher/goodfiles.exe"
Copy-Item "$root/ui/app/dist" "$Out/ui" -Recurse
Copy-Item "$root/LICENSE" "$Out/LICENSE.txt"

# TODO: without the condition once claude/release-licenses is merged.
$licenses = "$root/installer/licenses/generate.ts"
if (Test-Path $licenses) {
  node $licenses --out $Out --application $Out
  # The page with the licences reads this one without a connection.
  Move-Item "$Out/licenses.json" "$Out/ui/licenses.json"
} else {
  Write-Output '::warning::The licences of the dependencies are missing from the package.'
}

$needed = @('goodfiles.exe', 'goodfiles-worker.exe', 'ui/index.html')
if (Test-Path $licenses) { $needed += 'ui/licenses.json', 'THIRD-PARTY-NOTICES.txt' }
foreach ($file in $needed) {
  if (-not (Test-Path "$Out/$file")) { throw "$file is missing" }
}
# Build servers have the runtime of Visual C++, other computers may not.
foreach ($file in Get-ChildItem "$Out/*.exe", "$Out/launcher/*.exe", "$Programs/goodfiles-setup.exe") {
  $text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($file))
  if ($text -match '(?i)(vcruntime|msvcp)140\w*\.dll') { throw "$($file.Name) needs $($Matches[0])" }
}
