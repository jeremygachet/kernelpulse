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
# Stands for autostart.json: the fake programs write there which of them is registered.
$record = Join-Path $root 'registered.txt'
$env:KP_TEST_RECORD = $record
# Should a parameter be forgotten below, the default folders are not the real ones either.
$env:LOCALAPPDATA = Join-Path $root 'local'
$env:APPDATA = Join-Path $root 'roaming'

$script:failed = 0
function Check([bool]$Condition, [string]$What) {
    if ($Condition) { Write-Host "ok   $What" } else { Write-Host "FAIL $What"; $script:failed++ }
}
function Run([string]$Script, [hashtable]$Parameters) {
    Set-Content -LiteralPath $log -Value $null
    $all = $places.Clone()
    foreach ($name in $Parameters.Keys) { $all[$name] = $Parameters[$name] }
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

# Everything an update can change: the files with their content, the shortcut and the entry.
function Get-State {
    $files = Get-ChildItem -LiteralPath $dir -Force | Sort-Object Name |
        ForEach-Object { "$($_.Name)=$((Get-FileHash -LiteralPath $_.FullName).Hash)" }
    $entry = Get-Entry
    $values = $entry.Keys | Sort-Object | ForEach-Object { "$_=$($entry[$_])" }
    ($files + (Get-FileHash -LiteralPath $shortcut).Hash + $values) -join "`n"
}
function Get-Mine {
    @(Get-Fake | Where-Object { $_.Path -eq $collector })
}
# Runs an update that must fail and leave the previous version as it was, with its collector.
function Check-FailedUpdate([string]$What, [hashtable]$Parameters, [string]$Message) {
    $state = Get-State
    $all = @{ Source = $newer; InstallDir = $dir }
    foreach ($name in $Parameters.Keys) { $all[$name] = $Parameters[$name] }
    Check ((Run $install $all) -eq 1 -and $output -match $Message) "$What is reported: $output"
    Check ($output -match 'Nothing was updated: version 9\.8\.7 is still in place') '  with the version in place'
    Check ((Get-State) -eq $state) '  the previous version is intact'
    Check ((Get-Mine).Count -eq 1) '  its collector runs'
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
        string self = System.Reflection.Assembly.GetExecutingAssembly().Location;
        if (args.Length == 0) {
            string start = Environment.GetEnvironmentVariable("KP_TEST_START_EXIT");
            if (start == "twin") {
                // Another one was faster: it runs, this one has nothing to do.
                Environment.SetEnvironmentVariable("KP_TEST_START_EXIT", null);
                System.Diagnostics.Process.Start(self);
                return 0;
            }
            if (start != null) return int.Parse(start);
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
        // The version is written at the end of the file.
        if (line == "--version") {
            byte[] bytes = File.ReadAllBytes(self);
            Console.WriteLine("kernelpulse-collector " + System.Text.Encoding.ASCII.GetString(bytes, bytes.Length - 5, 5));
            return 0;
        }
        Log(line);
        // Lasts until the test creates this file.
        string hold = Environment.GetEnvironmentVariable("KP_TEST_HOLD");
        for (int i = 0; hold != null && i < 1200 && !File.Exists(hold); i++) System.Threading.Thread.Sleep(50);
        if (Environment.GetEnvironmentVariable("KP_TEST_FAIL") != null) { Console.WriteLine("fake failure"); return 1; }
        string record = Environment.GetEnvironmentVariable("KP_TEST_RECORD");
        if (line == "--install-autostart") File.WriteAllText(record, self);
        if (line.StartsWith("--uninstall") && File.Exists(record)) {
            if (File.ReadAllText(record) != self) { Console.WriteLine("kept: automatic start of another copy"); return 0; }
            File.Delete(record);
        }
        Console.WriteLine("fake: " + line);
        return 0;
    }
}
'@

try {
    $newer = Join-Path $root 'newer'
    foreach ($folder in $source, $newer, $other) { [void][IO.Directory]::CreateDirectory($folder) }
    Set-Content -LiteralPath $log -Value $null
    $base = Join-Path $root 'fake.exe'
    Add-Type -TypeDefinition $fake -OutputAssembly $base -OutputType WindowsApplication
    foreach ($case in @(@($source, '9.8.7'), @($newer, '9.9.0'), @($other, '9.8.7'))) {
        $bytes = [IO.File]::ReadAllBytes($base) + [Text.Encoding]::ASCII.GetBytes($case[1])
        foreach ($name in 'kernelpulse.exe', 'kernelpulse-collector.exe') {
            [IO.File]::WriteAllBytes((Join-Path $case[0] $name), $bytes)
        }
    }
    $interface = Join-Path $source 'kernelpulse.exe'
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
    Check (($calls -join ',') -eq '--refresh-autostart' -and -not (Test-Path -LiteralPath $record)) '  the automatic start is left alone'
    $target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
    Check ($target -eq (Join-Path $dir 'kernelpulse.exe')) '  the shortcut opens the interface'
    # The icon is the first one of the installed interface, which carries the logo.
    $icon = (Join-Path $dir 'kernelpulse.exe') + ',0'
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut)
    Check ($link.IconLocation -eq $icon) "  the shortcut shows the logo: $($link.IconLocation)"
    $entry = Get-Entry
    Check ($entry.DisplayName -eq 'KernelPulse' -and $entry.DisplayVersion -eq '9.8.7' -and $entry.InstallLocation -eq $dir) '  the entry describes the program'
    Check ($entry.EstimatedSize -is [int]) '  with its size'
    Check ($entry.DisplayIcon -eq $icon) "  and the logo: $($entry.DisplayIcon)"

    # Updates that fail, while the collector runs here and in another folder.
    $theirs = Start-Fake $other 'kernelpulse-collector.exe'
    $mine = Start-Fake $dir 'kernelpulse-collector.exe'
    $held = [IO.File]::Open((Join-Path $newer 'kernelpulse.exe'), 'Open', 'Read', 'None')
    Check-FailedUpdate 'an unreadable source' @{} 'kernelpulse\.exe'
    $held.Close()
    Check (-not $mine.HasExited) '  nothing was stopped'
    $session = [Diagnostics.Process]::GetCurrentProcess().SessionId
    & {
        # As Windows shows a program started as administrator.
        function Get-Process { [pscustomobject]@{ ProcessName = 'kernelpulse'; Id = 4242; Path = $null; SessionId = $session } }
        $script:code = Run $install @{ Source = $newer; InstallDir = $dir }
        $script:said = $output
        $script:code2 = Run $uninstall @{ InstallDir = $dir; Quiet = $true }
    }
    Check ($code -eq 1 -and $said -match '4242.*administrator' -and $said -match 'Nothing was changed') "a program that cannot be checked is reported: $said"
    Check ($code2 -eq 1 -and $output -match '4242.*administrator') '  by the uninstallation too'
    Check (-not $mine.HasExited -and (Get-Entry).DisplayVersion -eq '9.8.7') '  nothing was stopped or replaced'

    $held = [IO.File]::Open($collector, 'Open', 'Read', 'Read')
    Check-FailedUpdate 'a locked program' @{} 'kernelpulse-collector\.exe\s+cannot\s+be\s+renamed'
    $held.Close()
    Check $mine.HasExited '  after it was stopped for the update'
    $env:KP_TEST_FAIL = '1'
    Check-FailedUpdate 'an automatic start that fails' @{ Autostart = $true } 'automatic start could not be set'
    $env:KP_TEST_FAIL = $null
    $file = Join-Path $root 'a file'
    Set-Content -LiteralPath $file -Value 'x'
    Check-FailedUpdate 'a shortcut that fails' @{ ShortcutDir = $file } 'error'
    Check ((Get-Content -LiteralPath $file) -eq 'x') '  the obstacle is intact'

    # Ctrl+C, while the update waits for a program that does not answer.
    Get-Mine | ForEach-Object { $_.Kill(); $_.WaitForExit() }
    $env:KP_TEST_DEAF = '1'
    $mine = Start-Fake $dir 'kernelpulse-collector.exe'
    $env:KP_TEST_DEAF = $null
    $state = Get-State
    $shell = [PowerShell]::Create()
    [void]$shell.AddCommand($install).AddParameters($places).AddParameter('Source', $newer).AddParameter('InstallDir', $dir)
    $running = $shell.BeginInvoke()
    $until = (Get-Date).AddSeconds(60)
    while (-not (Test-Path -LiteralPath (Join-Path $dir 'uninstall.ps1.new')) -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 20 }
    Start-Sleep -Milliseconds 500
    Check (-not $running.IsCompleted) 'an update can be interrupted'
    $shell.Stop()
    $shell.Dispose()
    Check ((Get-State) -eq $state) '  the previous version is intact'
    Check ((Get-Mine).Count -eq 1) '  its collector runs'

    # A first installation that fails leaves nothing.
    $fresh = Join-Path $root 'Fresh\KernelPulse'
    $env:KP_TEST_FAIL = '1'
    $apart = @{ Source = $source; InstallDir = $fresh; RegistryRoot = "$($places.RegistryRoot)\Fresh"; ShortcutDir = (Join-Path $root 'Fresh') }
    Check ((Run $install $apart) -eq 1 -and $output -match 'Nothing was installed') "a first installation that fails is reported: $output"
    $env:KP_TEST_FAIL = $null
    Check (@(Get-ChildItem -LiteralPath (Join-Path $root 'Fresh') -Force).Count -eq 0) '  and leaves no file'
    Check ($null -eq [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("$registryName\Fresh\KernelPulse")) '  nor an entry'

    # The leftovers of an installation that the computer stopped halfway.
    Get-Mine | ForEach-Object { $_.Kill(); $_.WaitForExit() }
    Move-Item -LiteralPath $collector -Destination "$collector.old"
    Set-Content -LiteralPath (Join-Path $dir 'kernelpulse.exe.new') -Value 'half a file'

    # Update, with programs running here and in another folder.
    $mine = Start-Fake $dir 'kernelpulse.exe'
    Copy-Item -LiteralPath "$collector.old" -Destination $collector
    $mineToo = Start-Fake $dir 'kernelpulse-collector.exe'
    Check ((Run $install @{ Source = $newer; InstallDir = $dir }) -eq 0) "update: $output"
    Check ($mine.HasExited -and $mineToo.HasExited) '  the running programs are stopped'
    Check ($calls -contains 'session end' -and $output -notmatch 'by force') '  after they were asked to'
    Check (-not $theirs.HasExited) '  the one of another folder is not'
    Check ($calls -contains '--refresh-autostart' -and $calls -notcontains '--install-autostart') '  the hash is recorded, the automatic start is not switched on'
    Check ((Get-Entry).DisplayVersion -eq '9.9.0') '  the new version is announced'
    Check (@(Get-ChildItem -LiteralPath $dir -Force).Count -eq 4) '  no temporary file is left'
    Check ((Get-Mine).Count -eq 1) '  the collector runs again'

    # Ctrl+C while the new hash is recorded: the hash and the program in place must agree.
    [void](Run $install @{ Source = $source; InstallDir = $dir })
    Set-Content -LiteralPath $log -Value $null
    $env:KP_TEST_HOLD = Join-Path $root 'go on'
    $shell = [PowerShell]::Create()
    [void]$shell.AddCommand($install).AddParameters($places).AddParameter('Source', $newer).AddParameter('InstallDir', $dir)
    [void]$shell.BeginInvoke()
    $until = (Get-Date).AddSeconds(60)
    while ((Get-Content -LiteralPath $log) -notcontains '--refresh-autostart' -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 20 }
    $stop = $shell.BeginStop($null, $null)
    Start-Sleep -Milliseconds 500
    Set-Content -LiteralPath $env:KP_TEST_HOLD -Value 'x'
    $shell.EndStop($stop)
    $shell.Dispose()
    $env:KP_TEST_HOLD = $null
    Check ((Get-FileHash -LiteralPath $collector).Hash -eq (Get-FileHash -LiteralPath (Join-Path $newer 'kernelpulse-collector.exe')).Hash) 'an interruption after the hash was recorded keeps the new version'
    Check ((Get-Entry).DisplayVersion -eq '9.9.0' -and @(Get-ChildItem -LiteralPath $dir -Force).Count -eq 4) '  and completes the installation'

    # The collector ends as soon as it is started again.
    foreach ($case in '1', '0', 'twin') {
        if ((Get-Mine).Count -eq 0) { [void](Start-Fake $dir 'kernelpulse-collector.exe') }
        $env:KP_TEST_START_EXIT = $case
        $code = Run $install @{ Source = $newer; InstallDir = $dir }
        $env:KP_TEST_START_EXIT = $null
        if ($case -eq 'twin') {
            Check ($code -eq 0 -and $output -match 'collector started again' -and (Get-Mine).Count -eq 1) "a collector that ends because another one runs here is fine: $output"
        } else {
            Check ($code -eq 1 -and $output -match 'The collector is stopped and could not be started again') "a collector that ends at once with code $case is reported: $output"
            Check ($output -notmatch 'collector started again') '  and not as started'
        }
    }

    # A failure of the collector leaves everything in place.
    $env:KP_TEST_FAIL = '1'
    Check ((Run $uninstall @{ InstallDir = $dir; Quiet = $true }) -eq 1) 'uninstall reports a failure of the collector'
    $env:KP_TEST_FAIL = $null
    Check ((Test-Path -LiteralPath $collector) -and $null -ne (Get-Entry) -and (Test-Path -LiteralPath $shortcut)) '  and can be started again'

    # Removal, data kept. This program does not answer: it is stopped by force.
    $env:KP_TEST_DEAF = '1'
    $deaf = Start-Fake $dir 'kernelpulse.exe'
    $env:KP_TEST_DEAF = $null
    Set-Content -LiteralPath (Join-Path $dir 'mine.txt') -Value 'x'
    # With the leftovers of an interrupted installation: the collector only exists as `.old`.
    Set-Content -LiteralPath (Join-Path $dir 'common.ps1.new') -Value 'half a file'
    Move-Item -LiteralPath $collector -Destination "$collector.old"
    Check ((Run $uninstall @{ InstallDir = $dir; Quiet = $true }) -eq 0) "uninstall: $output"
    Check ($deaf.HasExited -and $output -match 'stopped by force: kernelpulse ') '  a program that does not answer is stopped, and it is said'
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

    # The entry, the shortcut and the automatic start of another copy are not ours.
    [void](Run $install @{ Source = $source; InstallDir = $dir; Autostart = $true })
    Check ((Run $uninstall @{ InstallDir = $other; Quiet = $true }) -eq 0) "uninstall another copy: $output"
    Check $theirs.HasExited '  its collector is stopped'
    Check ($output -match 'kept: automatic start' -and (Get-Content -LiteralPath $record) -eq $collector) '  the automatic start stays'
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
