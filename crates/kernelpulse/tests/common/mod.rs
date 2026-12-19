//! Shared helpers for the headless GUI tests.
//!
//! Every GUI test builds its app through [`test_app`]: no collector thread, no access to the real
//! settings, the real history database or the real processes of the machine.

#![allow(dead_code)] // each test binary uses a different subset of these helpers

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::{self, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::i18n;
use kernelpulse::ui::tour::model::TOUR_VERSION;
use kernelpulse::ui::{self, App};
use kernelpulse_core::config::{Offer, Settings, ThemePref, TutorialState, UiMode};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{ProcInfo, ProcState, Snapshot, SystemStats};

/// Window size used by every GUI test.
pub const WINDOW_SIZE: Vec2 = Vec2::new(1440.0, 900.0);

/// Timestamp of the fixture snapshot (Unix seconds).
pub const FIXTURE_TS: f64 = 1_700_000_000.0;

/// One fixture process: (pid, ppid, name, user, state, cpu %, memory MiB).
type FixtureProc = (
    u32,
    Option<u32>,
    &'static str,
    &'static str,
    ProcState,
    f32,
    u64,
);

const FIXTURE_PROCS: &[FixtureProc] = &[
    (1, None, "systemd", "root", ProcState::Sleeping, 0.1, 12),
    (2, Some(1), "kthreadd", "root", ProcState::Sleeping, 0.0, 0),
    (
        180,
        Some(1),
        "systemd-journald",
        "root",
        ProcState::Sleeping,
        0.2,
        48,
    ),
    (
        205,
        Some(1),
        "systemd-udevd",
        "root",
        ProcState::Sleeping,
        0.0,
        14,
    ),
    (
        310,
        Some(1),
        "dbus-daemon",
        "messagebus",
        ProcState::Sleeping,
        0.1,
        9,
    ),
    (
        322,
        Some(1),
        "NetworkManager",
        "root",
        ProcState::Sleeping,
        0.3,
        36,
    ),
    (340, Some(1), "sshd", "root", ProcState::Sleeping, 0.0, 11),
    (411, Some(1), "cron", "root", ProcState::Sleeping, 0.0, 4),
    (520, Some(1), "gdm3", "root", ProcState::Sleeping, 0.0, 22),
    (
        610,
        Some(520),
        "gnome-shell",
        "alice",
        ProcState::Running,
        12.5,
        612,
    ),
    (
        655,
        Some(610),
        "Xwayland",
        "alice",
        ProcState::Running,
        3.2,
        96,
    ),
    (
        700,
        Some(1),
        "pipewire",
        "alice",
        ProcState::Sleeping,
        1.1,
        18,
    ),
    (
        702,
        Some(1),
        "pulseaudio",
        "alice",
        ProcState::Sleeping,
        0.4,
        25,
    ),
    (
        801,
        Some(610),
        "firefox",
        "alice",
        ProcState::Running,
        41.0,
        1450,
    ),
    (
        822,
        Some(801),
        "Web Content",
        "alice",
        ProcState::Running,
        18.4,
        780,
    ),
    (
        823,
        Some(801),
        "Web Content",
        "alice",
        ProcState::Sleeping,
        2.0,
        410,
    ),
    (
        840,
        Some(801),
        "RDD Process",
        "alice",
        ProcState::Sleeping,
        0.3,
        64,
    ),
    (
        900,
        Some(610),
        "code",
        "alice",
        ProcState::Running,
        8.7,
        920,
    ),
    (
        915,
        Some(900),
        "code-helper",
        "alice",
        ProcState::Sleeping,
        1.4,
        300,
    ),
    (
        940,
        Some(610),
        "gnome-terminal",
        "alice",
        ProcState::Sleeping,
        0.6,
        70,
    ),
    (941, Some(940), "bash", "alice", ProcState::Sleeping, 0.0, 6),
    (
        960,
        Some(941),
        "cargo",
        "alice",
        ProcState::Running,
        96.0,
        210,
    ),
    (
        961,
        Some(960),
        "rustc",
        "alice",
        ProcState::Running,
        250.0,
        1900,
    ),
    (
        1000,
        Some(1),
        "postgres",
        "postgres",
        ProcState::Sleeping,
        0.4,
        130,
    ),
    (
        1010,
        Some(1000),
        "pg-checkpointer",
        "postgres",
        ProcState::DiskSleep,
        0.2,
        60,
    ),
    (
        1020,
        Some(1),
        "docker",
        "root",
        ProcState::Sleeping,
        0.9,
        85,
    ),
    (
        1100,
        Some(1),
        "backup-sync",
        "alice",
        ProcState::DiskSleep,
        0.1,
        40,
    ),
    (
        1150,
        Some(1),
        "old-worker",
        "alice",
        ProcState::Zombie,
        0.0,
        0,
    ),
    (
        1200,
        Some(1),
        "paused-job",
        "alice",
        ProcState::Stopped,
        0.0,
        33,
    ),
    (
        1250,
        Some(1),
        "idle-kthread",
        "root",
        ProcState::Idle,
        0.0,
        0,
    ),
    (1300, Some(1), "mystery", "alice", ProcState::Other, 0.0, 5),
    (1400, Some(1), "snapd", "root", ProcState::Sleeping, 0.1, 55),
    (1410, Some(1), "cupsd", "root", ProcState::Sleeping, 0.0, 10),
    (
        1420,
        Some(1),
        "avahi-daemon",
        "avahi",
        ProcState::Sleeping,
        0.0,
        6,
    ),
    (
        1430,
        Some(1),
        "bluetoothd",
        "root",
        ProcState::Sleeping,
        0.0,
        8,
    ),
    (
        1440,
        Some(1),
        "polkitd",
        "polkitd",
        ProcState::Sleeping,
        0.0,
        14,
    ),
    (
        1450,
        Some(1),
        "rsyslogd",
        "syslog",
        ProcState::Sleeping,
        0.0,
        7,
    ),
    (
        1460,
        Some(1),
        "udisksd",
        "root",
        ProcState::Sleeping,
        0.0,
        17,
    ),
    (
        1470,
        Some(1),
        "upowerd",
        "root",
        ProcState::Sleeping,
        0.0,
        9,
    ),
    (
        1480,
        Some(1),
        "wpa_supplicant",
        "root",
        ProcState::Sleeping,
        0.0,
        6,
    ),
];

/// Deterministic snapshot: 8 cores and about 40 processes in varied states.
pub fn fixture_snapshot() -> Snapshot {
    let per_core = vec![62.0, 35.5, 88.0, 12.0, 47.5, 71.0, 5.0, 93.5];
    let processes: Vec<ProcInfo> = FIXTURE_PROCS
        .iter()
        .map(|&(pid, ppid, name, user, state, cpu, mem_mib)| ProcInfo {
            pid,
            ppid,
            name: name.to_string(),
            exe: Some(format!("/usr/bin/{name}")),
            cmd: vec![format!("/usr/bin/{name}"), "--fixture".to_string()],
            user: Some(user.to_string()),
            state,
            cpu,
            mem: mem_mib * 1024 * 1024,
            vmem: mem_mib * 3 * 1024 * 1024,
            threads: Some(1 + (pid % 7) as usize),
            read_bps: f64::from(pid % 5) * 10_240.0,
            write_bps: f64::from(pid % 3) * 20_480.0,
            start_time: 1_699_990_000 + u64::from(pid),
            run_time: 10_000 - u64::from(pid.min(9_000)),
            nice: Some(0),
        })
        .collect();
    let system = SystemStats {
        ts: FIXTURE_TS,
        cpu_total: per_core.iter().sum::<f32>() / per_core.len() as f32,
        per_core,
        mem_total: 16 * 1024 * 1024 * 1024,
        mem_used: 9 * 1024 * 1024 * 1024,
        swap_total: 4 * 1024 * 1024 * 1024,
        swap_used: 512 * 1024 * 1024,
        load: [1.25, 0.9, 0.75],
        uptime: 93_784,
        proc_count: processes.len(),
        thread_count: 180,
        running_count: processes
            .iter()
            .filter(|p| p.state == ProcState::Running)
            .count(),
        host_name: "testhost".to_string(),
        os_name: "TestOS 1.0".to_string(),
        ..Default::default()
    };
    Snapshot {
        system,
        processes,
        extras: Default::default(),
    }
}

/// A database path unique to this call, inside the system temporary directory.
/// The file is not created: the app (or the test) creates it when needed.
pub fn temp_db_path() -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "kernelpulse-test-{}-{n}.sqlite3",
        std::process::id()
    ))
}

/// Settings used by every GUI test: defaults, with the theme, the language (English), the
/// interface mode (advanced), the first-launch notice and the tour offer frozen so that no test depends on the
/// machine it runs on, nor on the first-launch flow (which has its own tests).
pub fn test_settings(theme: Option<ThemePref>) -> Settings {
    Settings {
        theme: theme.unwrap_or(ThemePref::Dark),
        language: Some(Lang::En),
        not_antivirus_notice_seen: true,
        ui_mode: Some(UiMode::Advanced),
        // The tour is frozen as done: its offer card would appear in every test and in every
        // reference screenshot (the first-launch flow has its own tests, in `tour_flow.rs`).
        tutorial: TutorialState {
            version_seen: TOUR_VERSION,
            offer: Offer::Done,
        },
        ..Settings::default()
    }
}

/// App wired for tests: fixed snapshot, dark theme, given database path.
pub fn test_app_with_db(db_path: PathBuf) -> App {
    App::new_for_test(test_settings(None), fixture_snapshot(), db_path)
}

/// App wired for tests: fixed snapshot, unused temporary database path. The theme is frozen to
/// dark unless the test passes one.
pub fn test_app(theme: Option<ThemePref>) -> App {
    App::new_for_test(test_settings(theme), fixture_snapshot(), temp_db_path())
}

/// Headless harness around the app, with a 1440x900 window, fonts and theme set up like the real
/// application does at start-up. Missing glyphs panic (the default policy of the harness).
pub fn harness(app: App) -> Harness<'static, App> {
    let (pref, scale) = {
        let s = app.settings.read().expect("settings lock");
        (s.theme, s.text_scale)
    };
    let theme = match pref {
        ThemePref::Light => egui::Theme::Light,
        ThemePref::Dark | ThemePref::System => egui::Theme::Dark,
    };
    Harness::builder()
        .with_size(WINDOW_SIZE)
        .with_theme(theme)
        .with_render_cursor(false)
        .with_context_setup(move |ctx| ui::init_context(ctx, pref, scale))
        .build_eframe(|_cc| app)
}

/// [`harness`] on the Settings tab, once the checks this page starts on worker threads when it
/// opens are over (the AI provider, the write buffer of the collector): a late answer would
/// repaint in the middle of a test.
pub fn settings_harness(app: App) -> Harness<'static, App> {
    let checking = [Lang::En, Lang::Fr]
        .map(|lang| i18n::lookup(lang, "settings.ai_checking").expect("catalog key"));
    let mut harness = harness(app);
    for _ in 0..300 {
        harness.run_ok();
        if !harness.state().retention_ui.asking_collector()
            && checking
                .iter()
                .all(|text| harness.query_by_label(text).is_none())
        {
            return harness;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the first checks of the page did not end");
}

/// Directory of the reference snapshots of the current operating system.
pub fn snapshot_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join(std::env::consts::OS)
}

/// Steps the Settings tab (in English) until its two background reads are shown: the state of the
/// AI provider, which keeps the buttons of the AI section disabled until then, and the answer of
/// the collector about its write buffer, which adds a line and moves what is under it. A click
/// made before that is lost.
pub fn wait_for_settings(h: &mut Harness<'static, App>) {
    use egui_kittest::kittest::Queryable;
    for _ in 0..500 {
        h.step();
        if h.query_by_label_contains("Checking…").is_none()
            && h.query_by_label_contains("The collector is not running: nothing")
                .is_some()
        {
            h.run();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the Settings tab never finished loading");
}
