//! English catalog, domain `help_table`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "help_table.anomaly.crash_loop.body",
        "Reported when the same program ends quickly and starts again {crash_count} times within {crash_secs} s. These are the default values; they can be changed in the settings.\n\nThe severity depends on who starts the program. When a shell or a build tool starts it again and again (a script, a build), it is a repeated command rather than a program that keeps failing: it is listed as Info and never notified, unless the program sits in a temporary or download folder, where it stays a Warning. When a service manager restarts it, or when the parent is unknown or an ordinary application (a browser starting its helpers), it is a Warning. A built-in list of short-lived system tools, recognised by their system path only, is never reported.\n\nWhat to do: the program fails as soon as it starts, or something keeps restarting it. Look for an update, check its own logs, and stop what restarts it if it is not needed.",
    ),
    (
        "help_table.anomaly.crash_loop.title",
        "Crash / restart loop",
    ),
    (
        "help_table.anomaly.fork_bomb.body",
        "Reported when a process has more than {children} direct child processes. This is the default value; it can be changed in the settings.\n\nWhat to do: some programs legitimately start many helpers (a build, a browser). If you did not expect it, close the parent program normally; stopping the parent also stops its children.",
    ),
    (
        "help_table.anomaly.fork_bomb.title",
        "Child process explosion",
    ),
    (
        "help_table.anomaly.impersonation.body",
        "Reported when a program carries the name of a well-known system program but does not run from its usual location, or is not signed by its usual publisher. It is always critical. There is no numeric threshold: the rule looks at the path and at the publisher.\n\nWhat to do: this is a hint, not a verdict. KernelPulse is not an antivirus: scan the program with your antivirus, and do not stop a system program on this alert alone.",
    ),
    (
        "help_table.anomaly.impersonation.title",
        "Probable impersonation",
    ),
    (
        "help_table.anomaly.io_storm.body",
        "Reported when a process reads or writes more than {io_mib} MiB per second for at least {io_secs} s. These are the default values; they can be changed in the settings.\n\nWhat to do: it is often a copy, a backup, an update or an indexing task. Wait for it to end; if it is not expected, find which program started it.",
    ),
    ("help_table.anomaly.io_storm.title", "Disk I/O storm"),
    (
        "help_table.anomaly.memory_hog.body",
        "Reported when a process holds more than {mem_warn} % of the computer's memory (warning) or more than {mem_crit} % (critical). These are the default values; they can be changed in the settings.\n\nWhat to do: save your work in that program, then close it normally. If the computer is slow, closing it frees the memory.",
    ),
    ("help_table.anomaly.memory_hog.title", "Excessive memory"),
    (
        "help_table.anomaly.memory_leak.body",
        "Reported when the memory of a process keeps growing by more than {leak_mib} MiB per minute over a window of {leak_mins} minutes. These are the default values; they can be changed in the settings.\n\nWhat to do: restarting the program gives back the memory. If it comes back after each restart, look for an update of the program, and report it to its publisher.",
    ),
    (
        "help_table.anomaly.memory_leak.title",
        "Probable memory leak",
    ),
    (
        "help_table.anomaly.new_application.body",
        "Reported the first time an executable is seen on this computer. It is informative, and becomes a warning when the program carries no valid signature and no package manager owns it. There is no numeric threshold.\n\nWhat to do: if you just installed it, you can ignore the alert. If you do not recognise it, scan it with your antivirus. This is a hint, not a verdict.",
    ),
    (
        "help_table.anomaly.new_application.title",
        "New application",
    ),
    (
        "help_table.anomaly.stuck_io.body",
        "Reported when a process stays in uninterruptible disk wait (state D) for at least {stuck_secs} s. This is the default value; it can be changed in the settings.\n\nWhat to do: look at what the program is waiting for: a disk, a USB drive or a network share that no longer answers. It cannot be stopped until the wait ends; fixing the device or reconnecting it usually releases it.",
    ),
    ("help_table.anomaly.stuck_io.title", "Stuck in I/O"),
    (
        "help_table.anomaly.sustained_cpu.body",
        "Reported when a process keeps using more than {cpu_pct} % of one core for at least {cpu_secs} s. These are the default values; they can be changed in the settings.\n\nWhat to do: a busy program is often just working. Check in the details panel whether it is a task you started. If it stays busy for no reason, close the program normally first, and stop it only if it does not answer.",
    ),
    ("help_table.anomaly.sustained_cpu.title", "Sustained CPU"),
    (
        "help_table.anomaly.zombie.body",
        "Reported when a process has finished but its parent has not collected it for at least {stuck_secs} s. It uses almost nothing. This is the default value; it can be changed in the settings.\n\nWhat to do: usually nothing. It goes away when its parent reacts, or when the parent program is closed.",
    ),
    ("help_table.anomaly.zombie.title", "Zombie"),
    (
        "help_table.column.command.body",
        "The command line that started the process: the program and its arguments. This column cannot be sorted.\n\nSecrets found in a command line are masked before anything is stored or sent to an AI. KernelPulse shows it as plain text and never runs it.",
    ),
    ("help_table.column.command.title", "Command column"),
    (
        "help_table.column.cpu.body",
        "The share of one processor core the process uses right now. 100 % is one full core, so a busy program can go above 100 % on a computer with several cores.\n\nA high value for a short time is normal; a problem is reported only when it lasts.",
    ),
    ("help_table.column.cpu.title", "CPU column"),
    (
        "help_table.column.gpu.body",
        "The share of the graphics processor (GPU) the process uses right now, for its busiest engine. 100 % means that engine is fully used.\n\nA dash means the computer gives no measure for the GPU, which is not the same as 0 %. For a program with several instances, the figure is their sum. The history does not keep this figure: it is shown live, and for the recent minutes held in memory.",
    ),
    ("help_table.column.gpu.title", "GPU column"),
    (
        "help_table.column.mem.body",
        "The memory (RAM) the process holds right now: its resident size.\n\nIt is not the same as the virtual size shown in the details panel, which counts address space that may never be used.",
    ),
    ("help_table.column.mem.title", "Memory column"),
    (
        "help_table.column.name.body",
        "The name of the program. A name can be shared by unrelated programs, and can be chosen by anyone: it does not prove where a program comes from.\n\nThe details panel shows the full path of the file.",
    ),
    ("help_table.column.name.title", "Name column"),
    (
        "help_table.column.nice.body",
        "The scheduling priority of the process, from -20 (served first) to 19 (served last). 0 is the normal value.\n\nA program with a higher number yields to the others when the processor is busy. Click the header to sort by priority.",
    ),
    ("help_table.column.nice.title", "Priority (nice) column"),
    (
        "help_table.column.pid.body",
        "The process identifier: a number the system gives to each running program. It is reused once the program ends.\n\nIt is the number to quote to another tool to designate this exact process.",
    ),
    ("help_table.column.pid.title", "PID column"),
    (
        "help_table.column.read.body",
        "How much data the process reads from the disks, per second.\n\nA program that starts, scans files or opens a large document reads a lot for a moment: that is normal.",
    ),
    ("help_table.column.read.title", "Disk read column"),
    (
        "help_table.column.state.body",
        "One letter tells what the process is doing: R running, S sleeping (waiting for something, the normal case), D waiting for the disk, T stopped, Z zombie (finished, not yet collected by its parent), I idle.\n\nMost processes sleep most of the time: that is normal.",
    ),
    ("help_table.column.state.title", "State column"),
    (
        "help_table.column.threads.body",
        "The number of threads of the process: the independent lines of work it runs at the same time. Many programs use several; a very large number can be worth a look.",
    ),
    ("help_table.column.threads.title", "Threads column"),
    (
        "help_table.column.time.body",
        "How long the process has been running since it started.\n\nA program running for days is not a problem in itself; a program that keeps restarting shows a short time.",
    ),
    ("help_table.column.time.title", "Run time column"),
    (
        "help_table.column.user.body",
        "The account that started the process. System programs usually run under a system account, your own programs under yours.\n\nA question mark means the system did not tell (insufficient rights, or the process ended).",
    ),
    ("help_table.column.user.title", "User column"),
    (
        "help_table.column.write.body",
        "How much data the process writes to the disks, per second.\n\nSaving, downloading or installing writes a lot for a moment. A program that writes heavily for a long time is reported as a disk I/O storm.",
    ),
    ("help_table.column.write.title", "Disk write column"),
    (
        "help_table.detail.disk.body",
        "How much data the process reads from and writes to the disks, per second, right now. The graphs below show the last minutes.",
    ),
    ("help_table.detail.disk.title", "Disk read and write"),
    (
        "help_table.detail.duration.body",
        "How long the process has been running since it started.",
    ),
    ("help_table.detail.duration.title", "Running time"),
    (
        "help_table.detail.exe.body",
        "The full path of the program file on the disk. It tells where the program comes from: a system folder, an application folder, or a temporary folder.\n\nA question mark means it could not be read (insufficient rights, or the process ended).",
    ),
    ("help_table.detail.exe.title", "Executable path"),
    (
        "help_table.detail.ids.body",
        "The first number is the PID of this process. The second is the PID of its parent: the process that started it. A dash means there is none.\n\nSelect the parent in the tree view to see what launched this program.",
    ),
    (
        "help_table.detail.ids.title",
        "Process numbers (PID and parent)",
    ),
    (
        "help_table.detail.memory.body",
        "Resident is the RAM the process holds right now. Virtual is the address space it has reserved, often much larger than what it really uses.\n\nA large virtual size is not a problem by itself; watch the resident size and how it evolves.",
    ),
    (
        "help_table.detail.memory.title",
        "Memory: resident and virtual",
    ),
    (
        "help_table.detail.started.body",
        "When the process started, in your local time. A recent start time for a program you did not launch is a good reason to look closer.",
    ),
    ("help_table.detail.started.title", "Start time"),
    (
        "help_table.diag.activity.body",
        "The live load of the whole computer: the processor (total and core by core), the memory and swap, the disks and the network. The figures are refreshed with the process table.",
    ),
    ("help_table.diag.activity.title", "Diagnostic: activity"),
    (
        "help_table.diag.ai.body",
        "The AI provider chosen in the settings, and whether it is configured and reachable.\n\nNothing about your processes is sent to it until you click an analysis button yourself.",
    ),
    ("help_table.diag.ai.title", "Diagnostic: AI provider"),
    (
        "help_table.diag.capabilities.body",
        "Which measurements KernelPulse can take on this computer: available, partly available or unavailable, with the reason.\n\nSome measurements are limited without administrator rights, for example details about programs of other users; the reason says so. Nothing is broken when a measurement is limited. When the collector is running, a line that depends on rights says that the collector measures with its own rights. Windows gives temperatures to administrators only.",
    ),
    (
        "help_table.diag.capabilities.title",
        "Diagnostic: capabilities",
    ),
    (
        "help_table.diag.collector.body",
        "The collector is the small background program that records the history, even when the window is closed. This block tells whether it is running (or why not: stopped, of another version, or refused because it is not the expected program), when it last measured, how much processor and memory it uses, and any warning, such as a history that cannot be written or an automatic start that changed.\n\nWithout it, the window measures by itself, for the display only: nothing is added to the history. This block is live, like the activity block: it freezes while the display is paused.",
    ),
    ("help_table.diag.collector.title", "Diagnostic: collector"),
    (
        "help_table.diag.database.body",
        "The file that holds the history: its size and the date of the last automatic cleanup. How long the history is kept is set in the settings; older data is removed automatically.",
    ),
    (
        "help_table.diag.database.title",
        "Diagnostic: history database",
    ),
    (
        "help_table.diag.inventory.body",
        "What KernelPulse reads about this computer each time you open this tab or click Read again: its name, the operating system, the processor, the memory, the disks, the network cards and the graphics card.\n\nIt stays on this computer unless you copy the report and share it yourself.\n\nThe date at the top of the tab tells when the hardware, the capabilities, the database and the notifications were read; the activity and the collector are live. A reading that lasts more than 20 seconds is abandoned, and after two of them KernelPulse must be restarted to read again.",
    ),
    ("help_table.diag.inventory.title", "Diagnostic: hardware"),
    (
        "help_table.diag.notifications.body",
        "What KernelPulse did with its desktop notifications since the collector started: how many were sent, how many problems were grouped into a summary, how many critical ones were deferred during the start-up grace period, and how many were suppressed, with the reason.\n\nThe collector writes these totals once an hour, so the figures can be up to an hour old; with no collector running, there are none yet.\n\nThe anomaly history is also written by the collector in batches: a recent anomaly can show up late, by up to the write delay set in the settings. Past anomalies are grouped by program name there, because the history keeps no file path.",
    ),
    (
        "help_table.diag.notifications.title",
        "Diagnostic: notifications",
    ),
    (
        "help_table.ignore.body",
        "Ignoring a program tells KernelPulse to stop reporting a kind of anomaly for it, or every kind except name impersonation. Where one alert groups several programs (new applications from one folder, for example), only the chosen program leaves the group and the others stay reported. The alert disappears at once, and the program stays ignored.\n\nThe rule is bound to the path of the program file and to its publisher when it is signed, or to its fingerprint (the SHA-256 of the file) when it is not. It is never bound to the name alone: another file with the same name, or the same file replaced by a different one, is reported again.\n\nYou can remove a rule at any time from the list of ignored programs.",
    ),
    ("help_table.ignore.title", "Ignoring a program"),
];
