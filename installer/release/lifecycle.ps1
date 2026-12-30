# Installs, starts, updates, restores and removes the real programs, as a user of --silent
# does, and fails when Windows is not as it was before. Changes the computer it runs on.
param(
  [Parameter(Mandatory)][string]$Setup,
  # Installers of newer versions, see test-versions.ps1: one that must be taken back, and one
  # that works.
  [string]$Broken,
  [string]$Newer,
  # For a picture of the installed application.
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
if ($env:CI -ne 'true') { throw 'Runs only in continuous integration.' }
. "$PSScriptRoot/capture.ps1"

$root = "$env:LOCALAPPDATA\Programs\GoodFiles"
$launcher = "$root\goodfiles.exe"
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\GoodFiles'
$startMenu = [Environment]::GetFolderPath('Programs')
$desktop = [Environment]::GetFolderPath('Desktop')
$port = 9333
# Tells whether the application has loaded its page.
$env:GOODFILES_BROWSER_ARGUMENTS = "--remote-debugging-port=$port"
# With this the stand-in acts as the application.
$env:GF_LOG = "$env:RUNNER_TEMP\stand-in.log"

function Assert([bool]$Condition, [string]$Message) {
  if (-not $Condition) { throw $Message }
}

function Wait-Until([string]$What, [int]$Seconds, [scriptblock]$Test) {
  $limit = [DateTime]::UtcNow.AddSeconds($Seconds)
  while ($true) {
    $found = try { & $Test } catch { $null }
    if ($found) { return }
    if ([DateTime]::UtcNow -gt $limit) { throw "Not within $Seconds seconds: $What" }
    Start-Sleep -Milliseconds 200
  }
}

# Waits for the program, but not for those that it starts, and returns the seconds it took.
function Invoke-Program([string]$Program, [string[]]$Arguments = @()) {
  $options = @{ FilePath = $Program; PassThru = $true }
  if ($Arguments) { $options.ArgumentList = $Arguments }
  $since = [Diagnostics.Stopwatch]::StartNew()
  $process = Start-Process @options
  # Without it the exit code is lost.
  $null = $process.Handle
  $ended = $process.WaitForExit(300000)
  $seconds = [Math]::Round($since.Elapsed.TotalSeconds, 1)
  Assert $ended "$Program $Arguments does not end"
  Write-Host "$(Split-Path $Program -Leaf) ${Arguments}: $($process.ExitCode) ($seconds s)"
  Assert ($process.ExitCode -eq 0) "$Program ended with $($process.ExitCode), see installer/README.md"
  $seconds
}

function Get-VersionOf([string]$Installer) {
  (Split-Path $Installer -Leaf) -replace '^GoodFiles-(.+)-x64-setup\.exe$', '$1'
}

function Get-State { Get-Content "$root\state.json" -Raw | ConvertFrom-Json }

function Assert-Installed([string]$Version) {
  $folder = "$root\versions\$Version"
  $release = Get-Content "$folder\release.json" -Raw | ConvertFrom-Json
  $files = ($release.manifest | ConvertFrom-Json).files
  $expected = @($files.path) + 'release.json' | Sort-Object
  $found = Get-ChildItem $folder -Recurse -File -Force |
    ForEach-Object { [IO.Path]::GetRelativePath($folder, $_.FullName).Replace('\', '/') } | Sort-Object
  Assert (($expected -join '|') -eq ($found -join '|')) "$folder has other files than its release"
  foreach ($file in $files) {
    $hash = (Get-FileHash "$folder\$($file.path)" -Algorithm SHA256).Hash
    Assert ($hash -eq $file.sha256) "$($file.path) differs from its release"
  }
  $own = (Get-FileHash $launcher).Hash
  Assert ($own -eq (Get-FileHash "$folder\launcher\goodfiles.exe").Hash) 'The launcher differs'

  $uninstaller = "$root\uninstall.exe"
  Assert (Test-Path $uninstaller) 'The uninstaller is missing'
  $values = Get-ItemProperty $entry
  $wanted = @{
    DisplayName = 'GoodFiles'; DisplayVersion = $Version; InstallLocation = $root
    DisplayIcon = $launcher; UninstallString = "`"$uninstaller`""
    QuietUninstallString = "`"$uninstaller`" --silent"
  }
  foreach ($name in $wanted.Keys) {
    Assert ($values.$name -eq $wanted[$name]) "The registry has $name = $($values.$name)"
  }
  $shell = New-Object -ComObject WScript.Shell
  foreach ($place in $startMenu, $desktop) {
    Assert (Test-Path "$place\GoodFiles.lnk") "$place has no shortcut"
    $target = $shell.CreateShortcut("$place\GoodFiles.lnk").TargetPath
    Assert ($target -eq $launcher) "The shortcut in $place leads to $target"
  }
}

function Get-Application([string]$Version) {
  Get-Process goodfiles -ErrorAction Ignore |
    Where-Object Path -eq "$root\versions\$Version\goodfiles.exe" | Select-Object -First 1
}

# Only the real application has a page.
function Wait-Application([string]$Version) {
  Wait-Until "$Version runs" 30 { Get-Application $Version }
  if (Test-Path "$root\versions\$Version\what") { return }
  Wait-Until 'the application loads its page' 60 {
    (Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 5).url -like 'https://app.goodfiles.example/*'
  }
}

# Everything of the user that an application can leave behind, one line each.
function Get-Snapshot {
  # Shortcuts, also on the taskbar.
  $pinned = "$env:APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned"
  Get-ChildItem $startMenu, $desktop, $pinned -Recurse -Force -ErrorAction Ignore | ForEach-Object FullName

  # New folders for data, and whatever has the name. Direct3D keeps its cache for all programs.
  # The uninstaller cannot remove its own running file, see installer/README.md.
  $folders = $env:LOCALAPPDATA, "$env:LOCALAPPDATA\Programs", $env:APPDATA
  @(
    Get-ChildItem $folders -Force -ErrorAction Ignore | ForEach-Object FullName
    Get-ChildItem $env:USERPROFILE -Filter *goodfiles* -Recurse -Depth 5 -Force -ErrorAction Ignore |
      ForEach-Object FullName
  ) -notmatch '\\Local\\(D3DSCache$|Temp\\goodfiles-uninstall-)'

  # Every place where programs register, and whatever names the application anywhere else.
  # Windows itself notes which programs have run in the keys that are left out, and may install
  # one of its own packages at any time, such as Windows Security.
  $packages = '\\AppX\w+|\\\.all$|\\windowsdefender$|\\PackagedApps '
  @(
    foreach ($key in 'HKCU:\Software', 'HKCU:\Software\Classes') {
      Get-ChildItem $key -ErrorAction Ignore | ForEach-Object Name
    }
  ) -notmatch $packages
  $current = 'HKCU\Software\Microsoft\Windows\CurrentVersion'
  $searches = @(
    @('HKCU', '/f', 'goodfiles'), @('HKCU\Environment'), @('HKCU\Software\RegisteredApplications'),
    @("$current\Uninstall"), @("$current\Run"), @("$current\RunOnce"), @("$current\App Paths")
  )
  $notes = '\\Local Settings\\Software\\Microsoft\\Windows\\Shell\\MuiCache|\\AppCompatFlags\\|\\Explorer\\FeatureUsage\\'
  foreach ($search in $searches) {
    $key = ''
    foreach ($line in reg.exe query @search /s 2>$null) {
      if ($line -like 'HKEY_*') { $key = $line }
      if ($line -match '^(HKEY_| {4})' -and $key -notmatch $notes) {
        "$key : $($line.Trim())" | Where-Object { $_ -notmatch "$packages|RegisteredApplications : AppX" }
      }
    }
  }
  # Finds nothing on most computers, which is no failure of this script.
  $global:LASTEXITCODE = 0

  Get-ScheduledTask | Where-Object {
    "$($_.TaskPath)$($_.TaskName) $($_.Actions.Execute) $($_.Actions.Arguments)" -match 'goodfiles'
  } | ForEach-Object { "Task $($_.TaskPath)$($_.TaskName)" }
  cmdkey.exe /list | Select-String 'goodfiles' | ForEach-Object { "Credential $($_.Line.Trim())" }
  Get-Process | Where-Object Path -like "$env:USERPROFILE\*goodfiles*" | ForEach-Object { "Process $($_.Path)" }
}

function Get-Megabytes([long]$Bytes) { [Math]::Round($Bytes / 1MB, 1) }

$null = New-Item -ItemType Directory $Out -Force
$Out = Convert-Path $Out
$Setup = Convert-Path $Setup
Assert (-not (Test-Path $root) -and -not (Test-Path $entry)) 'GoodFiles is installed on this computer'
$before = @(Get-Snapshot | Sort-Object -Unique)
$rows = [ordered]@{ 'Size of the installer (MB)' = Get-Megabytes (Get-Item $Setup).Length }

# What is published has none of the options for tests.
$refused = Start-Process $Setup '--simulate', 'install' -PassThru -Wait
Assert ($refused.ExitCode -eq 2) "--simulate ended with $($refused.ExitCode)"

$version = Get-VersionOf $Setup
$rows['Installation (s)'] = Invoke-Program $Setup '--silent'
Assert-Installed $version
$size = (Get-ChildItem $root -Recurse -File | Measure-Object Length -Sum).Sum
$rows['Size of the installation (MB)'] = Get-Megabytes $size
$null = Invoke-Program $launcher
Wait-Application $version
Save-Window (Get-Application $version) "$Out\application.png"

if ($Broken) {
  $next = Get-VersionOf $Broken
  # Also closes the application.
  $null = Invoke-Program $Broken '--silent'
  Assert-Installed $next
  $state = Get-State
  Assert ($state.current -eq $version -and $state.next -eq $next) "After the update: $state"
  $null = Invoke-Program $launcher
  $state = Get-State
  Assert ($state.failed.version -eq $next) "$next was not tried: $state"
  Assert ($state.current -eq $version -and -not $state.next -and -not $state.trial) "Not restored: $state"
  Wait-Application $version
}

if ($Newer) {
  $next = Get-VersionOf $Newer
  $rows['Update (s)'] = Invoke-Program $Newer '--silent'
  Assert-Installed $next
  # Ends as soon as the new version has called confirm_start.
  $rows['First start after the update (s)'] = Invoke-Program $launcher
  $state = Get-State
  Assert ($state.current -eq $next -and -not $state.trial -and -not $state.failed) "Not updated: $state"
  Wait-Application $next
}

# As Windows does it, while the application runs.
$command = (Get-ItemProperty $entry).QuietUninstallString
Assert ($command -match '^"(.+)" (.+)$') "QuietUninstallString is $command"
$rows['Removal (s)'] = Invoke-Program $Matches[1] $Matches[2], '--delete-data'

# Processes of WebView2 end a moment after the application.
$limit = [DateTime]::UtcNow.AddSeconds(15)
do {
  $after = @(Get-Snapshot | Sort-Object -Unique)
  $changes = @($after | Where-Object { $_ -notin $before } | ForEach-Object { "left behind: $_" }) +
    @($before | Where-Object { $_ -notin $after } | ForEach-Object { "gone: $_" })
} while ($changes -and [DateTime]::UtcNow -lt $limit)

$table = @("### GoodFiles $version", '', '| | |', '| --- | ---: |') +
  $rows.GetEnumerator().ForEach({ "| $($_.Key) | $($_.Value) |" }) + ''
$table | Tee-Object -FilePath $env:GITHUB_STEP_SUMMARY -Append | Out-Host
if ($changes) { throw "Windows is not as it was before:`n$($changes -join "`n")" }
