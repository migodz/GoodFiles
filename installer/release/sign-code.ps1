# Signs programs for Windows, and fails unless every one of them has a valid signature then.
param([Parameter(Mandatory)][string[]]$Files)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

# The command that signs belongs here once the way of signing is decided, see
# installer/README.md. Until then the check below refuses every program.

foreach ($file in $Files) {
  $signature = Get-AuthenticodeSignature -LiteralPath $file
  if ($signature.Status -ne 'Valid') {
    throw "${file}: $($signature.Status). Programs without a valid signature are not released."
  }
  # Without it the signature ends with the certificate.
  if (-not $signature.TimeStamperCertificate) { throw "${file}: the signature has no time stamp" }
}
