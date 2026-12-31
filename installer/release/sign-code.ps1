# Signs programs for Windows. The check is in check-signatures.ps1.
param([Parameter(Mandatory)][string[]]$Files)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

# TODO: the command that signs $Files, with a time stamp, once the way of signing is decided.
throw "No way to sign programs is set up, see installer/README.md. Not signed: $Files"
