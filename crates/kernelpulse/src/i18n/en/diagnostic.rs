//! English catalog, domain `diagnostic`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "diagnostic.activity.none",
        "Not measured yet: no sample has arrived",
    ),
    ("diagnostic.activity.title", "Activity"),
    ("diagnostic.ai.check", "Check"),
    ("diagnostic.ai.checking", "Checking..."),
    ("diagnostic.ai.configured", "Configured, not checked yet"),
    ("diagnostic.ai.not_configured", "Not configured"),
    ("diagnostic.ai.provider", "Provider: {name}"),
    ("diagnostic.ai.reachable", "Reachable ({detail})"),
    ("diagnostic.ai.reading", "Reading the configuration..."),
    ("diagnostic.ai.title", "AI provider"),
    ("diagnostic.ai.unreachable", "Unreachable: {error}"),
    (
        "diagnostic.ai.worker_stopped",
        "the check stopped unexpectedly",
    ),
    ("diagnostic.cap.available", "Available"),
    ("diagnostic.cap.partial", "Limited"),
    ("diagnostic.cap.unavailable", "Unavailable"),
    ("diagnostic.cap.unknown", "Not known"),
    ("diagnostic.capabilities.title", "Capabilities"),
    (
        "diagnostic.collector.absent",
        "Collector stopped \u{2014} live data only",
    ),
    (
        "diagnostic.collector.connecting",
        "Looking for the collector\u{2026}",
    ),
    (
        "diagnostic.collector.consumption",
        "Collector usage: CPU {cpu} %, memory {mem}",
    ),
    ("diagnostic.collector.delay", "Delay: {secs} s"),
    (
        "diagnostic.collector.fixed",
        "Fixed data (no collector involved)",
    ),
    (
        "diagnostic.collector.last_sample",
        "Last sample: {age} s ago",
    ),
    (
        "diagnostic.collector.no_status",
        "Collector connected, its state has not arrived yet",
    ),
    (
        "diagnostic.collector.refused",
        "Collector refused \u{2014} unexpected program, the interface samples by itself",
    ),
    (
        "diagnostic.collector.running",
        "Collector running (PID {pid})",
    ),
    (
        "diagnostic.collector.store_error",
        "History not written: {error}",
    ),
    ("diagnostic.collector.title", "Collector"),
    ("diagnostic.copied", "Report copied"),
    ("diagnostic.copy_report", "Copy the diagnostic report"),
    (
        "diagnostic.cpu.breakdown",
        "CPU time: user {user} %, system {system} %, I/O wait {iowait} %, interrupts {irq} %, stolen {steal} %, idle {idle} %",
    ),
    (
        "diagnostic.cpu.breakdown_none",
        "CPU time breakdown: not available on this system",
    ),
    ("diagnostic.cpu.core", "CPU {n}"),
    ("diagnostic.db.last_purge", "Last purge: {when}"),
    ("diagnostic.db.never", "never"),
    ("diagnostic.db.no_file", "no history file yet"),
    ("diagnostic.db.size", "Size: {size}"),
    ("diagnostic.db.title", "History database"),
    (
        "diagnostic.db.unreadable",
        "Not measured: the database could not be read ({error})",
    ),
    (
        "diagnostic.disks.io",
        "Disk throughput: read {read}, write {write}",
    ),
    ("diagnostic.disks.usage", "{mount}: {free} free of {total}"),
    (
        "diagnostic.inv.cores",
        "{physical} physical cores, {logical} logical CPUs",
    ),
    (
        "diagnostic.inv.cores_none",
        "Cores: not measured (no figure from the system)",
    ),
    ("diagnostic.inv.cpu", "Processor: {name}"),
    (
        "diagnostic.inv.disk",
        "Disk: {name} ({mount}, {fs}, {size})",
    ),
    ("diagnostic.inv.disk_none", "Disk: none found"),
    ("diagnostic.inv.freq", "Maximum frequency: {mhz} MHz"),
    (
        "diagnostic.inv.freq_none",
        "Maximum frequency: not measured (no figure from the system)",
    ),
    ("diagnostic.inv.gpu", "Graphics: {name}"),
    (
        "diagnostic.inv.gpu_none",
        "Graphics: no information available",
    ),
    (
        "diagnostic.inv.gpu_vram",
        "Graphics: {name} ({vram} video memory)",
    ),
    ("diagnostic.inv.host", "Computer: {name}"),
    ("diagnostic.inv.kernel", "Kernel: {name}"),
    ("diagnostic.inv.memory", "Memory: {mem}, swap {swap}"),
    (
        "diagnostic.inv.memory_none",
        "Memory: not measured (no figure from the system)",
    ),
    ("diagnostic.inv.net", "Network interface: {name}"),
    (
        "diagnostic.inv.net_mac",
        "Network interface: {name} ({mac})",
    ),
    ("diagnostic.inv.net_none", "Network interface: none found"),
    ("diagnostic.inv.os", "System: {name}"),
    ("diagnostic.inventory.title", "Hardware"),
    ("diagnostic.live", "Activity and collector: live."),
    (
        "diagnostic.mem.available",
        "Available without swapping: {size}",
    ),
    ("diagnostic.mem.cache", "Cache and buffers: {size}"),
    (
        "diagnostic.mem.cache_none",
        "Cache and buffers: not measured (no figure from the system)",
    ),
    ("diagnostic.mem.swap", "Swap: {used} of {total}"),
    (
        "diagnostic.mem.swap_io",
        "Swap traffic: in {sin}, out {sout}",
    ),
    (
        "diagnostic.mem.swap_io_none",
        "Swap traffic: not measured (no figure from the system)",
    ),
    ("diagnostic.mem.used", "Memory used: {used} of {total}"),
    ("diagnostic.metric.access.camera", "Camera use by program"),
    (
        "diagnostic.metric.access.location",
        "Location use by program",
    ),
    (
        "diagnostic.metric.access.microphone",
        "Microphone use by program",
    ),
    ("diagnostic.metric.collector.history", "History recording"),
    ("diagnostic.metric.cpu.breakdown", "CPU time breakdown"),
    ("diagnostic.metric.gpu.usage", "GPU usage"),
    (
        "diagnostic.metric.io.other_users",
        "Disk activity of other users' programs",
    ),
    (
        "diagnostic.metric.net.connections",
        "Network connections by program",
    ),
    (
        "diagnostic.metric.sensors.temperature",
        "Temperature sensors",
    ),
    ("diagnostic.metric.unknown", "Metric {key}"),
    ("diagnostic.net.rate", "{name}: received {rx}, sent {tx}"),
    (
        "diagnostic.not_measured",
        "not measured (no answer from the system)",
    ),
    ("diagnostic.notify.deferred", "Deferred: {n}"),
    (
        "diagnostic.notify.empty",
        "No notification statistics yet. The collector writes them once an hour: it is either not running, or it started less than an hour ago.",
    ),
    ("diagnostic.notify.grouped", "Grouped into a summary: {n}"),
    (
        "diagnostic.notify.period",
        "Totals since {since}, written at {updated} (once an hour).",
    ),
    (
        "diagnostic.notify.reason.cooldown",
        "too soon after the previous one of this kind",
    ),
    (
        "diagnostic.notify.reason.episode",
        "already notified for this episode",
    ),
    (
        "diagnostic.notify.reason.grace_ended",
        "episode over before the end of the start-up grace period",
    ),
    (
        "diagnostic.notify.reason.kind_muted",
        "kind switched off, or Silent level",
    ),
    (
        "diagnostic.notify.reason.severity",
        "below the notification level",
    ),
    ("diagnostic.notify.reason.snoozed", "notifications paused"),
    ("diagnostic.notify.reason.unknown", "other reason ({key})"),
    ("diagnostic.notify.reason_line", "{reason}: {n}"),
    ("diagnostic.notify.sent", "Sent: {n}"),
    ("diagnostic.notify.suppressed", "Suppressed: {n}"),
    ("diagnostic.notify.title", "Notifications"),
    (
        "diagnostic.notify.unreadable",
        "Not measured: these figures are kept in the history database, which could not be read",
    ),
    (
        "diagnostic.paused",
        "Activity and collector: frozen, the display is paused.",
    ),
    (
        "diagnostic.read_at",
        "Hardware, capabilities, database and notifications read on {when}.",
    ),
    (
        "diagnostic.read_blocked",
        "Two readings did not end. Restart KernelPulse to read this computer again.",
    ),
    (
        "diagnostic.read_failed",
        "The reading could not be completed. Try again.",
    ),
    (
        "diagnostic.read_none",
        "Hardware, capabilities, database and notifications: not read.",
    ),
    ("diagnostic.reading", "Reading this computer\u{2026}"),
    (
        "diagnostic.reason.access_denied",
        "Access denied by the system",
    ),
    (
        "diagnostic.reason.collector_not_running",
        "The collector is not running",
    ),
    (
        "diagnostic.reason.collector_other_version",
        "A collector of another version is running: its state cannot be read",
    ),
    (
        "diagnostic.reason.collector_own_rights",
        "Measured by the collector, with its own rights; completeness not known",
    ),
    (
        "diagnostic.reason.collector_refused",
        "The program that answers is not the expected collector: it is refused",
    ),
    (
        "diagnostic.reason.collector_state_pending",
        "The state of the collector has not arrived yet",
    ),
    (
        "diagnostic.reason.gpu_busy_percent",
        "Source: one figure of the graphics driver for the whole computer, nothing per program",
    ),
    (
        "diagnostic.reason.gpu_drm_clients",
        "Source: the graphics driver (DRM), program by program",
    ),
    (
        "diagnostic.reason.gpu_drm_clients_collector",
        "Source: the graphics driver (DRM), for the programs the collector can read",
    ),
    (
        "diagnostic.reason.gpu_drm_clients_own",
        "Source: the graphics driver (DRM), for your own programs only",
    ),
    (
        "diagnostic.reason.gpu_engine_counters",
        "Source: Windows GPU engine counters",
    ),
    (
        "diagnostic.reason.gpu_no_counters",
        "The graphics driver publishes no usage figure",
    ),
    (
        "diagnostic.reason.history_write_failed",
        "The collector cannot write the history",
    ),
    (
        "diagnostic.reason.needs_admin",
        "Needs administrator rights",
    ),
    (
        "diagnostic.reason.no_access_records",
        "Windows keeps no record of it on this computer",
    ),
    ("diagnostic.reason.no_device_detected", "No device detected"),
    ("diagnostic.reason.no_gpu_detected", "No GPU detected"),
    (
        "diagnostic.reason.no_sensors_detected",
        "No sensor detected",
    ),
    (
        "diagnostic.reason.not_supported_on_os",
        "Not supported on this operating system",
    ),
    (
        "diagnostic.reason.records_partly_refused",
        "Windows refuses to show some of its records",
    ),
    (
        "diagnostic.reason.sensors_need_admin",
        "If this computer has temperature sensors, Windows gives them to administrators only",
    ),
    (
        "diagnostic.reason.some_apps_unmatched",
        "Some built-in Windows or Store apps may be missing",
    ),
    (
        "diagnostic.reason.through_sound_server",
        "Through a sound server, the server is shown instead of the program",
    ),
    (
        "diagnostic.reason.through_video_devices",
        "Seen through open video devices, which are not always cameras; programs of other users need administrator rights",
    ),
    ("diagnostic.reason.unknown", "Reason {key}"),
    ("diagnostic.refresh", "Read again"),
    ("diagnostic.report.title", "KernelPulse diagnostic report"),
    ("diagnostic.title", "Diagnostic"),
    (
        "diagnostic.unread",
        "Not measured: this computer could not be read",
    ),
    (
        "diagnostic.warning.autostart_exe_missing",
        "The automatic start program is missing",
    ),
    (
        "diagnostic.warning.autostart_hash_changed",
        "The automatic start program changed since it was installed",
    ),
    (
        "diagnostic.warning.autostart_record_missing",
        "The automatic start program cannot be verified: its record is missing",
    ),
    (
        "diagnostic.warning.data_dir_exposed",
        "The data folder can be written to by other users",
    ),
    ("diagnostic.warning.unknown", "Unknown warning ({key})"),
];
