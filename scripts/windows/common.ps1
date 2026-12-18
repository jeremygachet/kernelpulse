# Shared by install.ps1 and uninstall.ps1, and copied next to the programs with uninstall.ps1.
# Windows PowerShell 5.1, which reads a file without BOM as ANSI: keep these scripts in ASCII.

Set-StrictMode -Version 2.0

$AppName = 'KernelPulse'
$CollectorName = 'kernelpulse-collector.exe'
$InterfaceName = 'kernelpulse.exe'
$ProgramNames = @($InterfaceName, $CollectorName)
# The scripts come last: an uninstallation that stops halfway can be started again.
$InstalledNames = $ProgramNames + @('common.ps1', 'uninstall.ps1')

# Refuses a path that goes through a junction or a symbolic link, at any level.
function Assert-NoLink([string]$Path) {
    $current = $Path
    while ($current) {
        $item = Get-Item -LiteralPath $current -Force -ErrorAction SilentlyContinue
        if ($item -and @('Junction', 'SymbolicLink') -contains $item.LinkType) {
            throw "refused: $current is a link ($($item.LinkType))"
        }
        $current = [IO.Path]::GetDirectoryName($current)
    }
}

# Full form of an installation folder. Only a local folder named KernelPulse is accepted, which
# rules out a drive root, a user profile, a system folder or an empty value.
function Resolve-InstallDir([string]$Path) {
    if ([string]::IsNullOrEmpty($Path) -or $Path -notmatch '^[A-Za-z]:[\\/]') {
        throw "refused: '$Path' is not an absolute local path"
    }
    $full = [IO.Path]::GetFullPath($Path).TrimEnd('\')
    if ([IO.Path]::GetFileName($full) -ne $AppName) {
        throw "refused: $full is not a folder named $AppName"
    }
    Assert-NoLink $full
    if (Test-Path -LiteralPath $full -PathType Leaf) {
        throw "refused: $full is a file"
    }
    $full
}

# Path, inside HKCU, of the key that describes this application.
function Resolve-UninstallKey([string]$RegistryRoot) {
    if ($RegistryRoot -notmatch '^HKCU:\\(.*[^\\])\\*$') {
        throw "refused: '$RegistryRoot' is not a key of HKCU:\"
    }
    "$($Matches[1])\$AppName"
}

# Runs a program of KernelPulse to its end. They have no console: their output only exists
# when it is redirected.
function Invoke-Program([string]$Exe, [string]$Arguments) {
    $info = New-Object Diagnostics.ProcessStartInfo $Exe, $Arguments
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.StandardOutputEncoding = [Text.Encoding]::UTF8
    $info.StandardErrorEncoding = [Text.Encoding]::UTF8
    $process = [Diagnostics.Process]::Start($info)
    $errors = $process.StandardError.ReadToEndAsync()
    $output = $process.StandardOutput.ReadToEnd()
    $process.WaitForExit()
    New-Object PSObject -Property @{
        ExitCode = $process.ExitCode
        Output   = ($output + $errors.Result).Trim()
    }
}

# The running programs whose executable is one of ours in this very folder. Fails when that
# cannot be known: the path of a program started as administrator is hidden from us.
function Get-InstalledProcess([string]$InstallDir) {
    $paths = $ProgramNames | ForEach-Object { Join-Path $InstallDir $_ }
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    foreach ($process in @(Get-Process -Name 'kernelpulse', 'kernelpulse-collector' -ErrorAction SilentlyContinue)) {
        if ($process.Path) {
            if ($paths -contains [IO.Path]::GetFullPath($process.Path)) { $process }
        } elseif ($process.SessionId -eq $session -and (Get-Process -Id $process.Id -ErrorAction SilentlyContinue)) {
            throw "$($process.ProcessName) (pid $($process.Id)) is running, probably as administrator, and cannot be checked or stopped. Close it, then start again"
        }
    }
}

# Tells the hidden window of a collector that the session ends: it writes the measurements it
# still holds in memory, then stops. Without that, up to a few minutes of history are lost.
function Send-SessionEnd([int]$ProcessId) {
    if (-not ('KernelPulseSetup.Native' -as [type])) {
        Add-Type -Namespace KernelPulseSetup -Name Native -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string className, IntPtr title);
[DllImport("user32.dll")]
public static extern uint GetWindowThreadProcessId(IntPtr window, out uint processId);
[DllImport("user32.dll")]
public static extern IntPtr SendMessageTimeoutW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam, uint flags, uint timeout, out IntPtr result);
'@
    }
    $native = [KernelPulseSetup.Native]
    $window = [IntPtr]::Zero
    while ($true) {
        $window = $native::FindWindowExW([IntPtr]::Zero, $window, 'KernelPulseSessionEnd', [IntPtr]::Zero)
        if ($window -eq [IntPtr]::Zero) { return }
        $owner = [uint32]0
        [void]$native::GetWindowThreadProcessId($window, [ref]$owner)
        if ($owner -eq $ProcessId) {
            $result = [IntPtr]::Zero
            # WM_ENDSESSION, SMTO_ABORTIFHUNG, 5 s.
            [void]$native::SendMessageTimeoutW($window, 0x16, [IntPtr]1, [IntPtr]::Zero, 2, 5000, [ref]$result)
            return
        }
    }
}

# Stops the programs started from this folder, and no other: politely first, by force after 10 s.
function Stop-InstalledProcess([string]$InstallDir) {
    foreach ($process in @(Get-InstalledProcess $InstallDir)) {
        $name = "$($process.ProcessName) (pid $($process.Id))"
        try {
            if (-not $process.CloseMainWindow()) { Send-SessionEnd $process.Id }
        } catch {
            Write-Host "$name cannot be asked to stop: $_"
        }
        if ($process.WaitForExit(10000)) {
            Write-Host "stopped: $name"
        } else {
            $process.Kill()
            $process.WaitForExit()
            Write-Host "stopped by force: $name did not answer; what it had not written yet is lost"
        }
    }
}

# Deletes or renames a file. One that has just stopped running, or that an antivirus reads, can be
# held a moment longer.
function Invoke-WithRetry([scriptblock]$Action) {
    for ($attempt = 1; ; $attempt++) {
        try {
            & $Action
            return
        } catch {
            if ($attempt -eq 10) { throw }
            Start-Sleep -Milliseconds 300
        }
    }
}

function Remove-InstalledFile([string]$Path) {
    if (Test-Path -LiteralPath $Path) {
        Invoke-WithRetry { Remove-Item -LiteralPath $Path -Force }
    }
}

function Move-InstalledFile([string]$Path, [string]$Destination) {
    try {
        Invoke-WithRetry { [IO.File]::Move($Path, $Destination) }
    } catch {
        throw "$Path cannot be renamed: $($_.Exception.GetBaseException().Message)"
    }
}

# An installation writes `<name>.new`, then keeps the previous file as `<name>.old` until it is
# complete. Cleans up after one that was interrupted: a file that only exists as `.old` is put back.
function Repair-InstallDir([string]$InstallDir) {
    foreach ($name in $InstalledNames) {
        $path = Join-Path $InstallDir $name
        if ((Test-Path -LiteralPath "$path.old") -and -not (Test-Path -LiteralPath $path)) {
            Move-InstalledFile "$path.old" $path
        }
        Remove-InstalledFile "$path.old"
        Remove-InstalledFile "$path.new"
    }
}

# Target of a shortcut, or $null.
function Get-ShortcutTarget([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $null }
    (New-Object -ComObject WScript.Shell).CreateShortcut($Path).TargetPath
}
