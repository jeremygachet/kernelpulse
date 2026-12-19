English | [Français](APPCONTROL.fr.md)

# AppControl → KernelPulse: comparison and simple-mode plan

*Study of 6 December 2026. French version: `APPCONTROL.fr.md`.*

**Context.** The current interface (htop-style) becomes the **advanced mode**. For the everyday user,
KernelPulse will have a **simple mode** inspired by [AppControl](https://www.appcontrol.com/), a task manager
for Windows 10/11 (AppControl Labs). We draw inspiration from its **features**, never from its name,
its look, its texts or its description database: everything is designed and written by us.

**"Free" objective.** Everything planned here relies on system APIs or free libraries, with no paid service
or subscription. History is limited only by the user's retention settings (AppControl: 72 h free, 14 d for $49, 30 d for $89/year).

## AppControl in brief

| | |
|---|---|
| Platforms | Windows 10/11 (and Windows Server) — **no Linux** |
| Model | Free (72 h of history); Pro $49 one-time (14 d); Pro+ $89/year, 5 PCs (30 d) |
| Central idea | A "video recorder" for resources: rewind time and see which application caused a spike |
| Weak points noted | ~150 MB of RAM (versus ~61 MB for Task Manager); history recorded only while the tool runs; no management of startup programs; some rules remain technical |

## Legend

**State in KernelPulse:** ✅ already in the prototype · 📋 already planned (task or feature number) · 🆕 new, added by this study.
**AppControl:** G = free, P = Pro, P+ = Pro+.

## 1. Monitoring and history

| AppControl feature | AC | KernelPulse | How to do it for free (Linux / Windows) | Lot |
|---|---|---|---|---|
| CPU, memory, disk in real time | G | ✅ | sysinfo | — |
| GPU in real time (history: not stored) | G | ✅ A8 (lot 2) | Windows: "GPU Engine" performance counters read through Perflib (per process: busiest kind of engine; software renderer and NPUs left out); Linux: DRM engine times per client in `/proc/<pid>/fdinfo`, else `gpu_busy_percent` (total only); no NVML; video memory not done | 2 |
| Upload / download network in real time and history | G | 📋 A6 | sysinfo (interfaces) | 1 |
| CPU / GPU temperatures, history | G / P | 📋 A9 | Linux: hwmon via sysinfo; Windows: WMI (partial coverage, depends on hardware) | 2 |
| Disk temperature | P | 🆕 | Linux: hwmon `drivetemp` / SMART (read); Windows: WMI `MSFT_StorageReliabilityCounter` | 3 |
| History browsable over time | G 72 h, P 14 d, P+ 30 d | ✅ + 📋 J (duration of choice, aggregation) | Local SQLite | 1 |
| History even when the interface is closed | ✗ (only if the tool runs) | 📋 E8 session collector | — | 1 |
| Click a point on the graph → see the applications active at that instant | G | 🆕 M3 | query on per-process samples | 1 |
| Hover over a spike → responsible application | G | 🆕 M3 | same, tooltip | 1 |
| Mouse selection of a range to zoom | G | 🆕 M3 | egui_plot | 1 |
| User idle time on the graph | G | 🆕 M3 | Windows `GetLastInputInfo`; Linux D-Bus (GNOME / KDE idle monitor, `logind IdleHint`) | 1 |
| Applications that ran and then closed | G | ✅ start / stop log | — | — |
| Pin a moment with a note | P+ | 🆕 M10 | `pins` table | 3 |
| Battery and power-hungry applications | P | 🆕 M8 | Linux `/sys/class/power_supply` + estimate from CPU time; Windows `GetSystemPowerStatus` + estimate | 2 |
| Gauges in the notification area | P | 📋 H8 | `tray-icon` crate (optional, measured cost) | 3 |
| Widgets / external screen | P+ | 🆕 | compact "always on top" window | 3 |
| Customisable dashboard | G / P | 🆕 M11 | movable egui panels | 3 |
| Command-line tool (top-style view + start log) | ? | 📋 H10 (TUI) | reading the database / IPC | 3 |

## 2. Identification of applications

| AppControl feature | AC | KernelPulse | How to do it for free | Lot |
|---|---|---|---|---|
| Plain-language description of each process | G (proprietary online database) | 🆕 M2 | 1) local metadata: Windows `FileDescription` / `CompanyName` of the executable; Linux: `.desktop` file (name, comment) and package description (`dpkg`); 2) **open database of common processes written by us** (embedded JSON, FR/EN, possible contributions); 3) "Explain with AI" button (already ✅) | 1 |
| Friendly name + application icon | G | 🆕 M2 | Windows: executable icon (`SHGetFileInfo`); Linux: theme icon via the `.desktop` file; local cache | 1 |
| Publisher, "Verified / Unsigned" signature | G | 📋 D9 | Windows: Authenticode (`WinVerifyTrust`); Linux: membership of an installed package + `dpkg --verify` | 1 (advanced part of lot 2) |
| File sheet: version, dates, path, fingerprint, owner | G | ✅ partial + 📋 D8 | SHA-256 computed on demand | 1 |
| Reporting of suspicious applications | G (online database) | 📋 F12 | local rules: unsigned, launched from a temporary folder, name imitating a system binary, executable deleted from disk | 2 |
| Explanation of system processes (vmmem, etc.) | G | 🆕 M2 | open database (above) | 1 |
| Windows services | G | 📋 D7 | Windows SCM; Linux systemd units | 2 |
| Sort by publisher, application type | G | 🆕 M1 | — | 1 |

## 3. Actions on applications

| AppControl feature | AC | KernelPulse | How to do it for free | Lot |
|---|---|---|---|---|
| Close / kill | G | ✅ + 📋 T22b (tree, all instances, tests) | — | 1 |
| Disable an application (prevent its launch) | G | 🆕 M5 | "close at launch" rule applied by the collector (without admin rights for its own processes); Windows option via system policy later | 2 |
| Block an entire publisher | G | 🆕 M5 | same rule, on the signed publisher | 2 |
| Custom rules | G | 📋 F16 | collector rules engine | 2 |
| Priority kept between two launches | P | 🆕 M6 | the collector reapplies the priority when the program starts | 2 |
| Firewall per application / publisher | P | 🆕 M7 | Windows: Windows Firewall rules (COM API, admin rights); Linux: nftables per cgroup or integration of OpenSnitch (free) — more complex | 3 |
| Allowlist for alerts | P | 📋 T19 | — | 1 |
| Monitoring pause mode | P | ✅ (interface); 🆕 collector pause | — | 1 |
| Protected system processes (what may or may not be killed) | G | 🆕 in T22b | list of critical processes; closing only after typing the exact name, never offered from an AI report | 1 |

## 4. Alerts and privacy

| AppControl feature | AC | KernelPulse | How to do it for free | Lot |
|---|---|---|---|---|
| "New application never seen" alert (especially unsigned) | G | 🆕 M4 | table of known executables (path + fingerprint); first appearance → notification | 1 |
| Camera / microphone / location access per application | G | 🟡 M9 (lot 2) | Windows: `CapabilityAccessManager\ConsentStore` registry, user and machine, read only, no admin rights, at most every 10 s (a few built-in or Store apps cannot be matched: permanently "Limited"); Linux: seen while it lasts through open video devices and sound devices (behind a sound server, the server is shown), remembered 24 h in memory; location not measured on Linux; Linux code not compiled or run yet | 2 |
| Network connections per application | G | 🟡 D3 (lot 2) | the **count** of established TCP connections and open UDP endpoints per program, at most every 5 s, no address kept; Windows: IP helper tables (`GetExtendedTcpTable` / `GetExtendedUdpTable` family); Linux: without administrator rights, other users' programs cannot be read (needs administrator rights); no throughput per program | 2 |
| "First connection of an application" alert | P | 🆕 M9 | based on connections | 2 |
| Program added to startup alert | P | 🆕 M9 | watch startup locations: Windows `Run` keys, Startup folder, scheduled tasks, services; Linux `~/.config/autostart`, `/etc/xdg/autostart`, user systemd units, crontab | 2 |
| **Manage** startup programs (enable / disable) | ✗ | 🆕 M9 | same locations, reversible changes | 2 |
| `hosts` file modification alert | P | 🆕 M9 | fingerprint of the file every minute | 2 |
| Critical temperature alert | P | 🆕 M8 | adjustable threshold | 2 |
| High-consumption alerts | — | ✅ 8 rules + 📋 F11 notifications | — | 1 |
| Notification position | G | 📋 T20 | — | 1 |
| Remote desktop alert, browser extension | P+ | — | out of scope for now | — |

## 5. Interface, AI and multi-PC

| AppControl feature | AC | KernelPulse | How to do it for free | Lot |
|---|---|---|---|---|
| Simple "applications"-oriented view | G | 🆕 M1 | see section 6 | 1 |
| Light / dark theme following the system | G | 📋 H7 | egui (system theme) | 1 |
| Global shortcut to open the tool | G | 🆕 M12 | `global-hotkey` crate (Ctrl+Shift+Esc already taken: propose Ctrl+Alt+K) | 3 |
| Multiple languages | G | 📋 T02b (FR / EN) | — | 1 |
| Query the history with one's own AI assistant (MCP, read-only) | G (1 PC), P+ (multi-PC) | 🆕 M13 | read-only local MCP server, disabled by default; works with Claude Code (already planned as a provider) | 3 |
| Built-in AI analysis of a process | ✗ ("bring your own AI") | ✅ + 📋 G0 (Claude, Gemini, Claude Code) | — | 1 |
| Several PCs, centralised alerts | P+ | 📋 J8 centralised export | — | 2 |
| Linux | ✗ | ✅ | — | — |
| Lightness | ~150 MB | 📋 L budgets (< 25 MB collector, < 80 MB interface) | — | 1 |

## 6. Simple mode — design

**Simple / Advanced** toggle in the top bar (remembered). Simple mode is the default home screen;
advanced mode is the current interface (per-core gauges, htop table, tree, signals).

1. **Timeline** at the top (M3): CPU / memory / disk curves over the chosen period
   (5 min, 1 h, 3 h, 1 day, 3 days, 14 days or 30 days: the displayed period, built in lot 2), (the network panel stays empty and the idle bands are not drawn yet); hover over a spike → "caused by Firefox (62 %)";
   click → the list below shows the applications at that moment; drag to zoom.
2. **Application list** (M1): one row per application (not per process), with icon, friendly name,
   publisher and "Verified / Unsigned" badge, impact (Low / Medium / High) instead of raw percentages,
   one-sentence description (M2). Sort by impact, name, publisher.
3. **Application sheet** on click: description, publisher, location, consumption history,
   past alerts, camera / microphone access (lot 2), connections (lot 2), and three large buttons:
   **Close**, **Disable** (lot 2), **Explain with AI**.
4. **Alert feed** (M4): new applications, anomalies, sensitive accesses, in plain language,
   each with "Ignore in future".

## 7. Summary

- **Already present or planned:** live monitoring, history (longer than AppControl), log of closed
  applications, closing, allowlist, notifications, built-in AI, multi-PC via export.
- **New, added to lot 1:** simple mode (M1), friendly identification of applications (M2),
  interactive timeline (M3), new-application alert (M4), signature advanced from lot 2 to lot 1.
- **New, lot 2:** disable / block an application or publisher (M5), priority kept (M6),
  battery and temperatures (M8), privacy and startup: camera, microphone, location, connections,
  startup programs, `hosts` file (M9).
- **New, lot 3:** firewall per application (M7), pins on the timeline (M10), customisable dashboard
  (M11), global shortcut (M12), read-only MCP server (M13).
- **KernelPulse advantages:** Linux and Windows, entirely free, history without an imposed limit,
  collection even when the interface is closed, built-in AI of your choice (Claude, Gemini, Claude Code), lighter.

## Sources

- [AppControl — official site](https://www.appcontrol.com/), [pricing](https://www.appcontrol.com/pricing/), [changelog](https://www.appcontrol.com/changelog/)
- [Pureinfotech — AppControl, alternative to Task Manager](https://pureinfotech.com/appcontrol-windows-11-task-manager-alternative/)
- [Hardware Busters — AppControl turns Task Manager into a time machine](https://hwbusters.com/news/appcontrol-turns-task-manager-into-a-time-machine/)
- [AlternativeTo — AppControl](https://alternativeto.net/software/appcontrol--power-up-your-task-manager/about)
- Not read (access denied): [Windows Report](https://windowsreport.com/appcontrol-review/), [The Windows Club](https://www.thewindowsclub.com/appcontrol-task-manager-for-pc), [TechPP](https://techpp.com/2026/03/24/appcontrol-task-manager-alternative/)
