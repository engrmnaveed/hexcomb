# Tries the Windows installer the way people use it, with the packages in dist/ served from this computer.
#
#   scripts/check-install.ps1 -From http://127.0.0.1:8000
#
# It works in a folder of its own and puts the user's PATH back as it was. scripts/serve.sh serves the packages.
param([Parameter(Mandatory)][string]$From)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$work = Join-Path ([IO.Path]::GetTempPath()) "hexcomb-check-$([guid]::NewGuid())"
$to = Join-Path $work 'my tools'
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

    $env:HEXCOMB_SHOW = 'always'
    $said = Invoke-Installer
    Assert 'shows what happens' ($said -match '(?s)Your computer: .*Downloaded Hexcomb.*Checked that.* is ready.*hxc') $said
    Assert 'says that nothing new came' ($said -match 'you had it already') $said
    $said = Get-Failure { Invoke-Installer -Source "$From/damaged" }
    Assert 'refuses a damaged download with the display too' ($said -match 'damaged') $said
    $env:HEXCOMB_SHOW = $null

    # Only where nobody uses Hexcomb, as on a test machine.
    $notes = Join-Path $env:LOCALAPPDATA 'Hexcomb'
    $try = -not (Test-Path $notes)
    if ($try) {
        New-Item -ItemType Directory (Join-Path $notes 'grammars\1') -Force | Out-Null
        New-Item -ItemType Directory (Join-Path $notes 'tools\python-1.0.0') -Force | Out-Null
        Set-Content (Join-Path $notes 'marks.json') 'x'
    }
    $said = Invoke-Installer @{ Uninstall = $true }
    if ($try) {
        $gone = -not (Test-Path (Join-Path $notes 'grammars')) -and -not (Test-Path (Join-Path $notes 'tools'))
        Assert 'removes what it downloaded and keeps review marks' ($gone -and (Test-Path (Join-Path $notes 'marks.json'))) $said
        Remove-Item $notes -Recurse
    }
    Assert 'removes itself' (-not (Test-Path $exe) -and -not (Test-Path $short)) $said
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

    # The command people paste. Without options it uses the usual folder, so only an unused one is tried.
    if (-not (Test-Path (Join-Path $env:LOCALAPPDATA 'Programs\Hexcomb'))) {
        $env:HEXCOMB_FROM = $From
        $said = cmd /c "powershell -NoProfile -ExecutionPolicy Bypass -c `"irm $From/scripts/install.ps1 | iex`"" | Out-String
        $usual = Join-Path $env:LOCALAPPDATA 'Programs\Hexcomb\hexcomb.exe'
        Assert 'works from Command Prompt' ((& $usual --version) -eq $is) $said
        $to = Split-Path $usual
        $said = Invoke-Installer @{ Uninstall = $true }
        Assert 'leaves nothing behind' (-not (Test-Path $to) -and (Read-UserPath) -ceq $original) $said
    }
    Write-Host 'The installer works'
}
finally {
    if ((Read-UserPath) -cne $original) { Write-UserPath $original }
    $env:HEXCOMB_FROM = $null
    $env:HEXCOMB_SHOW = $null
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
