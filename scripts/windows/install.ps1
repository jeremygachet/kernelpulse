<#
.SYNOPSIS
Installs KernelPulse for the current user, without administrator rights.

.DESCRIPTION
Copies the two programs, checks the copies by SHA-256, creates the Start menu shortcut and the
entry of "Installed apps". Run it again to update: the programs started from the installation
folder are stopped, and the collector is started again if it was running.

The installation is complete or it changes nothing: when a step fails, the previous version is
put back and started again. An update never switches the automatic start on or off.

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

$entryNames = 'DisplayName', 'DisplayVersion', 'DisplayIcon', 'Publisher', 'InstallLocation',
    'UninstallString', 'QuietUninstallString', 'EstimatedSize', 'NoModify', 'NoRepair'

# The version a program declares, or $null when it does not run.
function Get-ProgramVersion([string]$Exe) {
    $result = Invoke-Program $Exe '--version'
    if ($result.ExitCode -eq 0 -and $result.Output -match '\d+\.\d+\.\d+\S*') { $Matches[0] }
}

# Reads the entry of "Installed apps"; $null when there is none.
function Read-Entry([string]$Key) {
    $entry = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Key)
    if (-not $entry) { return $null }
    $values = @{}
    foreach ($name in $entryNames) { $values[$name] = $entry.GetValue($name) }
    $entry.Close()
    $values
}

function Write-Entry([string]$Key, [hashtable]$Values) {
    $entry = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($Key)
    try {
        foreach ($name in $entryNames) {
            if ($null -ne $Values[$name]) { $entry.SetValue($name, $Values[$name]) }
        }
    } finally {
        $entry.Close()
    }
}

function Get-InstalledCollector {
    Get-InstalledProcess $InstallDir | Where-Object { $_.ProcessName -eq 'kernelpulse-collector' }
}

# The last step: it changes nothing when it fails. The recorded hash has to follow the program, but
# whether it starts with the session is the choice of the user.
function Register-Collector {
    $argument = '--refresh-autostart'
    if ($Autostart) { $argument = '--install-autostart' }
    $result = Invoke-Program $collector $argument
    if ($result.ExitCode -ne 0) { throw "the automatic start could not be set: $($result.Output)" }
    Write-Host $result.Output
}

# Puts everything back as it was before the programs were stopped. Goes on after a failure, and
# returns what could not be restored.
function Undo-Installation {
    foreach ($name in $InstalledNames) {
        $path = Join-Path $InstallDir $name
        try {
            if (Test-Path -LiteralPath "$path.old") {
                Remove-InstalledFile $path
                Move-InstalledFile "$path.old" $path
            } elseif (-not (Test-Path -LiteralPath "$path.new")) {
                # Moved in, with nothing to replace.
                Remove-InstalledFile $path
            }
        } catch {
            "$path ($_)"
        }
    }
    try {
        if ($oldShortcut) {
            [IO.File]::WriteAllBytes($shortcutPath, $oldShortcut)
        } else {
            Remove-InstalledFile $shortcutPath
        }
    } catch {
        "$shortcutPath ($_)"
    }
    try {
        if ($oldEntry) {
            Write-Entry $key $oldEntry
        } else {
            [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKey($key, $false)
        }
    } catch {
        "entry of the installed apps ($_)"
    }
}

# Nothing is written / files waiting beside the old ones / being replaced / all in place, but the
# automatic start / complete.
$stage = 'checking'
$restart = $false
$before = $null
$problem = $null
$stopped = ''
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
        foreach ($suffix in '', '.new', '.old') {
            $path = (Join-Path $InstallDir $name) + $suffix
            Assert-NoLink $path
            if (Test-Path -LiteralPath $path -PathType Container) { throw "refused: $path is a folder" }
        }
    }
    # Also proves that these programs run on this machine.
    $version = Get-ProgramVersion $files[$CollectorName]
    if (-not $version) { throw "$($files[$CollectorName]) does not run" }

    $collector = Join-Path $InstallDir $CollectorName
    $interface = Join-Path $InstallDir $InterfaceName
    $shortcutPath = Join-Path $ShortcutDir "$AppName.lnk"
    $restart = [bool](Get-InstalledCollector)
    Repair-InstallDir $InstallDir
    if (Test-Path -LiteralPath $collector) {
        $before = 'the previous version'
        $declared = Get-ProgramVersion $collector
        if ($declared) { $before = "version $declared" }
    }
    $oldEntry = Read-Entry $key
    $oldShortcut = $null
    if (Test-Path -LiteralPath $shortcutPath -PathType Leaf) { $oldShortcut = [IO.File]::ReadAllBytes($shortcutPath) }

    # Every copy is complete and checked before anything is stopped or replaced.
    $stage = 'copying'
    [void][IO.Directory]::CreateDirectory($InstallDir)
    foreach ($name in $InstalledNames) {
        $copy = (Join-Path $InstallDir $name) + '.new'
        Copy-Item -LiteralPath $files[$name] -Destination $copy -Force
        if ((Get-FileHash -LiteralPath $files[$name]).Hash -ne (Get-FileHash -LiteralPath $copy).Hash) {
            throw "$copy differs from $($files[$name])"
        }
    }

    $stage = 'replacing'
    Stop-InstalledProcess $InstallDir
    foreach ($name in $InstalledNames) {
        $path = Join-Path $InstallDir $name
        if (Test-Path -LiteralPath $path) { Move-InstalledFile $path "$path.old" }
        Move-InstalledFile "$path.new" $path
        Write-Host "copied and checked: $path"
    }

    [void][IO.Directory]::CreateDirectory($ShortcutDir)
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcutPath)
    $shortcut.TargetPath = $interface
    $shortcut.WorkingDirectory = $InstallDir
    $shortcut.Description = 'KernelPulse process monitor'
    # The logo is the first icon of the interface: also set here so that the shortcut keeps it
    # whatever Windows caches.
    $shortcut.IconLocation = "$interface,0"
    $shortcut.Save()
    Write-Host "shortcut: $shortcutPath"

    $powershell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $uninstall = '"{0}" -NoProfile -ExecutionPolicy Bypass -File "{1}" -InstallDir "{2}"' -f
        $powershell, (Join-Path $InstallDir 'uninstall.ps1'), $InstallDir
    $size = ($InstalledNames | ForEach-Object { (Get-Item -LiteralPath (Join-Path $InstallDir $_)).Length } |
            Measure-Object -Sum).Sum
    Write-Entry $key @{
        DisplayName = $AppName
        DisplayVersion = $version
        DisplayIcon = "$interface,0"
        Publisher = $AppName
        InstallLocation = $InstallDir
        UninstallString = "$uninstall -Pause"
        QuietUninstallString = "$uninstall -Quiet"
        EstimatedSize = [int]($size / 1KB)
        NoModify = 1
        NoRepair = 1
    }
    Write-Host "installed apps: $AppName $version"
    $stage = 'registering'
    Register-Collector
    $stage = 'complete'
} catch {
    $problem = "$_"
} finally {
    # Also runs after Ctrl+C. Another one would end it halfway: until the end it is only a key.
    $console = $false
    try {
        [Console]::TreatControlCAsInput = $true
        $console = $true
    } catch {
        # No keyboard, so no Ctrl+C.
        $console = $false
    }
    if (-not $problem -and $stage -eq 'registering') {
        # Interrupted when the hash may already be the new one: go on rather than back.
        try {
            Register-Collector
            $stage = 'complete'
        } catch {
            $problem = "$_"
        }
    }
    if (-not $problem -and $stage -ne 'complete') { $problem = 'interrupted' }
    $lost = @()
    if ($stage -in 'replacing', 'registering') { $lost = @(Undo-Installation) }
    if ($stage -ne 'checking') {
        # On success the .old files go; after a failure, the .new ones.
        try {
            if (-not $lost) { Repair-InstallDir $InstallDir }
            if (-not (Get-ChildItem -LiteralPath $InstallDir -Force)) { [IO.Directory]::Delete($InstallDir) }
        } catch {
            Write-Host "warning: a temporary file is left in $InstallDir, the next installation removes it: $_"
        }
    }
    if ($restart) {
        try {
            if (-not (Get-InstalledCollector)) {
                $process = Start-Process -FilePath $collector -WorkingDirectory $InstallDir -PassThru
                # Without the handle, the exit code is lost.
                [void]$process.Handle
                # It also ends when another one is faster: fine if that one is ours.
                if ($process.WaitForExit(2000) -and -not (Get-InstalledCollector)) {
                    throw "it ended at once with code $($process.ExitCode)"
                }
                Write-Host 'collector started again'
            }
        } catch {
            $stopped = "The collector is stopped and could not be started again: $_"
        }
    }

    if (-not $problem) {
        Write-Host "$AppName $version is installed in $InstallDir"
    } else {
        Write-Host "error: $problem"
        if ($lost) {
            Write-Host "The installation is incomplete and could not be undone for: $($lost -join '; '). Install again."
        } elseif ($stage -eq 'checking') {
            Write-Host 'Nothing was changed.'
        } elseif ($before) {
            Write-Host "Nothing was updated: $before is still in place in $InstallDir."
        } else {
            Write-Host 'Nothing was installed.'
        }
    }
    if ($stopped) { Write-Host $stopped }
    if ($console) { [Console]::TreatControlCAsInput = $false }
}
if ($problem -or $stopped) { exit 1 }
exit 0
