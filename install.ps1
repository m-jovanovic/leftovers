# Installs or updates Leftovers for the current user on Windows:
#
#   irm https://getleftovers.dev/install.ps1 | iex
#
# It downloads the installer of the release named below from GitHub, checks that
# it is the very file listed here, and runs it. That puts Leftovers in
# %LOCALAPPDATA%\Programs\Leftovers and in the Start menu, without administrator
# rights. It asks before it closes a Leftovers that is open. To remove Leftovers
# again, use Settings > Apps.

# In a block of its own, so that nothing here changes the window it runs in.
& {
    $ErrorActionPreference = 'Stop'
    # The progress bar makes downloads many times slower in Windows PowerShell.
    $ProgressPreference = 'SilentlyContinue'

    # Of the latest release. After publishing one, change these and install.sh.
    $version = '0.1.0'
    $sha256 = '5d4bbec03e3e818ed237b2d5f00d3a31bd4b267818b58729dcb42bb1b3394e9a'

    $repo = 'm-jovanovic/leftovers'
    $page = "https://github.com/$repo/releases/latest"
    $quitFirst = 'Right-click its icon in the taskbar corner, choose Quit Leftovers and run this again.'

    function Get-Running {
        $session = (Get-Process -Id $PID).SessionId
        @(Get-Process leftovers-app -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $session })
    }

    # A cleanup gets to finish: its commands are children of the app.
    function Assert-NotCleaning {
        foreach ($app in Get-Running) {
            $commands = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($app.Id)"
            if ($commands.CommandLine -match 'worktree"? "?remove|branch"? "?-D|docker.* "?(stop|rm)"? |taskkill') {
                throw 'it is cleaning up right now. Run this again when it is done.'
            }
        }
    }

    # The same as Quit Leftovers in its menu.
    function Close-Running {
        Assert-NotCleaning
        Write-Host 'Closing Leftovers'
        Add-Type -Namespace Leftovers -Name Native -MemberDefinition '
            [DllImport("user32.dll", SetLastError = true)]
            public static extern bool PostThreadMessage(uint thread, uint message, UIntPtr w, IntPtr l);'
        $quit = 0x0012
        foreach ($app in Get-Running) {
            $main = $app.Threads | Sort-Object StartTime | Select-Object -First 1
            [void][Leftovers.Native]::PostThreadMessage($main.Id, $quit, [UIntPtr]::Zero, [IntPtr]::Zero)
            if (-not $app.WaitForExit(15000)) {
                throw "it did not close. $quitFirst"
            }
        }
    }

    # Someone is there to read and answer.
    $canAsk = [Environment]::UserInteractive -and -not [Console]::IsInputRedirected
    $work = $null
    try {
        if (-not [Environment]::Is64BitOperatingSystem) {
            throw 'it needs 64-bit Windows.'
        }

        # Asks now, so that nobody waits for a download first.
        $wasOpen = (Get-Running).Count -gt 0
        if ($wasOpen) {
            Assert-NotCleaning
            if (-not $canAsk) {
                throw "it is open. $quitFirst"
            }
            $answer = Read-Host 'Leftovers is open. Close it and continue? [Y/n]'
            if ($answer -notmatch '^\s*(y|yes)?\s*$') {
                Write-Host 'Nothing was changed.'
                return
            }
        }

        # Older Windows PowerShell does not offer TLS 1.2 by itself.
        [Net.ServicePointManager]::SecurityProtocol =
            [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $work = Join-Path ([IO.Path]::GetTempPath()) "leftovers-$([Guid]::NewGuid())"
        New-Item -ItemType Directory $work | Out-Null
        $setup = Join-Path $work 'leftovers-setup.exe'
        Write-Host "Downloading Leftovers $version"
        try {
            Invoke-WebRequest -UseBasicParsing "https://github.com/$repo/releases/download/v$version/Leftovers_${version}_x64-setup.exe" -OutFile $setup
        } catch {
            throw "the download did not finish. Try again later, or download it from $page ($_)"
        }
        if ((Get-FileHash $setup -Algorithm SHA256).Hash -ne $sha256) {
            throw 'the download is not the file that was released. Nothing was changed.'
        }

        if ($wasOpen) {
            Close-Running
        }
        # /S installs without asking, and stops if Leftovers is open.
        $run = Start-Process $setup -ArgumentList '/S' -Wait -PassThru
        if ($run.ExitCode -ne 0) {
            if ((Get-Running).Count -gt 0) {
                throw "it is open. $quitFirst"
            }
            throw "the installer ended with $($run.ExitCode). You can download it from $page"
        }

        $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Leftovers'
        $folder = (Get-ItemProperty $key).InstallLocation
        Write-Host "Installed Leftovers $version in $folder."
        Start-Process (Join-Path $folder 'leftovers-app.exe')
        Write-Host 'Its icon is in the taskbar corner.'
    } catch {
        $message = "Leftovers was not installed: $_"
        if (-not $canAsk) {
            # A script that runs this one has to notice.
            throw $message
        }
        Write-Host $message -ForegroundColor Yellow
    } finally {
        if ($work) {
            Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
