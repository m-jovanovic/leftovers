# Adds a folder to the PATH of the current user, or takes it out again. The rest
# of PATH stays exactly as it is. The installer and the uninstaller run this:
# NSIS itself cuts off a long PATH. Ends with 2 if there was nothing to change.
param([ValidateSet('add', 'remove')] [string]$Action, [string]$Folder)
$ErrorActionPreference = 'Stop'

$key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
# As it was written, with names such as %USERPROFILE% left in it.
$path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
$parts = $path -split ';'
$isFolder = { [Environment]::ExpandEnvironmentVariables($_).Trim('"').TrimEnd('\') -eq $Folder }
$there = @($parts | Where-Object $isFolder).Count -gt 0

if ($Action -eq 'add' -and -not $there) {
    $new = if ($path) { $path.TrimEnd(';') + ';' + $Folder } else { $Folder }
} elseif ($Action -eq 'remove' -and $there) {
    $new = @($parts | Where-Object { -not (& $isFolder) }) -join ';'
} else {
    exit 2
}
$key.SetValue('Path', $new, $kind)
