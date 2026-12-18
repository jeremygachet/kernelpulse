//! Behaviour tests of the GUI views (lazy database opening, settings reset, AI report labels,
//! work kept off the UI thread, action enablement).

mod common;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::keys::{MemoryStore, SecretStore};
use kernelpulse_ai::{AiProvider, AiReport, ProviderKind};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::now_ts;

fn sidecars(path: &Path) -> Vec<PathBuf> {
    ["", "-wal", "-shm"]
        .iter()
        .map(|s| {
            let mut name = path.to_path_buf().into_os_string();
            name.push(s);
            PathBuf::from(name)
        })
        .collect()
}

fn remove_db(path: &Path) {
    for p in sidecars(path) {
        let _ = std::fs::remove_file(p);
    }
}

// ---------------------------------------------------------------------------------------------
// CR04: the history tab reads the database read-only and does not cache a failed opening

#[test]
fn history_tab_does_not_create_the_database() {
    let db_path = common::temp_db_path();
    let mut app = common::test_app_with_db(db_path.clone());
    app.tab = Tab::History;
    let mut harness = common::harness(app);
    harness.run();

    let created: Vec<_> = sidecars(&db_path)
        .into_iter()
        .filter(|p| p.exists())
        .collect();
    remove_db(&db_path);
    assert!(
        created.is_empty(),
        "the interface created the history database itself: {created:?}"
    );
}

#[test]
fn history_tab_recovers_after_a_failed_opening() {
    // A directory where the database should be: the opening fails.
    let db_path = common::temp_db_path();
    std::fs::create_dir(&db_path).expect("directory in place of the database");

    let mut app = common::test_app_with_db(db_path.clone());
    app.tab = Tab::History;
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("Cannot open the history");

    // The database appears (the collector created it): Refresh must retry the opening.
    std::fs::remove_dir(&db_path).expect("remove the directory");
    {
        let mut store = Store::open(&db_path).expect("database");
        store
            .record_anomalies(&[Anomaly {
                pid: 4242,
                name: "late-program".into(),
                kind: AnomalyKind::SustainedCpu,
                severity: Severity::Warning,
                message: "late anomaly message".into(),
                since: now_ts() - 30.0,
            }])
            .expect("write the anomaly");
    }
    harness.get_by_label_contains("Refresh").click();
    harness.run();
    let still_failing = harness
        .query_by_label_contains("Cannot open the history")
        .is_some();
    remove_db(&db_path);
    assert!(!still_failing, "a failed opening stayed cached");
}

// ---------------------------------------------------------------------------------------------
// CR34: restoring the defaults keeps what the settings tab does not edit

#[test]
fn restoring_every_part_keeps_ignore_rules_ui_mode_and_notice_flag() {
    use kernelpulse_core::config::{IgnoreBinding, IgnoreRule, Offer, TutorialState, UiMode};

    let mut app = common::test_app(None);
    app.tab = Tab::Settings;
    let rule = IgnoreRule {
        display_name: "my-program".into(),
        exe_path: "/usr/bin/my-program".into(),
        binding: IgnoreBinding::Publisher("Example Corp".into()),
        kind: None,
    };
    {
        let mut live = app.settings.write().unwrap();
        live.ignore = vec![rule.clone()];
        live.ui_mode = Some(UiMode::Advanced);
        live.not_antivirus_notice_seen = true;
        live.background_interval_ms = 12_345;
        live.tutorial = TutorialState {
            version_seen: 1,
            offer: Offer::Declined,
        };
        // Edited by the tab, one per card.
        live.text_scale = 1.1;
        live.refresh_ms = 4_000;
        live.flush_interval_secs = 900;
        live.thresholds.stuck_secs = 99.0;
        live.notifications = false;
        live.ai_effort = "low".into();
    }
    let language = app.settings.read().unwrap().language;
    let mut harness = common::harness(app);
    harness.run();

    for part in [
        "Appearance",
        "Collection",
        "History",
        "Alerts",
        "Desktop notifications",
        "AI analysis",
    ] {
        let reset = format!("Restore the default values: {part}");
        harness.get_by_label(&reset).scroll_to_me();
        harness.run();
        harness.get_by_label(&reset).click();
        harness.run();
    }

    let app = harness.state();
    let live = app.settings.read().unwrap().clone();
    // What the tab edits is back to its default...
    let d = kernelpulse_core::config::Settings::default();
    assert_eq!(live.theme, d.theme);
    assert_eq!(live.text_scale, d.text_scale);
    assert_eq!(live.refresh_ms, d.refresh_ms);
    assert_eq!(live.flush_interval_secs, d.flush_interval_secs);
    assert_eq!(live.thresholds, d.thresholds);
    assert!(live.notifications);
    assert_eq!(live.ai_effort, d.ai_effort);
    // ...what it does not edit is untouched.
    assert_eq!(live.ignore, vec![rule], "the ignore rules were wiped");
    assert_eq!(live.ui_mode, Some(UiMode::Advanced), "the mode was wiped");
    assert!(
        live.not_antivirus_notice_seen,
        "the first-launch notice would be shown again"
    );
    assert_eq!(live.language, language, "the language was wiped");
    assert_eq!(live.background_interval_ms, 12_345);
    assert_eq!(
        live.tutorial,
        TutorialState {
            version_seen: 1,
            offer: Offer::Declined
        },
        "the tour would be offered again"
    );
}

// ---------------------------------------------------------------------------------------------
// Helpers for the AI tab: a provider that records what it receives and waits for a gate

#[derive(Default)]
struct Received {
    /// Dossier of every analysis.
    dossiers: Mutex<Vec<String>>,
}

struct GatedProvider {
    received: Arc<Received>,
    gate: Arc<Mutex<Receiver<()>>>,
}

impl AiProvider for GatedProvider {
    fn analyze(&self, _system: &str, context: &str) -> anyhow::Result<AiReport> {
        self.received
            .dossiers
            .lock()
            .unwrap()
            .push(context.to_string());
        let _ = self
            .gate
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(10));
        Ok(AiReport {
            text: "Looks like a browser.".into(),
            model: "fake-model".into(),
            input_tokens: 10,
            output_tokens: 20,
        })
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        Ok("fake-model".into())
    }
}

/// An AI tab on `target`, with a key and a provider that waits for the returned sender.
fn ai_app(target: u32) -> (App, Arc<Received>, Sender<()>) {
    let mut app = common::test_app(None);
    app.tab = Tab::Ai;
    app.ai.target = Some(target);
    let store = Arc::new(MemoryStore::default());
    store.set(ProviderKind::ClaudeApi, "sk-test").unwrap();
    app.ai.set_store(store);
    let received = Arc::new(Received::default());
    let (tx, rx) = channel();
    let gate = Arc::new(Mutex::new(rx));
    let r = received.clone();
    app.ai
        .set_provider_builder(Arc::new(move |_settings, _lang| {
            Ok(Box::new(GatedProvider {
                received: r.clone(),
                gate: gate.clone(),
            }) as Box<dyn AiProvider>)
        }));
    (app, received, tx)
}

fn wait_until(
    h: &mut Harness<'static, App>,
    what: &str,
    cond: impl Fn(&Harness<'static, App>) -> bool,
) {
    // `step`, not `run`: a running analysis shows a spinner, which keeps repainting.
    for _ in 0..500 {
        h.step();
        if cond(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}");
}

/// Prepare the dossier, then send it. Returns once the provider has received it.
fn prepare_and_send(h: &mut Harness<'static, App>, received: &Received) {
    h.run();
    h.get_by_label_contains("Prepare").click();
    wait_until(h, "the send button is enabled", |h| {
        !h.get_by_label_contains("Send for analysis")
            .accesskit_node()
            .is_disabled()
    });
    h.get_by_label_contains("Send for analysis").click();
    wait_until(h, "the provider received the dossier", |_| {
        !received.dossiers.lock().unwrap().is_empty()
    });
}

// ---------------------------------------------------------------------------------------------
// CR35: a report stays attributed to the process it was asked for

#[test]
fn report_keeps_the_label_of_the_process_it_was_asked_for() {
    let (app, received, release) = ai_app(801);
    let mut harness = common::harness(app);
    prepare_and_send(&mut harness, &received);

    // The user moves on to another process while the analysis runs.
    {
        let app = harness.state_mut();
        app.ai.target = Some(610);
        app.ai.reset_for_target();
    }
    harness.step();
    release.send(()).unwrap();
    wait_until(&mut harness, "the report is shown", |h| {
        h.query_by_label_contains("Report for").is_some()
    });
    let node = harness.get_by_label_contains("Report for");
    let n = node.accesskit_node();
    let text = n.value().or_else(|| n.label()).unwrap_or_default();
    assert!(
        text.contains("firefox (PID 801)"),
        "the report is not attributed to the process it was asked for: {text}"
    );
}

// ---------------------------------------------------------------------------------------------
// CR40: what is sent is the question that is in the field

#[test]
fn send_never_uses_a_stale_question() {
    use eframe::egui::accesskit::Role;

    let (app, received, release) = ai_app(801);
    let mut harness = common::harness(app);
    harness.run();

    let field = harness.get_by_role(Role::TextInput);
    field.focus();
    harness.run();
    harness
        .get_by_role(Role::TextInput)
        .type_text("firstquestion");
    harness.run();
    harness.get_by_label_contains("Prepare").click();
    wait_until(&mut harness, "the dossier is prepared", |h| {
        h.query_by_label_contains("firstquestion").is_some()
            && !h
                .get_by_label_contains("Send for analysis")
                .accesskit_node()
                .is_disabled()
    });

    // The question changes after the dossier was prepared.
    harness.get_by_role(Role::TextInput).focus();
    harness.run();
    harness
        .get_by_role(Role::TextInput)
        .type_text("secondquestion");
    harness.step();
    harness.step();

    let send_enabled = !harness
        .get_by_label_contains("Send for analysis")
        .accesskit_node()
        .is_disabled();
    if send_enabled {
        harness.get_by_label_contains("Send for analysis").click();
        wait_until(&mut harness, "the provider received the dossier", |_| {
            !received.dossiers.lock().unwrap().is_empty()
        });
        let sent = received.dossiers.lock().unwrap()[0].clone();
        let _ = release.send(());
        assert!(
            sent.contains("secondquestion"),
            "a stale question was sent while the field shows another one: {sent}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// CR37 (and the AI half of CR04): preparing the dossier reads the history read-only and does not
// hold the collector lock while it touches the database

#[test]
fn prepare_does_not_create_the_database() {
    let db_path = common::temp_db_path();
    let mut app = common::test_app_with_db(db_path.clone());
    app.tab = Tab::Ai;
    app.ai.target = Some(801);
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("Prepare").click();
    harness.run();
    // The dossier is built even without a history.
    harness.get_by_label_contains("Process dossier");

    let created: Vec<_> = sidecars(&db_path)
        .into_iter()
        .filter(|p| p.exists())
        .collect();
    remove_db(&db_path);
    assert!(
        created.is_empty(),
        "the AI tab created the history database itself: {created:?}"
    );
}

/// The database is a named pipe: opening it blocks until the test lets it go, which stands for
/// a database that is busy or being migrated. While the interface is stuck there, another thread
/// (the collector) must still be able to take the shared lock.
#[cfg(target_os = "linux")]
#[test]
fn prepare_does_not_hold_the_collector_lock_while_it_reads_the_database() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("history.sqlite3");
    let made = std::process::Command::new("mkfifo")
        .arg(&db_path)
        .status()
        .expect("mkfifo");
    assert!(made.success());

    let mut app = common::test_app_with_db(db_path.clone());
    app.tab = Tab::Ai;
    app.ai.target = Some(801);
    let shared = app.collector.shared.clone();
    let mut harness = common::harness(app);
    harness.run();

    let lock_was_free = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let watcher = {
        let lock_was_free = lock_was_free.clone();
        let done = done.clone();
        let fifo = db_path.clone();
        std::thread::spawn(move || {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut tick = 0;
            while !done.load(Ordering::SeqCst) {
                // After 1.5 s the interface is stuck at the opening of the database.
                if tick == 15 && shared.try_lock().is_ok() {
                    lock_was_free.store(true, Ordering::SeqCst);
                }
                // Then keep bytes flowing, so that the opening ends whichever way it is made
                // (a reader waits for a writer; a read-write opener reads what is written).
                if tick >= 15 {
                    // O_NONBLOCK (Linux): fails instead of waiting when nobody reads.
                    let opened = std::fs::OpenOptions::new()
                        .write(true)
                        .custom_flags(0o4000)
                        .open(&fifo);
                    if let Ok(mut w) = opened {
                        let _ = w.write_all(&[0u8; 4096]);
                    }
                }
                tick += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
        })
    };
    harness.get_by_label_contains("Prepare").click();
    harness.run();
    done.store(true, Ordering::SeqCst);
    watcher.join().unwrap();
    assert!(
        lock_was_free.load(Ordering::SeqCst),
        "the collector lock was held while the history database was being opened"
    );
}

// ---------------------------------------------------------------------------------------------
// CR36: the signature of the program of an anomaly is checked in the background

/// An identity provider that records the thread of every call and waits for a gate.
struct SlowIdentity {
    threads: Arc<Mutex<Vec<std::thread::ThreadId>>>,
    gate: Mutex<Receiver<()>>,
    signature: kernelpulse_core::identity::Signature,
}

impl kernelpulse::ui::simple::IdentityProvider for SlowIdentity {
    fn identify(
        &self,
        exe: &Path,
        _lang: kernelpulse_core::lang::Lang,
    ) -> kernelpulse_core::identity::AppIdentity {
        self.threads
            .lock()
            .unwrap()
            .push(std::thread::current().id());
        let _ = self
            .gate
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(5));
        kernelpulse_core::identity::AppIdentity {
            display_name: exe.display().to_string(),
            publisher: None,
            signature: self.signature.clone(),
            description: None,
            icon_key: None,
            package: None,
            impersonation: None,
        }
    }
}

#[test]
fn signature_check_runs_off_the_ui_thread_and_off_the_lock() {
    use kernelpulse_core::identity::Signature;

    let mut snapshot = common::fixture_snapshot();
    for p in &mut snapshot.processes {
        if p.pid == 801 {
            p.exe = Some("/opt/firefox/firefox".into());
        }
    }
    let mut app = kernelpulse::ui::App::new_for_test(
        common::test_settings(None),
        snapshot,
        common::temp_db_path(),
    );
    app.collector
        .shared
        .lock()
        .unwrap()
        .analyzer
        .active
        .push(Anomaly {
            pid: 801,
            name: "firefox".into(),
            kind: AnomalyKind::NewApplication,
            severity: Severity::Info,
            message: "injected anomaly".into(),
            since: common::FIXTURE_TS - 60.0,
        });
    let threads = Arc::new(Mutex::new(Vec::new()));
    let (release, gate) = channel();
    app.set_identity_provider(Box::new(SlowIdentity {
        threads: threads.clone(),
        gate: Mutex::new(gate),
        signature: Signature::Verified {
            signer: "Mozilla Corporation".into(),
        },
    }));
    app.tab = Tab::Problems;
    let shared = app.collector.shared.clone();
    let mut harness = common::harness(app);
    // Information alerts are hidden until the chip is clicked.
    harness.run();
    harness.get_by_label_contains("info alerts (1)").click();

    // The check is stuck: the frame must still be drawn, and the collector lock must be free.
    let started = std::time::Instant::now();
    harness.step();
    harness.step();
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the frame waited for the signature check"
    );
    assert!(
        shared.try_lock().is_ok(),
        "the collector lock is held while the signature is checked"
    );
    // Until it is known, the program counts as unverified.
    harness.get_by_label_contains("Scan it with your antivirus");

    wait_until(&mut harness, "the check was started", |_| {
        !threads.lock().unwrap().is_empty()
    });
    let ui_thread = std::thread::current().id();
    assert!(
        threads.lock().unwrap().iter().all(|t| *t != ui_thread),
        "the signature was checked on the UI thread"
    );

    // Once the signature is verified, the hint goes away.
    release.send(()).unwrap();
    wait_until(&mut harness, "the verified program loses the hint", |h| {
        h.query_by_label_contains("Scan it with your antivirus")
            .is_none()
    });
}

// ---------------------------------------------------------------------------------------------
// CR41: Terminate only targets the process the anomaly was raised for

fn problems_app_with(anomaly: Anomaly) -> App {
    let mut app = common::test_app(None);
    app.collector
        .shared
        .lock()
        .unwrap()
        .analyzer
        .active
        .push(anomaly);
    app.tab = Tab::Problems;
    app
}

fn terminate_is_enabled(app: App) -> bool {
    let mut harness = common::harness(app);
    harness.run();
    let button = harness.get_by_role_and_label(eframe::egui::accesskit::Role::Button, "Terminate");
    !button.accesskit_node().is_disabled()
}

#[test]
fn terminate_is_enabled_for_the_flagged_process() {
    // Control: same pid, same name, the process started before the anomaly.
    let app = problems_app_with(Anomaly {
        pid: 801,
        name: "firefox".into(),
        kind: AnomalyKind::MemoryHog,
        severity: Severity::Warning,
        message: "injected anomaly".into(),
        since: common::FIXTURE_TS - 60.0,
    });
    assert!(terminate_is_enabled(app));
}

#[test]
fn terminate_is_disabled_when_the_pid_now_belongs_to_another_program() {
    // The anomaly was raised for "oldprogram" (pid 801), which exited; the pid is now firefox.
    let app = problems_app_with(Anomaly {
        pid: 801,
        name: "oldprogram".into(),
        kind: AnomalyKind::MemoryHog,
        severity: Severity::Warning,
        message: "injected anomaly".into(),
        since: common::FIXTURE_TS - 60.0,
    });
    assert!(
        !terminate_is_enabled(app),
        "Terminate targets a program that is not the flagged one"
    );
}

#[test]
fn terminate_is_disabled_when_the_process_started_after_the_anomaly() {
    // Same name, but the process with this pid started (fixture: 1_699_990_801) after the
    // anomaly was first seen: it is a new process that got the pid.
    let app = problems_app_with(Anomaly {
        pid: 801,
        name: "firefox".into(),
        kind: AnomalyKind::MemoryHog,
        severity: Severity::Warning,
        message: "injected anomaly".into(),
        since: 1_699_990_000.0,
    });
    assert!(
        !terminate_is_enabled(app),
        "Terminate targets a process that started after the anomaly"
    );
}

// ---------------------------------------------------------------------------------------------
// CR38: the AI status of the Diagnostic tab is read again when the tab is shown again

struct DiagWorld {
    ui: kernelpulse::ui::diagnostic_view::DiagnosticUi,
    input: kernelpulse::ui::diagnostic_view::DiagnosticInput,
    settings: kernelpulse_core::config::Settings,
    shown: bool,
}

#[test]
fn diagnostic_ai_status_follows_a_key_saved_while_the_tab_was_hidden() {
    use kernelpulse::ui::diagnostic_view::{AiState, DbInfo, DiagnosticInput, DiagnosticUi, show};
    use kernelpulse::ui::live::SourceMode;
    use kernelpulse_core::diag::Inventory;

    let store = Arc::new(MemoryStore::default());
    let mut ui = DiagnosticUi::default();
    ui.set_store(store.clone());
    ui.set_env(Arc::new(|_| None));
    ui.set_cli_detector(Arc::new(|| None));
    let world = DiagWorld {
        ui,
        input: DiagnosticInput {
            inventory: Inventory::default(),
            system: common::fixture_snapshot().system,
            capabilities: Vec::new(),
            source: SourceMode::Fixed,
            status: None,
            db: DbInfo::default(),
            notify: Default::default(),
            now: common::FIXTURE_TS,
        },
        settings: common::test_settings(None),
        shown: true,
    };
    let mut harness = Harness::builder()
        .with_size(eframe::egui::Vec2::new(1100.0, 3200.0))
        .with_context_setup(|ctx| kernelpulse::ui::init_context(ctx, Default::default(), 1.0))
        .build_ui_state(
            |ui, w: &mut DiagWorld| {
                if w.shown {
                    show(ui, &mut w.ui, &w.input, &w.settings);
                } else {
                    ui.label("another tab");
                }
            },
            world,
        );

    let settle = |h: &mut Harness<'static, DiagWorld>, want: AiState| {
        for _ in 0..300 {
            h.run();
            if h.state().ui.ai_state() == &want {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    assert!(
        settle(&mut harness, AiState::NotConfigured),
        "no key yet: not configured"
    );

    // The user leaves the tab, saves a key in the settings, and comes back.
    harness.state_mut().shown = false;
    harness.run();
    store.set(ProviderKind::ClaudeApi, "sk-test").unwrap();
    harness.state_mut().shown = true;
    assert!(
        settle(&mut harness, AiState::Configured),
        "the tab still shows the old status: {:?}",
        harness.state().ui.ai_state()
    );
}

// ---------------------------------------------------------------------------------------------
// CR39: the manual purge runs off the UI thread

struct GatedMaintenance {
    started: std::sync::atomic::AtomicBool,
    gate: Mutex<Receiver<()>>,
}

impl kernelpulse_core::ipc::MaintenanceRunner for GatedMaintenance {
    fn run_now(&self) -> anyhow::Result<kernelpulse_core::ipc::MaintenanceReport> {
        self.started
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self
            .gate
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(5));
        Ok(kernelpulse_core::ipc::MaintenanceReport {
            purged_rows: 42,
            size_bytes: 1024,
        })
    }

    fn reload_settings(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[test]
fn manual_purge_does_not_block_the_frame() {
    let mut app = common::test_app(None);
    app.tab = Tab::Settings;
    let (release, gate) = channel();
    let runner = Arc::new(GatedMaintenance {
        started: std::sync::atomic::AtomicBool::new(false),
        gate: Mutex::new(gate),
    });
    app.maintenance = runner.clone();
    let mut harness = common::harness(app);
    harness.run();

    harness.get_by_label_contains("Purge now").click();
    harness.run();
    let started = std::time::Instant::now();
    harness.get_by_label("Purge").click();
    // `step`: the frames of a running purge keep repainting.
    harness.step();
    harness.step();
    let elapsed = started.elapsed();
    let _ = release.send(());
    assert!(
        elapsed < Duration::from_secs(3),
        "the frame waited {elapsed:?} for the purge"
    );

    // The purge goes on in the background and its result is shown once it ends.
    wait_until(&mut harness, "the purge is reported", |h| {
        h.query_by_label_contains("Purge done").is_some()
    });
    assert!(runner.started.load(std::sync::atomic::Ordering::SeqCst));
}
