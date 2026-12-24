# Installs or updates Leftovers for the current user on Windows:
#
#   irm https://getleftovers.dev/install.ps1 | iex
#
# It downloads the installer of the release named below from GitHub, checks that
# it is the very file listed here, and runs it. That puts Leftovers in
# %LOCALAPPDATA%\Programs\Leftovers and in the Start menu, without administrator
# rights. It never closes a Leftovers that is open. To remove Leftovers again,
# use Settings > Apps.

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

    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'Leftovers was not installed: it needs 64-bit Windows.'
    }
    # Older Windows PowerShell does not offer TLS 1.2 by itself.
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $work = Join-Path ([IO.Path]::GetTempPath()) "leftovers-$([Guid]::NewGuid())"
    New-Item -ItemType Directory $work | Out-Null
    try {
        $setup = Join-Path $work 'leftovers-setup.exe'
        Write-Host "Downloading Leftovers $version"
        try {
            Invoke-WebRequest -UseBasicParsing "https://github.com/$repo/releases/download/v$version/Leftovers_${version}_x64-setup.exe" -OutFile $setup
        } catch {
            throw "Leftovers was not installed: the download did not finish. Try again later, or download it from $page ($_)"
        }
        if ((Get-FileHash $setup -Algorithm SHA256).Hash -ne $sha256) {
            throw 'Leftovers was not installed: the download is not the file that was released. Nothing was changed.'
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
    Write-Host "Installed Leftovers $version in $folder."
    Start-Process (Join-Path $folder 'leftovers-app.exe')
    Write-Host 'Its icon is in the taskbar corner.'
}
