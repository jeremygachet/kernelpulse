<#
.SYNOPSIS
Installs KernelPulse for the current user, without administrator rights.

.DESCRIPTION
Copies the two programs, checks the copies by SHA-256, creates the Start menu shortcut and the
entry of "Installed apps". Run it again to update: the programs started from the installation
folder are stopped first, and the collector is started again if it was running.

.PARAMETER Source
Folder that holds kernelpulse.exe and kernelpulse-collector.exe. By default the folder of this
script if they are there, otherwise target\release of the repository.

.PARAMETER InstallDir
Where to install. The folder must be named KernelPulse.

.PARAMETER Autostart
Also starts the collector with the Windows session.

.PARAMETER RegistryRoot
Key that receives the entry of "Installed apps". Changed by tests only.

.PARAMETER ShortcutDir
Folder that receives the shortcut. Changed by tests only.
#>
[CmdletBinding()]
param(
    [string]$Source,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\KernelPulse'),
    [switch]$Autostart,
    [string]$RegistryRoot = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    [string]$ShortcutDir = [Environment]::GetFolderPath('Programs')
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')

try {
    if (-not $Source) {
        $Source = $PSScriptRoot
        if (-not (Test-Path -LiteralPath (Join-Path $Source $CollectorName))) {
            $Source = Join-Path $PSScriptRoot '..\..\target\release'
        }
    }
    $Source = [IO.Path]::GetFullPath((Join-Path (Resolve-Path -LiteralPath $Source).ProviderPath '.')).TrimEnd('\')
    $InstallDir = Resolve-InstallDir $InstallDir
    $key = Resolve-UninstallKey $RegistryRoot
    if ($Source -eq $InstallDir) { throw 'the source and the installation folder are the same' }

    $files = @{}
    foreach ($name in $ProgramNames) { $files[$name] = Join-Path $Source $name }
    foreach ($name in 'common.ps1', 'uninstall.ps1') { $files[$name] = Join-Path $PSScriptRoot $name }
    foreach ($name in $InstalledNames) {
        if (-not (Test-Path -LiteralPath $files[$name] -PathType Leaf)) { throw "$($files[$name]) is missing" }
        Assert-NoLink (Join-Path $InstallDir $name)
    }
    # Also proves that these programs run on this machine, before anything is replaced.
    $version = Invoke-Program $files[$CollectorName] '--version'
    if ($version.ExitCode -ne 0 -or $version.Output -notmatch '\d+\.\d+\.\d+\S*') {
        throw "$($files[$CollectorName]) does not run: $($version.Output)"
    }
    $version = $Matches[0]

    $collector = Join-Path $InstallDir $CollectorName
    $interface = Join-Path $InstallDir $InterfaceName
    # The automatic start records the hash of the program: an update has to record the new one.
    $refreshAutostart = (Test-Path -LiteralPath $collector) -and
        (Invoke-Program $files[$CollectorName] '--autostart-status').Output -match 'autostart: installed'
    $restart = @(Get-InstalledProcess $InstallDir | Where-Object { $_.ProcessName -eq 'kernelpulse-collector' }).Count -gt 0
    Stop-InstalledProcess $InstallDir

    [void][IO.Directory]::CreateDirectory($InstallDir)
    foreach ($name in $InstalledNames) {
        $target = Join-Path $InstallDir $name
        Copy-Item -LiteralPath $files[$name] -Destination $target -Force
        if ((Get-FileHash -LiteralPath $files[$name]).Hash -ne (Get-FileHash -LiteralPath $target).Hash) {
            throw "$target differs from $($files[$name])"
        }
        Write-Host "copied and checked: $target"
    }

    [void][IO.Directory]::CreateDirectory($ShortcutDir)
    $shortcutPath = Join-Path $ShortcutDir "$AppName.lnk"
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcutPath)
    $shortcut.TargetPath = $interface
    $shortcut.WorkingDirectory = $InstallDir
    $shortcut.Description = 'KernelPulse process monitor'
    $shortcut.Save()
    Write-Host "shortcut: $shortcutPath"

    $powershell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $uninstall = '"{0}" -NoProfile -ExecutionPolicy Bypass -File "{1}" -InstallDir "{2}"' -f
        $powershell, (Join-Path $InstallDir 'uninstall.ps1'), $InstallDir
    $size = ($InstalledNames | ForEach-Object { (Get-Item -LiteralPath (Join-Path $InstallDir $_)).Length } |
            Measure-Object -Sum).Sum
    $entry = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($key)
    try {
        $entry.SetValue('DisplayName', $AppName)
        $entry.SetValue('DisplayVersion', $version)
        $entry.SetValue('DisplayIcon', $interface)
        $entry.SetValue('Publisher', $AppName)
        $entry.SetValue('InstallLocation', $InstallDir)
        $entry.SetValue('UninstallString', "$uninstall -Pause")
        $entry.SetValue('QuietUninstallString', "$uninstall -Quiet")
        $entry.SetValue('EstimatedSize', [int]($size / 1KB))
        $entry.SetValue('NoModify', 1)
        $entry.SetValue('NoRepair', 1)
    } finally {
        $entry.Close()
    }
    Write-Host "installed apps: $AppName $version"

    if ($Autostart -or $refreshAutostart) {
        $result = Invoke-Program $collector '--install-autostart'
        if ($result.ExitCode -ne 0) { throw "the programs are installed, not the automatic start: $($result.Output)" }
        Write-Host $result.Output
    }
    if ($restart) {
        Start-Process -FilePath $collector -WorkingDirectory $InstallDir
        Write-Host 'collector started again'
    }
    Write-Host "$AppName $version is installed in $InstallDir"
} catch {
    Write-Host "error: $_"
    exit 1
}
exit 0
