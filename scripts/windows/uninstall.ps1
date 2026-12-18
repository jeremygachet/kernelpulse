<#
.SYNOPSIS
Removes KernelPulse from the current user account.

.DESCRIPTION
Stops the programs started from the installation folder, removes the automatic start, the
shortcut, the entry of "Installed apps" and the files that install.ps1 copied. The history, the
settings and the API keys are kept unless you ask for their removal. Files that install.ps1 did
not put in the folder are never deleted.

.PARAMETER InstallDir
The installation folder.

.PARAMETER PurgeData
Also deletes the history, the settings and the API keys, without asking. Cannot be undone.

.PARAMETER Quiet
Asks nothing: the data is kept unless -PurgeData is given.

.PARAMETER Pause
Waits for Enter at the end, for a window that would close at once ("Installed apps").

.PARAMETER RegistryRoot
Key that holds the entry of "Installed apps". Changed by tests only.

.PARAMETER ShortcutDir
Folder that holds the shortcut. Changed by tests only.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\KernelPulse'),
    [switch]$PurgeData,
    [switch]$Quiet,
    [switch]$Pause,
    [string]$RegistryRoot = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
    [string]$ShortcutDir = [Environment]::GetFolderPath('Programs')
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')

# A program that has just stopped, or an antivirus, can hold a file a moment longer.
function Remove-InstalledFile([string]$Path) {
    for ($attempt = 1; $attempt -le 10; $attempt++) {
        try {
            Remove-Item -LiteralPath $Path -Force
            return
        } catch {
            if ($attempt -eq 10) { throw }
            Start-Sleep -Milliseconds 300
        }
    }
}

$code = 0
try {
    $InstallDir = Resolve-InstallDir $InstallDir
    $key = Resolve-UninstallKey $RegistryRoot
    $present = @($InstalledNames | Where-Object { Test-Path -LiteralPath (Join-Path $InstallDir $_) -PathType Leaf })
    if ((Test-Path -LiteralPath $InstallDir) -and -not $present) {
        throw "refused: $InstallDir holds no file of $AppName"
    }
    # A folder is locked while it is the current one.
    Set-Location -LiteralPath $env:SystemRoot
    [Environment]::CurrentDirectory = $env:SystemRoot

    if (-not $Quiet -and -not $PurgeData) {
        Write-Host "The programs of $InstallDir will be removed."
        $answer = Read-Host 'Also delete the history, the settings and the API keys? This cannot be undone [y/N]'
        $PurgeData = $answer -match '^\s*(y|yes|o|oui)\s*$'
    }

    Stop-InstalledProcess $InstallDir

    $collector = Join-Path $InstallDir $CollectorName
    if ($present -contains $CollectorName) {
        $arguments = '--uninstall'
        if ($PurgeData) { $arguments += ' --purge-data' }
        $result = Invoke-Program $collector $arguments
        Write-Host $result.Output
        # The collector is still needed to try again: nothing else is removed.
        if ($result.ExitCode -ne 0) { throw 'the automatic start or the data could not be removed; the programs are still installed' }
    } else {
        Write-Host "warning: $collector is missing, so the automatic start and the data are left as they are. Install again, then uninstall, to remove them."
        $code = 1
    }

    $shortcut = Join-Path $ShortcutDir "$AppName.lnk"
    if ((Get-ShortcutTarget $shortcut) -eq (Join-Path $InstallDir $InterfaceName)) {
        Remove-InstalledFile $shortcut
        Write-Host "removed: $shortcut"
    }

    foreach ($name in $present) {
        $path = Join-Path $InstallDir $name
        Remove-InstalledFile $path
        Write-Host "removed: $path"
    }
    if (Test-Path -LiteralPath $InstallDir) {
        $left = @(Get-ChildItem -LiteralPath $InstallDir -Force)
        if ($left) {
            Write-Host "kept: $InstallDir, it holds other files: $($left.Name -join ', ')"
        } else {
            [IO.Directory]::Delete($InstallDir)
            Write-Host "removed: $InstallDir"
        }
    }

    # Last, so that "Installed apps" still offers to try again after a failure. An entry that
    # describes another folder belongs to another copy.
    $entry = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($key)
    if ($entry) {
        $location = $entry.GetValue('InstallLocation')
        $entry.Close()
        if ($location -eq $InstallDir) {
            [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKey($key)
            Write-Host 'removed: entry of the installed apps'
        }
    }
    Write-Host "$AppName is uninstalled"
} catch {
    Write-Host "error: $_"
    $code = 1
}
if ($Pause) { [void](Read-Host 'Press Enter to close') }
exit $code
