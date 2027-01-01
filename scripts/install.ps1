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

    # ---- What people see ----
    # Someone who watches a window gets a display with progress. Scripts and logs get a few plain lines.
    # HEXCOMB_SHOW=always is for testing the display where there is no window.
    $forced = $env:HEXCOMB_SHOW -eq 'always'
    $rich = $forced -or ($Host.Name -eq 'ConsoleHost' -and -not [Console]::IsOutputRedirected)
    $state = @{ Named = $Version -replace '^v', ''; Changed = $false; Ready = ''; Notes = @() }
    # This file has only plain letters, because older PowerShell garbles anything else. So these signs are made from numbers.
    # The font of the classic window lacks some that Windows Terminal has.
    $modern = $forced -or $env:WT_SESSION
    $sign = if ($modern) { @{ Logo = [char]0x2B22; Done = [char]0x2713; Bad = [char]0x2717; Full = [char]0x2501; Rest = [char]0x2500 } }
    else { @{ Logo = [char]0x2666; Done = [char]0x221A; Bad = 'x'; Full = [char]0x2588; Rest = [char]0x2591 } }
    $turns = if ($modern) { 0x280B, 0x2819, 0x2839, 0x2838, 0x283C, 0x2834, 0x2826, 0x2827, 0x2807, 0x280F | ForEach-Object { [char]$_ } }
    else { '|', '/', '-', '\' }
    $width = try { [Console]::WindowWidth } catch { 80 }
    if ($width -lt 20) { $width = 80 }
    # Something is done: in the display with something quieter behind it, or as a plain line if there is one.
    function Write-Done([string]$Text, [string]$More, [string]$Plain) {
        if ($rich) {
            Clear-Line
            Write-Host "  $($sign.Done) " -ForegroundColor Green -NoNewline
            Write-Host $Text -NoNewline
            Write-Host $(if ($More) { "  $More" }) -ForegroundColor DarkGray
        }
        elseif ($Plain) { Write-Host $Plain }
    }
    function Clear-Line { Write-Host "`r$(' ' * ($width - 1))`r" -NoNewline }
    # Something to know. The display keeps it for the end.
    function Write-Note([string]$Text) {
        if ($rich) { $state.Notes += $Text } else { Write-Host "Note: $Text" }
    }
    function Write-Notes {
        foreach ($n in $state.Notes) { Write-Host "`n  ! " -ForegroundColor Yellow -NoNewline; Write-Host $n -NoNewline }
        Write-Host $(if ($state.Notes) { "`n" })
    }
    function Write-Progress-Line([int]$Turn, [long]$Now, [long]$Whole) {
        $label = "Downloading Hexcomb$(if ($state.Named) { ' ' + $state.Named })"
        $size = if ($Whole -gt 0) { '{0:0.0} of {1:0.0} MB' -f ($Now / 1e6), ($Whole / 1e6) } else { '{0:0.0} MB' -f ($Now / 1e6) }
        $room = [Math]::Min(28, $width - $label.Length - $size.Length - 10)
        Write-Host "`r  $($turns[$Turn % $turns.Count]) " -ForegroundColor Yellow -NoNewline
        Write-Host "$label  " -NoNewline
        if ($Whole -gt 0 -and $room -ge 8) {
            $full = [int][Math]::Floor($room * [Math]::Min($Now, $Whole) / $Whole)
            Write-Host ([string]$sign.Full * $full) -ForegroundColor Yellow -NoNewline
            Write-Host "$([string]$sign.Rest * ($room - $full))  " -ForegroundColor DarkGray -NoNewline
        }
        Write-Host "$size " -ForegroundColor DarkGray -NoNewline
    }

    # ---- What it does ----
    # Gets a file, and shows how far it is if someone is watching.
    function Read-File([string]$Url, [string]$Out, [bool]$Show) {
        $safe = $Url -like 'https:*'
        for ($hop = 0; ; $hop++) {
            $ask = [Net.WebRequest]::Create($Url)
            $ask.UserAgent = 'hexcomb-installer'
            $ask.Timeout = 30000
            $ask.ReadWriteTimeout = 60000 # For a connection that falls silent halfway.
            $ask.AllowAutoRedirect = $false # GitHub's address for the latest version names it, so it is worth a look.
            $answer = $ask.GetResponse()
            $next = $answer.Headers['Location']
            if (-not $next) { break }
            $answer.Close()
            if ($next -match '/releases/download/v([0-9A-Za-z.-]+)/') { $state.Named = $Matches[1] }
            $Url = (New-Object Uri ([Uri]$Url), $next).AbsoluteUri
            if ($hop -ge 8 -or ($safe -and $Url -notlike 'https:*')) { throw 'the address leads nowhere' }
        }
        try {
            $in = $answer.GetResponseStream()
            $file = [IO.File]::Create($Out)
            $some = New-Object byte[] 65536
            $clock = [Diagnostics.Stopwatch]::StartNew()
            $drawn = -1000
            for ($turn = 0; ($n = $in.Read($some, 0, $some.Length)) -gt 0; ) {
                $file.Write($some, 0, $n)
                # Drawing takes longer than downloading, so this happens only now and then.
                if ($Show -and $clock.ElapsedMilliseconds - $drawn -ge 100) {
                    $drawn = $clock.ElapsedMilliseconds
                    Write-Progress-Line ($turn++) $file.Length $answer.ContentLength
                }
            }
            if ($answer.ContentLength -gt 0 -and $file.Length -ne $answer.ContentLength) { throw 'the connection broke off' }
        }
        finally {
            if ($file) { $file.Dispose() }
            $answer.Close()
        }
    }
    # The same with two more tries if the connection breaks off, or if the server has trouble for a moment.
    function Get-File([string]$Url, [string]$Out, [bool]$Show) {
        for ($try = 1; ; $try++) {
            try { Read-File $Url $Out $Show; return }
            catch {
                # Did the server say no, or was there no answer at all?
                $no = 0
                for ($e = $_.Exception; $e; $e = $e.InnerException) {
                    if ($e -is [Net.WebException] -and $e.Response) { $no = [int]$e.Response.StatusCode }
                }
                if ($try -lt 3 -and ($no -eq 0 -or $no -ge 500)) {
                    $again = 'The download failed. Trying again'
                    if ($rich) { Clear-Line; Write-Host "  $again" -ForegroundColor DarkGray -NoNewline } else { Write-Host $again }
                    Start-Sleep -Seconds $try
                    if ($rich) { Clear-Line }
                    continue
                }
                if ($no -eq 0) { throw "it can't reach github.com. Are you connected to the internet?" }
                if ($Version) { throw "version $Version could not be downloaded. All versions are at https://github.com/engrmnaveed/hexcomb/releases" }
                throw 'the program could not be downloaded. Please try again in a few minutes.'
            }
        }
    }
    function Invoke-Install {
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
        # Always read right before it is changed, because another installer may have changed it during the download.
        function Read-Path { [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames') }
        function Save-Path([string]$New) {
            $kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
            $key.SetValue('Path', $New, $kind)
            # This also tells Windows, so that new windows know about it.
            [Environment]::SetEnvironmentVariable('HexcombInstaller', '1', 'User')
            [Environment]::SetEnvironmentVariable('HexcombInstaller', $null, 'User')
        }

        # A program that is running can't be removed or replaced, but it can be moved. These are the ones from before.
        function New-OldName([string]$In) { Join-Path $In "hexcomb.old-$([guid]::NewGuid())" }
        function Get-Old([string]$In) { @(Get-ChildItem $In -Filter 'hexcomb.old-*' -Force -ErrorAction SilentlyContinue) }
        $aside = [IO.Path]::GetTempPath()
        Get-Old $aside | Remove-Item -Force -ErrorAction SilentlyContinue
        function Remove-Program([string]$File) {
            # Moving works only within a drive.
            $where = if ([IO.Path]::GetPathRoot($File) -eq [IO.Path]::GetPathRoot($aside)) { $aside } else { $To }
            for ($try = 1; Test-Path $File; $try++) {
                try { Remove-Item $File -Force }
                catch {
                    # A virus scanner may hold a program that has just run for a moment, and then even moving it fails.
                    try { Move-Item $File (New-OldName $where) } catch { if ($try -ge 10) { throw }; Start-Sleep -Milliseconds 300 }
                }
            }
        }

        if ($Uninstall) {
            $there = Test-Path $exe
            # Its plugin for Claude and Codex is of no use without it. If they don't answer, that is no reason to stop.
            if ($there) { try { if (((& $exe --help) -join ' ') -match '--disconnect') { & $exe --disconnect } } catch { } }
            $all = @($exe | Where-Object { $there }) + @($short | Where-Object { $ours }) + @(Get-Old $To | ForEach-Object { $_.FullName })
            foreach ($f in $all) { $state.Changed = $true; Remove-Program $f }
            if ($there) { Write-Done "Removed Hexcomb from $To" '' "Removed $exe" }
            elseif ($all) { Write-Done "Removed what was left of Hexcomb in $To" '' "Removed what was left of Hexcomb in $To" }
            else { Write-Done "Hexcomb is not in $To" '' "Hexcomb is not in $To" }
            if (Get-Old $To) { Write-Note "Hexcomb is still running. When it has ended, you can delete $To" }
            elseif ((Test-Path $To) -and -not (Get-ChildItem $To -Force)) { Remove-Item $To -ErrorAction SilentlyContinue }
            $path = Read-Path
            $others = (Test-Path $To) -and (Get-ChildItem $To -Force | Where-Object { $_.Name -notlike 'hexcomb.old-*' })
            if (($path -split ';') -contains $To -and $others) {
                Write-Done 'Left the folder on your PATH' 'other programs are in it' "Left $To on your PATH, because other programs are in it"
            }
            elseif (($path -split ';') -contains $To) {
                # Everything else stays exactly as it is, even an empty entry.
                $us = [regex]::Escape($To)
                Save-Path ($path -replace "(?<=^|;)$us;", '' -replace ";?(?<=^|;)$us$", '')
                Write-Done 'Took it out of your PATH' '' 'Took it out of your PATH'
            }
            $notes = Join-Path $env:LOCALAPPDATA 'Hexcomb'
            # Hexcomb had downloaded these by itself, so it also takes them away again.
            foreach ($part in 'grammars', 'tools') {
                $folder = Join-Path $notes $part
                if (Test-Path $folder) {
                    Remove-Item $folder -Recurse -Force -ErrorAction SilentlyContinue
                    if (Test-Path $folder) { Write-Note "Some of the $part are still in use. Close Hexcomb, and run this again to remove the rest." }
                    else { Write-Done "Removed the $part it had downloaded" '' "Removed the $part in $notes" }
                }
            }
            if ($rich) {
                Write-Host "`n  Hexcomb is gone. Thank you for trying it."
                if (Test-Path $notes) { Write-Host "  Your review marks and comments are still in $notes" }
                Write-Notes
            }
            elseif (Test-Path $notes) { Write-Host "Your review marks and comments are still in $notes" }
            return
        }

        # This program may run in emulation, so ask about the computer and not about the program.
        $cpu = [Environment]::GetEnvironmentVariable('PROCESSOR_ARCHITECTURE', 'Machine')
        $target = switch ($cpu) {
            'AMD64' { 'x86_64-pc-windows-msvc' }
            'ARM64' { 'aarch64-pc-windows-msvc' }
            default { throw "there is no ready-made version for a $cpu processor." }
        }
        $Version = $Version -replace '^v', ''
        if ($Version -and $Version -notmatch '^[0-9A-Za-z.-]+$') { throw "$Version is not a version." }
        # HEXCOMB_FROM is for testing the installer before a release.
        $from = if ($env:HEXCOMB_FROM) { $env:HEXCOMB_FROM } else { 'https://github.com/engrmnaveed/hexcomb/releases' }
        $from = if ($Version) { "$from/download/v$Version" } else { "$from/latest/download" }
        $file = "hexcomb-$target.zip"

        $temp = Join-Path ([IO.Path]::GetTempPath()) "hexcomb-$([guid]::NewGuid())"
        New-Item -ItemType Directory $temp | Out-Null
        try {
            Write-Done "Your computer: Windows on an $(if ($cpu -eq 'ARM64') { 'ARM' } else { 'Intel or AMD' }) processor"
            if (-not $rich) { Write-Host "Downloading Hexcomb $(if ($Version) { $Version } else { '(latest version)' }) for $target" }
            $was = try { if (Test-Path $exe) { ((& $exe --version) -split ' ')[1] } } catch { }
            [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072 # TLS 1.2
            $clock = [Diagnostics.Stopwatch]::StartNew()
            Get-File "$from/$file" (Join-Path $temp $file) $rich
            $size = (Get-Item (Join-Path $temp $file)).Length / 1e6
            $took = [Math]::Max(1, [int]$clock.Elapsed.TotalSeconds)
            Write-Done "Downloaded Hexcomb$(if ($state.Named) { ' ' + $state.Named })" ('{0:0.0} MB in {1} s' -f $size, $took)
            Get-File "$from/$file.sha256" (Join-Path $temp "$file.sha256") $false
            $want = ((Get-Content (Join-Path $temp "$file.sha256") -Raw) -split '\s+')[0]
            $got = Get-Sum (Join-Path $temp $file)
            if ($want -ne $got) { throw 'the download is damaged. Please try again.' }
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            [IO.Compression.ZipFile]::ExtractToDirectory((Join-Path $temp $file), (Join-Path $temp 'new'))
            $new = Join-Path $temp 'new\hexcomb.exe'
            $is = & $new --version
            if ($LASTEXITCODE -ne 0) { throw "the program doesn't run on this computer." }
            Write-Done 'Checked that nothing is missing or damaged'

            New-Item -ItemType Directory $To -Force | Out-Null
            Get-Old $To | Remove-Item -Force -ErrorAction SilentlyContinue
            # First the new program is there as a whole, under another name. Whatever goes wrong until then, the one from before stays.
            $fresh = Join-Path $To "hexcomb.new-$([guid]::NewGuid())"
            $moved = @{}
            try {
                Copy-Item $new $fresh
                foreach ($f in @($exe) + @($short | Where-Object { $ours })) {
                    if (Test-Path $f) { $name = New-OldName $To; Move-Item $f $name; $moved[$f] = $name }
                }
                # A virus scanner may hold a new program for a moment.
                for ($try = 1; -not (Test-Path $exe); $try++) {
                    try { Move-Item $fresh $exe } catch { if ($try -ge 10) { throw }; Start-Sleep -Milliseconds 300 }
                }
            }
            catch {
                foreach ($f in $moved.Keys) { Move-Item $moved[$f] $f -ErrorAction SilentlyContinue }
                Remove-Item $fresh -Force -ErrorAction SilentlyContinue
                if (-not (Get-ChildItem $To -Force)) { Remove-Item $To -ErrorAction SilentlyContinue }
                throw
            }
            $state.Changed = $true
            Get-Old $To | Remove-Item -Force -ErrorAction SilentlyContinue
            $number = ($is -split ' ')[1]
            if (-not $was) { Write-Done "Installed in $To" '' "Installed $is in $To" }
            elseif ($was -eq $number) { Write-Done "Put version $number in place again" 'you had it already' "Installed $is in $To" }
            else { Write-Done "Updated from $was to $number" "in $To" "Installed $is in $To" }
            $start = 'hexcomb'
            if ((Test-Path $short) -or (Get-Command hxc -ErrorAction SilentlyContinue)) {
                Write-Note 'hxc, the short name for Hexcomb, already means something else here, so it was left alone.'
            }
            else {
                try { New-Item -ItemType HardLink -Path $short -Target $exe | Out-Null; $start = 'hxc' } catch { }
            }
        }
        finally { Remove-Item $temp -Recurse -Force -ErrorAction SilentlyContinue }

        $path = Read-Path
        $added = ($path -split ';') -notcontains $To
        if ($added) {
            Save-Path $(if ($path -eq '') { $To } elseif ($path.EndsWith(';')) { "$path$To;" } else { "$path;$To" })
            Write-Done 'New windows will find it' 'added to your PATH' 'Added it to your PATH'
        }
        if (($env:Path -split ';') -notcontains $To) { $env:Path = "$env:Path;$To" }

        $first = Get-Command hexcomb -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($first -and $first.Source -ne $exe) { Write-Note "another copy at $($first.Source) may start instead of this one." }
        $git = Get-Command git -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if (-not $git) { Write-Note 'Hexcomb needs Git 2.38 or newer, and Git is not installed yet: https://git-scm.com/download/win' }
        elseif ((& $git.Source --version) -match '(\d+)\.(\d+)' -and [version]"$($Matches[1]).$($Matches[2])" -lt [version]'2.38') {
            Write-Note "Hexcomb needs Git 2.38 or newer. This computer has $($Matches[0])."
        }
        # The command for Command Prompt runs in a PowerShell of its own, so that window doesn't know the new PATH yet.
        $elsewhere = $added -and [Environment]::CommandLine -match 'hexcomb\.ps1'
        if (-not $rich) {
            $start = if ($start -eq 'hxc') { 'hexcomb, or hxc for short' } else { $start }
            Write-Host "`nTo start, $(if ($elsewhere) { 'open a new window, ' })go to a project and run: $start"
            return
        }
        Write-Host "`n  $($sign.Logo) " -ForegroundColor Yellow -NoNewline
        Write-Host "Hexcomb $number is ready"
        $here = $first -and $git -and (Test-Path .git)
        Write-Host "  $(if ($elsewhere) { 'Open a new window, go to one of your projects and type:' }
            elseif ($here) { 'To open the project you are in, type:' } else { 'Go to one of your projects and type:' })"
        Write-Host "`n      $start`n" -ForegroundColor Yellow
        $page = 'https://github.com/engrmnaveed/hexcomb'
        if (-not $was) { Write-Host '  Keys and guide: ' -ForegroundColor DarkGray -NoNewline; Write-Host $page }
        elseif ($was -ne $number) { Write-Host '  What is new: ' -ForegroundColor DarkGray -NoNewline; Write-Host "$page/releases/tag/v$number" }
        Write-Notes
        $state.Ready = $exe
    }

    if ($rich) {
        Write-Host "`n  $($sign.Logo) " -ForegroundColor Yellow -NoNewline
        Write-Host 'Hexcomb'
        Write-Host "  The lean IDE in your terminal, made for coding with agents`n" -ForegroundColor DarkGray
        if (-not $forced) { [Console]::CursorVisible = $false }
    }
    try { Invoke-Install }
    catch {
        $why = "$_"
        $not = if (-not $Uninstall) { 'not installed' } elseif ($state.Changed) { 'not removed completely' } else { 'not removed' }
        if (-not $rich -or $forced) { throw "Hexcomb was ${not}: $why" }
        Clear-Line
        Write-Host "  $($sign.Bad) Hexcomb was $not" -ForegroundColor Red
        Write-Host "    $($why.Substring(0, 1).ToUpper())$($why.Substring(1))"
        if (-not $state.Changed) { Write-Host '    Nothing on your computer was changed.' -ForegroundColor DarkGray }
        Write-Host
    }
    finally { if ($rich -and -not $forced) { [Console]::CursorVisible = $true } }
    # Hexcomb itself knows how to find Claude and Codex, and asks whether to add its plugin. Versions before 0.8.3 don't.
    if ($state.Ready -and -not $forced -and ((& $state.Ready --help) -join ' ') -match '--offer') { & $state.Ready --offer }
}
Install-Hexcomb -Version $Version -To $To -Uninstall:$Uninstall
