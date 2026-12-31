# Puts the trial together: a folder that runs from anywhere, without an installation.
param(
  # Folder with the built programs.
  [Parameter(Mandatory)][string]$Programs,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$root = Resolve-Path "$PSScriptRoot/../.."

$null = New-Item -ItemType Directory $Out
Copy-Item "$Programs/goodfiles.exe", "$Programs/goodfiles-worker.exe" $Out
Copy-Item "$root/ui/app/dist" "$Out/ui" -Recurse
Copy-Item "$root/LICENSE" "$Out/LICENSE.txt"
node "$root/installer/licenses/generate.ts" --out $Out --application $Out
# The page with the licences reads this one.
Move-Item "$Out/licenses.json" "$Out/ui/licenses.json"

# The commit tells which state somebody tried.
$commit = git -C $root log -1 --format='%h' HEAD
$text = Get-Content "$PSScriptRoot/readme.zh-CN.txt" -Raw
$text = $text.Replace('{version}', "$(Get-Date -Format yyyy-MM-dd)（$commit）")
Set-Content "$Out/使用说明.txt" $text -Encoding utf8BOM -NoNewline

# Build servers have the runtime of Visual C++, other computers may not.
foreach ($file in Get-ChildItem "$Out/*.exe") {
  $content = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($file))
  if ($content -match '(?i)(vcruntime|msvcp)140\w*\.dll') { throw "$($file.Name) needs $($Matches[0])" }
}
