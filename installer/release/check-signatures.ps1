# Fails unless every one of these programs has a valid signature with a time stamp, and all have
# the same publisher. goodfiles.exe and goodfiles-elevated.exe refuse to work together otherwise.
param([Parameter(Mandatory)][string[]]$Files)
$ErrorActionPreference = 'Stop'

$publishers = foreach ($file in $Files) {
  $signature = Get-AuthenticodeSignature -LiteralPath $file
  if ($signature.Status -ne 'Valid') {
    throw "${file}: $($signature.Status). Programs without a valid signature are not released."
  }
  # Without it the signature ends with the certificate.
  if (-not $signature.TimeStamperCertificate) { throw "${file}: the signature has no time stamp" }
  # The programs compare the same: a renewed certificate keeps its subject and its root.
  $chain = [Security.Cryptography.X509Certificates.X509Chain]::new()
  $chain.ChainPolicy.RevocationMode = 'NoCheck'
  $null = $chain.Build($signature.SignerCertificate)
  "$($signature.SignerCertificate.Subject), root $($chain.ChainElements[-1].Certificate.Thumbprint)"
}
$different = @($publishers | Select-Object -Unique)
if ($different.Count -ne 1) { throw "The programs have different publishers:`n$($different -join "`n")" }
Write-Output "$($Files.Count) programs signed by $different"
