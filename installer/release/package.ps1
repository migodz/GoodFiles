# Makes what a release consists of: the package, release.json and the installer. Signs with the
# private key in GOODFILES_SIGNING_KEY.
param(
  # goodfiles-release.exe
  [Parameter(Mandatory)][string]$Tool,
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory)][string]$Application,
  [Parameter(Mandatory)][string]$Setup,
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$name = "GoodFiles-$Version-x64"
$notes = "https://github.com/migodz/GoodFiles/releases/tag/v$Version"
& $Tool pack --version $Version --folder $Application --out $Out --notes $notes
$signed = & $Tool sign --manifest "$Out/$name.json" --out "$Out/release.json"
# `bundle` refuses a setup program that does not trust this key.
$key = ($signed | Select-String '^public key: (\w+)$').Matches.Groups[1].Value
$files = '--release', "$Out/release.json", '--package', "$Out/$name.pkg", '--key', $key
& $Tool verify @files
& $Tool bundle --setup $Setup @files --out "$Out/$name-setup.exe"
# Its text is in release.json.
Remove-Item "$Out/$name.json"
