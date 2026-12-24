# Installs or updates Leftovers for the current user on Windows:
#
#   irm https://getleftovers.dev/install.ps1 | iex
#
# It downloads the installer of the latest release from GitHub, checks it
# against the SHA-256 that GitHub lists for it, and runs it. That puts Leftovers
# in %LOCALAPPDATA%\Programs\Leftovers and in the Start menu, without
# administrator rights. It never closes a Leftovers that is open. To remove
# Leftovers again, use Settings > Apps.

# In a block of its own, so that nothing here changes the window it runs in.
& {
    $ErrorActionPreference = 'Stop'
    # The progress bar makes downloads many times slower in Windows PowerShell.
    $ProgressPreference = 'SilentlyContinue'

    $repo = 'm-jovanovic/leftovers'
    $page = "https://github.com/$repo/releases/latest"

    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'Leftovers was not installed: it needs 64-bit Windows.'
    }
    # Older Windows PowerShell does not offer TLS 1.2 by itself.
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    try {
        $release = Invoke-RestMethod -UseBasicParsing "https://api.github.com/repos/$repo/releases/latest"
    } catch {
        throw "Leftovers was not installed: GitHub did not say what the latest release is. Try again later, or download it from $page ($_)"
    }
    $asset = $release.assets | Where-Object { $_.name -like '*_x64-setup.exe' } | Select-Object -First 1
    if (-not $asset -or $asset.digest -notmatch '^sha256:[0-9a-f]{64}$') {
        throw "Leftovers was not installed: the latest release has no checked download for Windows. See $page"
    }
    if (-not $asset.browser_download_url.StartsWith("https://github.com/$repo/releases/download/")) {
        throw "Leftovers was not installed: GitHub named an unexpected address: $($asset.browser_download_url)"
    }

    $work = Join-Path ([IO.Path]::GetTempPath()) "leftovers-$([Guid]::NewGuid())"
    New-Item -ItemType Directory $work | Out-Null
    try {
        $setup = Join-Path $work 'leftovers-setup.exe'
        Write-Host "Downloading $($asset.name)"
        Invoke-WebRequest -UseBasicParsing $asset.browser_download_url -OutFile $setup
        $actual = 'sha256:' + (Get-FileHash $setup -Algorithm SHA256).Hash
        if ($actual -ne $asset.digest) {
            throw 'Leftovers was not installed: the download is not the file that GitHub lists. Nothing was changed.'
        }

        # /S installs without asking, and stops if Leftovers is open.
        $run = Start-Process $setup -ArgumentList '/S' -Wait -PassThru
        if ($run.ExitCode -ne 0) {
            throw "Leftovers was not installed. If it is open, right-click its icon in the taskbar corner, choose Quit Leftovers and run this again. (The installer ended with $($run.ExitCode).)"
        }
    } finally {
        Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
    }

    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Leftovers'
    $folder = (Get-ItemProperty $key).InstallLocation
    Write-Host "Installed Leftovers $($release.tag_name.TrimStart('v')) in $folder."
    Start-Process (Join-Path $folder 'leftovers-app.exe')
    Write-Host 'Its icon is in the taskbar corner.'
}
