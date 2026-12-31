# Creates the draft of a release with everything in the folder, and checks what GitHub has
# received. Never publishes: that is up to a person, see installer/README.md.
param(
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory)][string]$Folder
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$tag = "v$Version"
# With two releases of one tag, nobody could tell which one the link leads to.
$list = "repos/$env:GITHUB_REPOSITORY/releases?per_page=100"
$same = gh api $list --jq ".[] | select(.tag_name == `"$tag`") | .html_url"
if ($same) { throw "$tag exists already: $same" }

$sums = Get-ChildItem $Folder -File | ForEach-Object {
  "$((Get-FileHash $_ -Algorithm SHA256).Hash.ToLower())  $($_.Name)"
}
# For `sha256sum --check`, which takes no carriage returns.
[IO.File]::WriteAllText("$(Resolve-Path $Folder)/SHA256SUMS.txt", ($sums -join "`n") + "`n")

$files = Get-ChildItem $Folder -File
$options = '--draft', '--title', "GoodFiles $Version", '--notes', '（发布前填写更新日志。）'
if (([semver]$Version).PreReleaseLabel) { $options += '--prerelease' }
gh release create $tag @options --repo $env:GITHUB_REPOSITORY --target $env:GITHUB_SHA @($files.FullName)

$release = gh api $list --jq ".[] | select(.tag_name == `"$tag`")" | ConvertFrom-Json
if (-not $release.draft) { throw "$tag is not a draft" }
$expected = $files | ForEach-Object { "$($_.Name) sha256:$((Get-FileHash $_).Hash.ToLower())" } | Sort-Object
$received = $release.assets | ForEach-Object { "$($_.name) $($_.digest)" } | Sort-Object
if (Compare-Object $expected $received) { throw "GitHub has received other files:`n$($received -join "`n")" }
"[$tag]($($release.html_url))" | Out-File $env:GITHUB_STEP_SUMMARY -Append
