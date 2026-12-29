# Installs or updates Leftovers for the current user on Windows:
#
#   irm https://getleftovers.dev/install.ps1 | iex
#
# It downloads the installer of the release named below from GitHub, checks that
# it is the very file listed here, and runs it. That puts Leftovers in
# %LOCALAPPDATA%\Programs\Leftovers and in the Start menu, without administrator
# rights, and its bin folder on your PATH, for the command "leftovers". It asks
# before it closes a Leftovers that is open. To remove all of it again, use
# Settings > Apps.

# In a block of its own, so that nothing but PATH changes in the window it runs in.
& {
    $ErrorActionPreference = 'Stop'
    # The progress bar makes downloads many times slower in Windows PowerShell.
    $ProgressPreference = 'SilentlyContinue'

    # Of the latest release. After publishing one, change these and install.sh.
    $version = '0.1.10'
    $sha256 = '2452ba8901b96bcb7c31a03cf0a6baf95d5e24ffe9772078747f40bd5fd5be38'

    $repo = 'm-jovanovic/leftovers'
    $page = "https://github.com/$repo/releases/latest"
    $quitFirst = 'Right-click its icon in the taskbar corner, choose Quit Leftovers and run this again.'

    function Get-Running {
        $session = (Get-Process -Id $PID).SessionId
        @(Get-Process leftovers-app -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -eq $session })
    }

    function Get-Folder {
        $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Leftovers'
        (Get-ItemProperty $key -ErrorAction SilentlyContinue).InstallLocation
    }

    function Test-Latest {
        $folder = Get-Folder
        if (-not $folder -or -not (Test-Path (Join-Path $folder 'leftovers-app.exe'))) {
            return $false
        }
        try {
            (& (Join-Path $folder 'bin\leftovers.exe') --version) -eq "leftovers $version"
        } catch {
            $false # Damaged, so install it again.
        }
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

    # The one that started first. Others come and go, and one that has ended
    # since they were listed does not say when it started.
    function Get-MainThread($app) {
        $threads = foreach ($thread in $app.Threads) {
            $started = try { $thread.StartTime } catch { $null }
            if ($started) { [pscustomobject]@{ Id = $thread.Id; Started = $started } }
        }
        ($threads | Sort-Object Started | Select-Object -First 1).Id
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
            $main = Get-MainThread $app
            if ($main) {
                [void][Leftovers.Native]::PostThreadMessage($main, $quit, [UIntPtr]::Zero, [IntPtr]::Zero)
            }
            if (-not $app.WaitForExit(15000)) {
                throw "it did not close. $quitFirst"
            }
        }
    }

    # Set by the app, when someone pressed "Update and restart" in it.
    $agreed = [bool]$env:LEFTOVERS_UPDATE
    $env:LEFTOVERS_UPDATE = $null
    # Someone is there to read and answer.
    $canAsk = [Environment]::UserInteractive -and -not [Console]::IsInputRedirected
    $work = $null
    $installed = $false
    try {
        if (-not [Environment]::Is64BitOperatingSystem) {
            throw 'it needs 64-bit Windows.'
        }

        if (Test-Latest) {
            # The app only asks for a version newer than its own. So an earlier
            # try did install this one, but the old one is still open.
            if ($agreed -and (Get-Running).Count -gt 0) {
                $installed = $true
                Close-Running
                $folder = Get-Folder
                Start-Process (Join-Path $folder 'leftovers-app.exe')
                Remove-Item (Join-Path $folder 'leftovers-app.old.exe') -Force -ErrorAction SilentlyContinue
                return
            }
            Write-Host "You already have the latest version, Leftovers $version. Nothing to do."
            return
        }

        # Stops now if it would have to stop after the download anyway.
        if ((Get-Running).Count -gt 0) {
            Assert-NotCleaning
            if (-not $agreed -and -not $canAsk) {
                throw "it is open. $quitFirst"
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

        $open = (Get-Running).Count -gt 0
        if ($open) {
            if (-not $agreed -and -not $canAsk) {
                throw "it is open. $quitFirst"
            }
            $answer = if (-not $agreed) {
                Read-Host "Leftovers $version is ready. Close Leftovers and update now? [Y/n]"
            }
            if ($answer -notmatch '^\s*(y|yes)?\s*$') {
                Write-Host 'Nothing was changed.'
                return
            }
            Assert-NotCleaning
        }
        # /S installs without asking. With /BESIDE it leaves an open Leftovers
        # running, and without it, it stops if there is one.
        $options = if ($open) { '/S /BESIDE' } else { '/S' }
        $run = Start-Process $setup -ArgumentList $options -Wait -PassThru
        if ($run.ExitCode -ne 0) {
            if (-not $open -and (Get-Running).Count -gt 0) {
                throw "it is open. $quitFirst"
            }
            throw "the installer ended with $($run.ExitCode). You can download it from $page"
        }

        $folder = Get-Folder
        $app = Join-Path $folder 'leftovers-app.exe'
        Write-Host "Installed Leftovers $version in $folder."
        # Comes last, when everything is ready, so that it is gone only briefly.
        if ($open) {
            # Windows looks through a new program the first time it starts.
            Start-Process $app -ArgumentList '--version' -Wait
            $installed = $true
            Close-Running
        }
        Start-Process $app
        Remove-Item (Join-Path $folder 'leftovers-app.old.exe') -Force -ErrorAction SilentlyContinue
        Write-Host 'Its icon is in the taskbar corner.'
        $bin = Join-Path $folder 'bin'
        # Other terminals get it from the installer.
        if (($env:Path -split ';') -notcontains $bin) {
            $env:Path += ";$bin"
        }
        Write-Host 'In a terminal, type: leftovers --help'
    } catch {
        $message = if ($installed) {
            "Leftovers $version is installed, but the old one is still open. Quit it from its icon in the taskbar corner, and open Leftovers again."
        } else {
            "Leftovers was not installed: $_"
        }
        if ($agreed) {
            # The app shows this line.
            Write-Host $message
            exit 1
        }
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
