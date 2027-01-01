# Tries the Windows installer the way people use it, with the packages in dist/ served from this computer.
#
#   scripts/check-install.ps1 -From http://127.0.0.1:8000
#
# It works in a folder of its own, also for what Hexcomb keeps and for the settings of Claude and Codex. Only the user's PATH is the
# real one, and it is put back as it was. scripts/serve.sh serves the packages.
param([Parameter(Mandatory)][string]$From)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
# It installs and removes Hexcomb many times, and the PATH can hold only one.
$used = 'Programs\Hexcomb', 'Hexcomb' | Where-Object { Test-Path (Join-Path $env:LOCALAPPDATA $_) }
if ($used -or (Get-Command hexcomb -ErrorAction SilentlyContinue)) { throw 'Somebody uses Hexcomb on this computer. Run this on a test machine.' }
$work = Join-Path ([IO.Path]::GetTempPath()) "hexcomb-check-$([guid]::NewGuid())"
$to = Join-Path $work 'my tools'
$before = @{}
foreach ($name in 'LOCALAPPDATA', 'APPDATA', 'USERPROFILE', 'CLAUDE_CONFIG_DIR', 'CODEX_HOME', 'CODEX_CLI_PATH') {
    $before[$name] = [Environment]::GetEnvironmentVariable($name)
    $own = Join-Path $work "home\$name"
    if ($name -like '*APPDATA' -or $name -eq 'USERPROFILE') { New-Item -ItemType Directory $own -Force | Out-Null }
    [Environment]::SetEnvironmentVariable($name, $own)
}
function Read-UserPath { [string][Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames') }
function Write-UserPath([string]$Path) { [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true).SetValue('Path', $Path, 'ExpandString') }
$original = Read-UserPath
$script = Invoke-RestMethod "$From/scripts/install.ps1"
function Invoke-Installer([hashtable]$With = @{}, [string]$Source = $From) {
    $env:HEXCOMB_FROM = $Source
    & ([scriptblock]::Create($script)) -To $to @With 6>&1 | Out-String
}
function Assert($What, $Good, $Said) {
    if ($Good) { Write-Host "  ok    $What" } else { Write-Host "  FAIL  $What`n$Said"; throw $What }
}
function Get-Failure([scriptblock]$Do) { try { & $Do | Out-Null; '' } catch { "$_" } }
$running = @()
# Starts the program for real, in a window that nobody sees. Windows treats its file differently from then on.
function Start-Hexcomb {
    $project = Join-Path $work 'project'
    New-Item -ItemType Directory $project -Force | Out-Null
    $p = Start-Process $exe -ArgumentList "`"$project`"" -WindowStyle Hidden -PassThru
    $script:running += $p
    Start-Sleep -Seconds 1
    if ($p.HasExited) { throw 'the program ended by itself, so this proves nothing' }
}
function Get-Old { @(Get-ChildItem $to -Filter 'hexcomb.*-*' -ErrorAction SilentlyContinue) }

Write-Host "With PowerShell $($PSVersionTable.PSVersion) on $env:PROCESSOR_ARCHITECTURE"
try {
    $said = Invoke-Installer
    $exe = Join-Path $to 'hexcomb.exe'
    $is = & $exe --version
    Assert 'installs, and the program runs' ($is -match '^hexcomb \d') $said
    $short = Join-Path $to 'hxc.exe'
    Assert 'runs by its short name too' ((& $short --version) -eq $is) $said
    Assert 'is on the PATH once' (@((Read-UserPath) -split ';' | Where-Object { $_ -eq $to }).Count -eq 1) $said
    Assert 'can be started right away' ((Get-Command hexcomb).Source -eq $exe) $said

    $lock = [IO.File]::Open($exe, 'Open', 'Read', 'Read, Delete') # As if it were running.
    $said = Invoke-Installer
    $lock.Close()
    Assert 'updates, even while it is in use' ((& $exe --version) -eq $is -and (& $short --version) -eq $is) $said
    Assert 'is still on the PATH only once' (@((Read-UserPath) -split ';' | Where-Object { $_ -eq $to }).Count -eq 1) $said

    $said = Invoke-Installer @{ Version = 'v' + ($is -split ' ')[1] }
    Assert 'installs a chosen version' ((& $exe --version) -eq $is) $said
    $said = Get-Failure { Invoke-Installer -Source "$From/damaged" }
    Assert 'refuses a damaged download' ($said -match 'damaged') $said
    $said = Get-Failure { Invoke-Installer -Source "$From/nowhere" }
    Assert 'says so when a version does not exist' ($said -match 'could not be downloaded') $said
    Assert 'keeps the working program after a failure' ((& $exe --version) -eq $is) $said
    $said = Invoke-Installer -Source "$From/breaks"
    Assert 'tries again when a download breaks off' ($said -match 'Trying again' -and (& $exe --version) -eq $is) $said

    $env:HEXCOMB_SHOW = 'always'
    $said = Invoke-Installer
    Assert 'shows what happens' ($said -match '(?s)Your computer: .*Downloaded Hexcomb.*Checked that.* is ready.*hxc') $said
    Assert 'says that nothing new came' ($said -match 'you had it already') $said
    $said = Get-Failure { Invoke-Installer -Source "$From/damaged" }
    Assert 'refuses a damaged download with the display too' ($said -match 'damaged') $said
    $env:HEXCOMB_SHOW = $null

    # As if the disk were full. This function takes the place of the command that the installer uses.
    function Copy-Item { throw 'there is not enough space on the disk.' }
    $said = Get-Failure { Invoke-Installer }
    Remove-Item function:Copy-Item
    Assert 'keeps the working program if the new one cannot be written' ((& $exe --version) -eq $is -and (& $short --version) -eq $is) $said
    Assert 'says why, and leaves nothing half done' ($said -match 'not installed: there is not enough space' -and -not (Get-Old)) $said

    $notes = Join-Path $env:LOCALAPPDATA 'Hexcomb'
    New-Item -ItemType Directory (Join-Path $notes 'grammars\1') -Force | Out-Null
    New-Item -ItemType Directory (Join-Path $notes 'tools\python-1.0.0') -Force | Out-Null
    Set-Content (Join-Path $notes 'marks.json') 'x'
    $said = Invoke-Installer @{ Uninstall = $true }
    $gone = -not (Test-Path (Join-Path $notes 'grammars')) -and -not (Test-Path (Join-Path $notes 'tools'))
    Assert 'removes what it downloaded and keeps review marks' ($gone -and (Test-Path (Join-Path $notes 'marks.json'))) $said
    Assert 'removes itself' (-not (Test-Path $exe) -and -not (Test-Path $short)) $said

    Invoke-Installer | Out-Null
    Start-Hexcomb
    $said = Invoke-Installer
    Assert 'updates while it runs' ((& $exe --version) -eq $is -and (& $short --version) -eq $is -and (Get-Old)) $said
    $said = Invoke-Installer @{ Uninstall = $true }
    Assert 'leaves nothing of that behind' (-not (Test-Path $to) -and (Read-UserPath) -ceq $original) $said
    Invoke-Installer | Out-Null
    Start-Hexcomb
    $held = Join-Path $notes 'tools\python-1.0.0\ty.exe'
    New-Item -ItemType Directory (Split-Path $held) -Force | Out-Null
    $lock = [IO.File]::Open($held, 'Create', 'Write', 'None') # As if a language's tool were running.
    $env:HEXCOMB_SHOW = 'always'
    $said = Invoke-Installer @{ Uninstall = $true }
    $env:HEXCOMB_SHOW = $null
    $lock.Close()
    Assert 'removes itself while it runs' (-not (Test-Path $to) -and (Read-UserPath) -ceq $original) $said
    Assert 'says what is still in use' ($said -match 'tools.*still in use' -and (Test-Path $held)) $said
    $said = Invoke-Installer @{ Uninstall = $true }
    Assert 'removes the rest the next time' (-not (Test-Path $held)) $said
    $running | Where-Object { -not $_.HasExited } | Stop-Process -Force
    New-Item -ItemType Directory $to -Force | Out-Null
    Set-Content $short 'mine'
    Invoke-Installer | Out-Null
    $said = Invoke-Installer @{ Uninstall = $true }
    Assert 'leaves a hxc that belongs to something else alone' ((Get-Content $short) -eq 'mine' -and -not (Test-Path $exe)) $said
    Assert 'leaves a folder on the PATH while other programs are in it' (@((Read-UserPath) -split ';' | Where-Object { $_ -eq $to }).Count -eq 1) $said
    Remove-Item $short
    $said = Invoke-Installer @{ Uninstall = $true }
    Assert 'leaves the PATH exactly as it was' ((Read-UserPath) -ceq $original) $said
    foreach ($odd in '', 'C:\a', 'C:\a;', '%USERPROFILE%\bin;;C:\b;', ';C:\a') {
        Write-UserPath $odd
        Invoke-Installer | Out-Null
        $there = @((Read-UserPath) -split ';' | Where-Object { $_ -eq $to }).Count
        $said = Invoke-Installer @{ Uninstall = $true }
        Assert "puts back a PATH such as '$odd'" ($there -eq 1 -and (Read-UserPath) -ceq $odd) "it is now '$(Read-UserPath)'"
    }
    Write-UserPath $original

    # The command people paste. Without options it uses the usual folder.
    $env:HEXCOMB_FROM = $From
    $said = cmd /c "powershell -NoProfile -ExecutionPolicy Bypass -c `"irm $From/scripts/install.ps1 | iex`"" | Out-String
    $usual = Join-Path $env:LOCALAPPDATA 'Programs\Hexcomb\hexcomb.exe'
    Assert 'works from Command Prompt' ((& $usual --version) -eq $is) $said
    $to = Split-Path $usual
    $said = Invoke-Installer @{ Uninstall = $true }
    Assert 'leaves nothing behind' (-not (Test-Path $to) -and (Read-UserPath) -ceq $original) $said
    Write-Host 'The installer works'
}
finally {
    if ((Read-UserPath) -cne $original) { Write-UserPath $original }
    $env:HEXCOMB_FROM = $null
    $env:HEXCOMB_SHOW = $null
    foreach ($name in $before.Keys) { [Environment]::SetEnvironmentVariable($name, $before[$name]) }
    $running | Where-Object { -not $_.HasExited } | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 300
    Get-ChildItem ([IO.Path]::GetTempPath()) -Filter 'hexcomb.old-*' | Remove-Item -ErrorAction SilentlyContinue
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
