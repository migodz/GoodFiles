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
  [Parameter(Mandatory)][string]$Out,
  # Fails when the application is not ready for updates, instead of only telling.
  [switch]$Release
)
$ErrorActionPreference = 'Stop'

$first = [semver]$Version
$versions = @{
  first  = $Version
  broken = "$($first.Major).$($first.Minor).$($first.Patch + 1)"
  newer  = "$($first.Major).$($first.Minor).$($first.Patch + 2)"
}
# TODO: without the stand-in for `newer` once the application calls confirm_start. Until then the
# launcher takes back every update to it.
git -C $PSScriptRoot grep -qF 'confirm_start(' -- ':/crates/app'
if ($LASTEXITCODE -gt 1) { throw "git grep ended with $LASTEXITCODE" }
$confirms = $LASTEXITCODE -eq 0
$global:LASTEXITCODE = 0
if (-not $confirms) {
  $problem = 'The application does not call confirm_start: every update to it would be taken back.'
  if ($Release) { throw $problem }
  Write-Output "::warning::$problem"
}

# A signature changes the end of a program and its header, so the tests have one as well. Windows
# does not trust it: nothing made here passes for a release.
$certificate = New-SelfSignedCertificate -Subject 'CN=GoodFiles test' -Type CodeSigningCert `
  -CertStoreLocation Cert:\CurrentUser\My
function Set-Signature([string]$File) {
  $signed = Set-AuthenticodeSignature $File $certificate -HashAlgorithm SHA256
  if ($signed.SignerCertificate.Thumbprint -ne $certificate.Thumbprint) { throw "${File}: $($signed.StatusMessage)" }
}

try {
  Set-Signature "$Programs/goodfiles-setup.exe"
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
    Set-Signature "$Out/$name/GoodFiles-$($versions[$name])-x64-setup.exe"
    Remove-Item $folder -Recurse
  }
} finally {
  Remove-Item "Cert:\CurrentUser\My\$($certificate.Thumbprint)" -DeleteKey
}
