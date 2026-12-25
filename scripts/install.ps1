# Installs Hexcomb on Windows, or updates it. In PowerShell:
#
#   irm https://16xlabs.com/hexcomb.ps1 | iex
#
# In Command Prompt:
#
#   powershell -c "irm https://16xlabs.com/hexcomb.ps1 | iex"
#
# It downloads the program for this computer from GitHub, checks it, and puts it in your own programs folder.
# It never needs administrator rights. Source: https://github.com/engrmnaveed/hexcomb/blob/main/scripts/install.ps1
#
# With options:  & ([scriptblock]::Create((irm https://16xlabs.com/hexcomb.ps1))) -Uninstall
param(
    [string]$Version,   # Install this version, such as 0.1.0, instead of the latest
    [string]$To,        # Put it here instead of the usual folder
    [switch]$Uninstall  # Remove Hexcomb again
)

# Everything runs from here, so a download that stops halfway does nothing.
function Install-Hexcomb {
    param([string]$Version, [string]$To, [switch]$Uninstall)
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # Drawing progress makes older PowerShell download very slowly.
    if (-not $To) { $To = Join-Path $env:LOCALAPPDATA 'Programs\Hexcomb' }
    $To = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($To).TrimEnd('\')
    $exe = Join-Path $To 'hexcomb.exe'
    $short = Join-Path $To 'hxc.exe'
    # Windows' own functions do this, because the commands for it are missing when Command Prompt was started from a
    # newer PowerShell.
    function Get-Sum([string]$File) {
        $stream = [IO.File]::Open($File, 'Open', 'Read', 'Read, Delete')
        try { [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($stream)) -replace '-', '' }
        finally { $stream.Dispose() }
    }
    # The short name is a second name for the very same file. Anything else called hxc belongs to someone else.
    $ours = (Test-Path $short) -and (Test-Path $exe) -and (Get-Sum $short) -eq (Get-Sum $exe)

    # The user's own PATH, with names such as %USERPROFILE% left as they are.
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    $kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
    $folders = $path -split ';'
    function Save-Path([string]$New) {
        $key.SetValue('Path', $New, $kind)
        # This also tells Windows, so that new windows know about it.
        [Environment]::SetEnvironmentVariable('HexcombInstaller', '1', 'User')
        [Environment]::SetEnvironmentVariable('HexcombInstaller', $null, 'User')
    }

    if ($Uninstall) {
        if ($ours) { Remove-Item $short }
        if (Test-Path $exe) {
            Remove-Item $exe
            Write-Host "Removed $exe"
            if (-not (Get-ChildItem $To -Force)) { Remove-Item $To }
        }
        else { Write-Host "Hexcomb is not in $To" }
        if ($folders -contains $To) {
            # Everything else stays exactly as it is, even an empty entry.
            $us = [regex]::Escape($To)
            Save-Path ($path -replace "(?<=^|;)$us;", '' -replace ";?(?<=^|;)$us$", '')
            Write-Host 'Took it out of your PATH'
        }
        $notes = Join-Path $env:LOCALAPPDATA 'Hexcomb'
        # Hexcomb had downloaded these by itself, so it also takes them away again.
        foreach ($part in 'grammars', 'tools') {
            $folder = Join-Path $notes $part
            if (Test-Path $folder) {
                Remove-Item $folder -Recurse -Force
                Write-Host "Removed the $part in $notes"
            }
        }
        if (Test-Path $notes) { Write-Host "Your review marks and comments are still in $notes" }
        return
    }

    # This program may run in emulation, so ask about the computer and not about the program.
    $cpu = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITECTURE', 'Machine')
    $target = switch ($cpu) {
        'AMD64' { 'x86_64-pc-windows-msvc' }
        'ARM64' { 'aarch64-pc-windows-msvc' }
        default { throw "Hexcomb was not installed: there is no ready-made version for a $cpu processor." }
    }
    $Version = $Version -replace '^v', ''
    if ($Version -and $Version -notmatch '^[0-9A-Za-z.-]+$') { throw "Hexcomb was not installed: $Version is not a version." }
    # HEXCOMB_FROM is for testing the installer before a release.
    $from = if ($env:HEXCOMB_FROM) { $env:HEXCOMB_FROM } else { 'https://github.com/engrmnaveed/hexcomb/releases' }
    $from = if ($Version) { "$from/download/v$Version" } else { "$from/latest/download" }
    $file = "hexcomb-$target.zip"

    $temp = Join-Path ([IO.Path]::GetTempPath()) "hexcomb-$([guid]::NewGuid())"
    New-Item -ItemType Directory $temp | Out-Null
    try {
        Write-Host "Downloading Hexcomb $(if ($Version) { $Version } else { '(latest version)' }) for $target"
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072 # TLS 1.2
        foreach ($f in $file, "$file.sha256") {
            try { Invoke-WebRequest "$from/$f" -OutFile (Join-Path $temp $f) -UseBasicParsing }
            catch { throw "Hexcomb was not installed: $from/$f could not be downloaded." }
        }
        $want = ((Get-Content (Join-Path $temp "$file.sha256") -Raw) -split '\s+')[0]
        $got = Get-Sum (Join-Path $temp $file)
        if ($want -ne $got) { throw 'Hexcomb was not installed: the download is damaged. Please try again.' }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory((Join-Path $temp $file), (Join-Path $temp 'new'))
        $new = Join-Path $temp 'new\hexcomb.exe'
        $is = & $new --version
        if ($LASTEXITCODE -ne 0) { throw "Hexcomb was not installed: the program doesn't run on this computer." }

        New-Item -ItemType Directory $To -Force | Out-Null
        # Windows can't replace a program that is running, but it can move it aside.
        Get-ChildItem $To -Filter 'hexcomb.old-*' | Remove-Item -ErrorAction SilentlyContinue
        foreach ($f in @($exe) + @($short | Where-Object { $ours })) {
            if (Test-Path $f) { Move-Item $f (Join-Path $To "hexcomb.old-$([guid]::NewGuid())") }
        }
        Copy-Item $new $exe
        Get-ChildItem $To -Filter 'hexcomb.old-*' | Remove-Item -ErrorAction SilentlyContinue
        Write-Host "Installed $is in $To"
        $start = 'hexcomb'
        if ((Test-Path $short) -or (Get-Command hxc -ErrorAction SilentlyContinue)) {
            Write-Host 'Note: hxc, the short name for Hexcomb, already means something else here, so it was left alone.'
        }
        else {
            try { New-Item -ItemType HardLink -Path $short -Target $exe | Out-Null; $start = 'hexcomb, or hxc for short' } catch { }
        }
    }
    finally { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }

    if ($folders -notcontains $To) {
        Save-Path $(if ($path -eq '') { $To } elseif ($path.EndsWith(';')) { "$path$To;" } else { "$path;$To" })
        Write-Host 'Added it to your PATH'
    }
    if (($env:Path -split ';') -notcontains $To) { $env:Path = "$env:Path;$To" }

    $first = Get-Command hexcomb -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($first -and $first.Source -ne $exe) { Write-Host "Note: another copy at $($first.Source) may start instead of this one." }
    $git = Get-Command git -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $git) { Write-Host 'Note: Hexcomb needs Git 2.38 or newer, and Git is not installed yet: https://git-scm.com/download/win' }
    elseif ((& $git.Source --version) -match '(\d+)\.(\d+)' -and [version]"$($Matches[1]).$($Matches[2])" -lt [version]'2.38') {
        Write-Host "Note: Hexcomb needs Git 2.38 or newer. This computer has $($Matches[0])."
    }
    Write-Host "`nTo start, go to a project and run: $start"
}
Install-Hexcomb -Version $Version -To $To -Uninstall:$Uninstall
