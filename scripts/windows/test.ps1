# Tests of install.ps1 and uninstall.ps1 (run by `cargo test -p kernelpulse-collector --test
# setup_scripts`). Fake programs, a temporary folder and a throw-away registry key: an installed
# KernelPulse is never touched.

$ErrorActionPreference = 'Stop'
$install = Join-Path $PSScriptRoot 'install.ps1'
$uninstall = Join-Path $PSScriptRoot 'uninstall.ps1'

$id = [Guid]::NewGuid().ToString('N')
# A space and an accented letter, like many real profiles.
$root = Join-Path ([IO.Path]::GetTempPath()) "KernelPulse t$([char]0xE9)st $id"
$source = Join-Path $root 'source'
$dir = Join-Path $root 'Programs\KernelPulse'
$other = Join-Path $root 'Elsewhere\KernelPulse'
$shortcuts = Join-Path $root 'Start menu'
$shortcut = Join-Path $shortcuts 'KernelPulse.lnk'
$registryName = "Software\KernelPulseTest-$id"
$places = @{ RegistryRoot = "HKCU:\$registryName"; ShortcutDir = $shortcuts }
$log = Join-Path $root 'calls.log'
$env:KP_TEST_LOG = $log
# Should a parameter be forgotten below, the default folders are not the real ones either.
$env:LOCALAPPDATA = Join-Path $root 'local'
$env:APPDATA = Join-Path $root 'roaming'

$script:failed = 0
function Check([bool]$Condition, [string]$What) {
    if ($Condition) { Write-Host "ok   $What" } else { Write-Host "FAIL $What"; $script:failed++ }
}
function Run([string]$Script, [hashtable]$Parameters) {
    Set-Content -LiteralPath $log -Value $null
    $all = $places + $Parameters
    $script:output = & $Script @all 6>&1 | Out-String
    $script:calls = @(Get-Content -LiteralPath $log | Where-Object { $_ })
    $LASTEXITCODE
}
function Start-Fake([string]$Folder, [string]$Name) {
    $process = Start-Process -FilePath (Join-Path $Folder $Name) -PassThru
    $until = (Get-Date).AddSeconds(20)
    while (-not ((Get-Content -LiteralPath $log) -contains "started $($process.Id)")) {
        if ((Get-Date) -gt $until) { throw "the fake $Name did not start" }
        Start-Sleep -Milliseconds 50
    }
    $process
}
function Get-Fake {
    Get-Process -Name 'kernelpulse*' | Where-Object { $_.Path -and $_.Path.StartsWith($root) }
}
function Get-Entry {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("$registryName\KernelPulse")
    if (-not $key) { return $null }
    $values = @{}
    foreach ($name in $key.GetValueNames()) { $values[$name] = $key.GetValue($name) }
    $key.Close()
    $values
}

# Plays both programs. It logs its arguments, and behaves like a collector when it has none: the
# hidden window it opens is the one that receives the end of the session.
$fake = @'
using System;
using System.IO;
using System.Runtime.InteropServices;
static class Fake {
    delegate IntPtr WndProc(IntPtr w, uint m, IntPtr a, IntPtr b);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct WndClass {
        public uint style; public WndProc proc; public int cls; public int wnd; public IntPtr instance;
        public IntPtr icon; public IntPtr cursor; public IntPtr brush; public string menu; public string name;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern ushort RegisterClassW(ref WndClass c);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint ex, string cls, string title, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr data);
    [DllImport("user32.dll")] static extern IntPtr DefWindowProcW(IntPtr w, uint m, IntPtr a, IntPtr b);
    [DllImport("user32.dll")] static extern int GetMessageW(byte[] msg, IntPtr w, uint min, uint max);
    static WndProc proc = Handle;
    static void Log(string line) {
        for (int i = 0; ; i++) {
            try { File.AppendAllText(Environment.GetEnvironmentVariable("KP_TEST_LOG"), line + "\r\n"); return; }
            catch (IOException) { if (i == 50) throw; System.Threading.Thread.Sleep(20); }
        }
    }
    static IntPtr Handle(IntPtr w, uint m, IntPtr a, IntPtr b) {
        if (m == 0x16 && a != IntPtr.Zero) { Log("session end"); Environment.Exit(0); }
        return DefWindowProcW(w, m, a, b);
    }
    static int Main(string[] args) {
        if (args.Length == 0) {
            // Never outlives a test that was interrupted.
            new System.Threading.Timer(_ => Environment.Exit(3), null, 120000, -1);
            if (Environment.GetEnvironmentVariable("KP_TEST_DEAF") == null) {
                var c = new WndClass { proc = proc, name = "KernelPulseSessionEnd" };
                RegisterClassW(ref c);
                CreateWindowExW(0, c.name, "", 0, 0, 0, 0, 0, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
            }
            Log("started " + System.Diagnostics.Process.GetCurrentProcess().Id);
            var msg = new byte[64];
            while (GetMessageW(msg, IntPtr.Zero, 0, 0) > 0) { }
            return 0;
        }
        string line = string.Join(" ", args);
        if (line == "--version") { Console.WriteLine("kernelpulse-collector 9.8.7"); return 0; }
        if (line == "--autostart-status") {
            Console.WriteLine("autostart: " + (Environment.GetEnvironmentVariable("KP_TEST_STATUS") ?? "not installed"));
            return 0;
        }
        Log(line);
        string code = Environment.GetEnvironmentVariable("KP_TEST_EXIT");
        Console.WriteLine("fake: " + line);
        return code == null ? 0 : int.Parse(code);
    }
}
'@

try {
    foreach ($folder in $source, $other) { [void][IO.Directory]::CreateDirectory($folder) }
    Set-Content -LiteralPath $log -Value $null
    $interface = Join-Path $source 'kernelpulse.exe'
    Add-Type -TypeDefinition $fake -OutputAssembly $interface -OutputType WindowsApplication
    Copy-Item -LiteralPath $interface -Destination (Join-Path $source 'kernelpulse-collector.exe')
    Copy-Item -LiteralPath $interface -Destination (Join-Path $other 'kernelpulse-collector.exe')
    $collector = Join-Path $dir 'kernelpulse-collector.exe'

    # Refused folders.
    $precious = Join-Path $root 'precious'
    [void][IO.Directory]::CreateDirectory($precious)
    Copy-Item -LiteralPath $interface -Destination (Join-Path $precious 'kernelpulse.exe')
    $links = Join-Path $root 'links'
    [void][IO.Directory]::CreateDirectory($links)
    [void](New-Item -ItemType Junction -Path (Join-Path $links 'KernelPulse') -Value $precious)
    [void](New-Item -ItemType Junction -Path (Join-Path $links 'parent') -Value (Join-Path $root 'Elsewhere'))
    $refused = @('', 'KernelPulse', '\KernelPulse', 'C:', 'C:\', "$env:SystemRoot", $root, "$dir\..",
        '\\server\share\KernelPulse', (Join-Path $links 'KernelPulse'), (Join-Path $links 'parent\KernelPulse'))
    foreach ($path in $refused) {
        Check ((Run $install @{ Source = $source; InstallDir = $path }) -eq 1 -and $output -match 'refused') "install refuses '$path'"
        Check ((Run $uninstall @{ InstallDir = $path; Quiet = $true; PurgeData = $true }) -eq 1 -and $output -match 'refused') "uninstall refuses '$path'"
        Check ($calls.Count -eq 0) '  and runs nothing'
    }
    Check (Test-Path -LiteralPath (Join-Path $precious 'kernelpulse.exe')) 'the target of a junction is intact'
    $empty = Join-Path $root 'Empty\KernelPulse'
    [void][IO.Directory]::CreateDirectory($empty)
    Set-Content -LiteralPath (Join-Path $empty 'mine.txt') -Value 'x'
    Check ((Run $uninstall @{ InstallDir = $empty; Quiet = $true }) -eq 1) 'uninstall refuses a folder without our files'
    Check (Test-Path -LiteralPath (Join-Path $empty 'mine.txt')) '  and deletes nothing there'
    Check ($null -eq (Get-Entry)) 'no entry was written'

    # Installation.
    Check ((Run $install @{ Source = $source; InstallDir = $dir }) -eq 0) "install: $output"
    foreach ($name in 'kernelpulse.exe', 'kernelpulse-collector.exe', 'common.ps1', 'uninstall.ps1') {
        Check (Test-Path -LiteralPath (Join-Path $dir $name)) "  $name is there"
    }
    Check ($calls.Count -eq 0) '  the automatic start is left alone'
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
    Check ($target -eq (Join-Path $dir 'kernelpulse.exe')) '  the shortcut opens the interface'
    $entry = Get-Entry
    Check ($entry.DisplayName -eq 'KernelPulse' -and $entry.DisplayVersion -eq '9.8.7' -and $entry.InstallLocation -eq $dir) '  the entry describes the program'
    Check ($entry.EstimatedSize -is [int]) '  with its size'

    # Update, with programs running here and in another folder.
    $env:KP_TEST_STATUS = 'installed (Ok)'
    $mine = Start-Fake $dir 'kernelpulse-collector.exe'
    $theirs = Start-Fake $other 'kernelpulse-collector.exe'
    Check ((Run $install @{ Source = $source; InstallDir = $dir }) -eq 0) "update: $output"
    Check $mine.HasExited '  the running collector is stopped'
    Check ($calls -contains 'session end') '  after it was asked to'
    Check (-not $theirs.HasExited) '  the one of another folder is not'
    Check ($calls -contains '--install-autostart') '  the new hash is recorded'
    Check (@(Get-Fake | Where-Object { $_.Path -eq $collector }).Count -eq 1) '  the collector runs again'
    $env:KP_TEST_STATUS = $null

    # A failure of the collector leaves everything in place.
    $env:KP_TEST_EXIT = '1'
    Check ((Run $uninstall @{ InstallDir = $dir; Quiet = $true }) -eq 1) 'uninstall reports a failure of the collector'
    $env:KP_TEST_EXIT = $null
    Check ((Test-Path -LiteralPath $collector) -and (Get-Entry) -and (Test-Path -LiteralPath $shortcut)) '  and can be started again'

    # Removal, data kept. This program does not answer: it is stopped by force.
    $env:KP_TEST_DEAF = '1'
    $deaf = Start-Fake $dir 'kernelpulse.exe'
    $env:KP_TEST_DEAF = $null
    Set-Content -LiteralPath (Join-Path $dir 'mine.txt') -Value 'x'
    Check ((Run $uninstall @{ InstallDir = $dir; Quiet = $true }) -eq 0) "uninstall: $output"
    Check $deaf.HasExited '  a program that does not answer is stopped'
    Check (-not $theirs.HasExited) '  the one of another folder is not'
    Check (($calls -join ',') -eq '--uninstall') '  the data is kept by default'
    Check ((@(Get-ChildItem -LiteralPath $dir -Force).Name -join ',') -eq 'mine.txt') '  only our files are deleted'
    Check (-not (Test-Path -LiteralPath $shortcut) -and $null -eq (Get-Entry)) '  no shortcut, no entry'

    # The commands registered in Windows, and the question about the data.
    Remove-Item -LiteralPath (Join-Path $dir 'mine.txt')
    $tail = " -RegistryRoot `"$($places.RegistryRoot)`" -ShortcutDir `"$shortcuts`""
    foreach ($case in @(
            @{ Value = 'UninstallString'; Answer = ''; Calls = '--uninstall' },
            @{ Value = 'UninstallString'; Answer = 'y'; Calls = '--uninstall --purge-data' },
            @{ Value = 'QuietUninstallString'; Answer = 'y'; Calls = '--uninstall' })) {
        [void](Run $install @{ Source = $source; InstallDir = $dir; Autostart = $true })
        Check ($calls -contains '--install-autostart') 'install -Autostart registers the collector'
        Set-Content -LiteralPath $log -Value $null
        $null = (Get-Entry)[$case.Value] -match '^"([^"]+)" (.*)$'
        $info = New-Object Diagnostics.ProcessStartInfo $Matches[1], ($Matches[2] + $tail)
        $info.UseShellExecute = $false
        $info.CreateNoWindow = $true
        $info.RedirectStandardInput = $true
        $process = [Diagnostics.Process]::Start($info)
        $process.StandardInput.WriteLine($case.Answer)
        $process.StandardInput.WriteLine('')
        $process.StandardInput.Close()
        $process.WaitForExit()
        $seen = @(Get-Content -LiteralPath $log | Where-Object { $_ }) -join ','
        Check ($process.ExitCode -eq 0 -and $seen -eq $case.Calls) "$($case.Value), answer '$($case.Answer)': $seen"
        Check (-not (Test-Path -LiteralPath $dir)) '  the folder is gone'
    }

    # Without its collector, the rest is still removed, and the gap is said.
    [void](Run $install @{ Source = $source; InstallDir = $dir })
    Remove-Item -LiteralPath $collector
    Check ((Run $uninstall @{ InstallDir = $dir; Quiet = $true }) -eq 1 -and $output -match 'warning') 'a missing collector is reported'
    Check (-not (Test-Path -LiteralPath $dir) -and $null -eq (Get-Entry)) '  the rest is removed'

    # The entry and the shortcut of another copy are not ours.
    [void](Run $install @{ Source = $source; InstallDir = $dir })
    Check ((Run $uninstall @{ InstallDir = $other; Quiet = $true }) -eq 0) "uninstall another copy: $output"
    Check $theirs.HasExited '  its collector is stopped'
    Check ((Get-Entry).InstallLocation -eq $dir -and (Test-Path -LiteralPath $shortcut)) '  the entry and the shortcut stay'
} finally {
    Get-Fake | ForEach-Object { $_.Kill(); $_.WaitForExit() }
    [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($registryName, $false)
    # The links first: a recursive deletion must not reach their targets.
    foreach ($link in 'links\KernelPulse', 'links\parent') {
        $link = Join-Path $root $link
        if (Test-Path -LiteralPath $link) { [IO.Directory]::Delete($link) }
    }
    Remove-Item -LiteralPath $root -Recurse -Force
}
if ($failed) { Write-Host "$failed failed"; exit 1 }
Write-Host 'all passed'
