# Installs, starts, updates, restores and removes the real programs, as a user of --silent
# does, and fails when Windows is not as it was before. Changes the computer it runs on. Needs
# as-user.ps1, so that whatever only an administrator may do fails here.
param(
  [Parameter(Mandatory)][string]$Setup,
  # goodfiles-setup.exe as it was before it got a package. The uninstaller must be the same.
  [Parameter(Mandatory)][string]$Bare,
  # Installers of newer versions, see test-versions.ps1: one that must be taken back, and one
  # that works.
  [string]$Broken,
  [string]$Newer,
  # Installs into this new folder, after others have put their files there.
  [string]$Folder,
  # For a picture of the installed application.
  [Parameter(Mandatory)][string]$Out
)
$ErrorActionPreference = 'Stop'
if ($env:CI -ne 'true') { throw 'Runs only in continuous integration.' }
$user = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if ($user.IsInRole('Administrators')) { throw 'Runs only with as-user.ps1.' }
. "$PSScriptRoot/pictures.ps1"

$root = $Folder ? "$Folder\GoodFiles" : "$env:LOCALAPPDATA\Programs\GoodFiles"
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
  $same = (Get-FileHash $uninstaller).Hash -eq (Get-FileHash $Bare).Hash
  Assert $same 'The uninstaller is not the setup program, byte for byte'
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

# What Windows may add at any time: its own packages, such as Windows Security. Never GoodFiles.
filter Skip-Packages {
  if ($_ -match 'goodfiles' -or $_ -notmatch '\\AppX\w+|: AppX|\\\.all$|\\windowsdefender$|\\PackagedApps ') { $_ }
}

# Everything that an application can leave behind, for this user or for all, one line each.
function Get-Snapshot {
  # Shortcuts, also on the taskbar, and the files of others, with their content.
  $pinned = "$env:APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned"
  $forAll = 'CommonPrograms', 'CommonDesktopDirectory' | ForEach-Object { [Environment]::GetFolderPath($_) }
  $places = @($startMenu, $desktop, $pinned) + $forAll + $Folder | Where-Object { $_ }
  Get-ChildItem $places -Recurse -Force -ErrorAction Ignore | ForEach-Object {
    "$($_.FullName) $((Get-FileHash -LiteralPath $_.FullName -ErrorAction Ignore).Hash)"
  }

  # New folders for data and programs, and whatever has the name. Direct3D keeps its cache for
  # all programs. The uninstaller cannot remove its own running file, see installer/README.md.
  $machine = $env:ProgramFiles, ${env:ProgramFiles(x86)}, $env:ProgramData
  $folders = @($env:LOCALAPPDATA, "$env:LOCALAPPDATA\Programs", $env:APPDATA, "$env:SystemDrive\") + $machine
  @(
    Get-ChildItem $folders -Force -ErrorAction Ignore
    Get-ChildItem $env:USERPROFILE -Filter *goodfiles* -Recurse -Depth 5 -Force -ErrorAction Ignore
    Get-ChildItem $machine -Filter *goodfiles* -Recurse -Depth 2 -Force -ErrorAction Ignore
  ).FullName -notmatch '\\Local\\(D3DSCache$|Temp\\goodfiles-uninstall-)'

  # Every place where programs register, and whatever names the application anywhere else of the
  # user. To search everything of the computer would take two minutes.
  $keys = 'HKCU:\Software', 'HKCU:\Software\Classes', 'HKLM:\Software', 'HKLM:\Software\Classes',
    'HKLM:\Software\WOW6432Node'
  Get-ChildItem $keys -ErrorAction Ignore | ForEach-Object Name | Skip-Packages
  $searches = @(@('HKCU', '/f', 'goodfiles'), @('HKCU\Environment'))
  $current = 'Software\Microsoft\Windows\CurrentVersion'
  foreach ($key in 'Software\RegisteredApplications', "$current\Uninstall", "$current\Run",
    "$current\RunOnce", "$current\App Paths") {
    $searches += @(@("HKCU\$key"), @("HKLM\$key", '/f', 'goodfiles'))
  }
  # Windows notes there which programs have run.
  $notes = '\\Local Settings\\Software\\Microsoft\\Windows\\Shell\\MuiCache|\\AppCompatFlags\\|\\Explorer\\FeatureUsage\\'
  foreach ($search in $searches) {
    $key = ''
    foreach ($line in reg.exe query @search /s 2>$null) {
      if ($line -like 'HKEY_*') { $key = $line }
      if ($line -match '^(HKEY_| {4})' -and $key -notmatch $notes) { "$key : $($line.Trim())" | Skip-Packages }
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
$options = @('--silent')
if ($Folder) {
  # Names that GoodFiles uses too, and shortcuts that lead there.
  foreach ($file in 'notes.txt', 'state.json', 'uninstall.exe', 'versions\3.11.4\python.exe') {
    $null = New-Item "$Folder\$file" -Value "of others: $file" -Force
  }
  $shell = New-Object -ComObject WScript.Shell
  foreach ($place in $startMenu, $desktop) {
    $shortcut = $shell.CreateShortcut("$place\Of others.lnk")
    $shortcut.TargetPath = "$Folder\uninstall.exe"
    $shortcut.Save()
  }
  $options += '--folder', "`"$Folder`""
}
[string[]]$before = Get-Snapshot
$rows = [ordered]@{ 'Size of the installer (MB)' = Get-Megabytes (Get-Item $Setup).Length }

# What is published has none of the options for tests.
$refused = Start-Process $Setup '--simulate', 'install' -PassThru -Wait
Assert ($refused.ExitCode -eq 2) "--simulate ended with $($refused.ExitCode)"

$version = Get-VersionOf $Setup
$rows['Installation (s)'] = Invoke-Program $Setup $options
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
  [string[]]$after = Get-Snapshot
  $changes = @([Linq.Enumerable]::Except($after, $before) | ForEach-Object { "left behind: $_" }) +
    @([Linq.Enumerable]::Except($before, $after) | ForEach-Object { "gone: $_" })
} while ($changes -and [DateTime]::UtcNow -lt $limit)

$table = @("### GoodFiles $version$($Newer ? ', updated' : '')$($Folder ? ', beside other files' : '')", '', '| | |', '| --- | ---: |') +
  $rows.GetEnumerator().ForEach({ "| $($_.Key) | $($_.Value) |" }) + ''
$table | Tee-Object -FilePath $env:GITHUB_STEP_SUMMARY -Append | Out-Host
if ($changes) { throw "Windows is not as it was before:`n$($changes -join "`n")" }
