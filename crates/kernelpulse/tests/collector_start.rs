//! The banner of an absent collector (E2): the last record, the advice about the automatic
//! start, and the button that starts the collector. No test starts a real one.

mod common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::collector_start::{
    CollectorControl, StartError, SystemCollector, start_in_folder,
};
use kernelpulse::ui::live::{FallbackReason, SourceMode};
use kernelpulse::ui::local_time::format_local;
use kernelpulse::ui::simple::AUTOSTART_COMMAND;
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::config::{Settings, UiMode};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::client::COLLECTOR_EXE;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::SystemStats;

const START: &str = "Start the collector";

/// A scripted system: counts the starts, and answers what the test says.
#[derive(Clone)]
struct Script {
    starts: Arc<AtomicUsize>,
    outcome: Result<(), StartError>,
    autostart: bool,
}

impl Script {
    fn new(outcome: Result<(), StartError>, autostart: bool) -> Self {
        Self {
            starts: Arc::default(),
            outcome,
            autostart,
        }
    }
}

impl CollectorControl for Script {
    fn start(&self) -> Result<(), StartError> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        self.outcome.clone()
    }

    fn autostart_installed(&self) -> bool {
        self.autostart
    }
}

fn app(script: &Script, mode: SourceMode, ui_mode: UiMode, lang: Lang, db: &Path) -> App {
    let settings = Settings {
        ui_mode: Some(ui_mode),
        language: Some(lang),
        ..common::test_settings(None)
    };
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), db.to_path_buf());
    app.set_collector_control(Box::new(script.clone()));
    set_mode(&app, mode);
    app
}

fn set_mode(app: &App, mode: SourceMode) {
    app.collector.shared.lock().unwrap().mode = mode;
}

const ABSENT: SourceMode = SourceMode::InProcess(FallbackReason::NoCollector);

fn run(app: App) -> Harness<'static, App> {
    let mut h = common::harness(app);
    h.run_steps(3);
    h
}

fn absent(script: &Script) -> Harness<'static, App> {
    run(app(
        script,
        ABSENT,
        UiMode::Advanced,
        Lang::En,
        &common::temp_db_path(),
    ))
}

fn has(h: &Harness<'static, App>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn click_start(h: &mut Harness<'static, App>) {
    h.get_by_role_and_label(Role::Button, &button(START))
        .click();
    h.run_steps(3);
}

/// The button as it is drawn: its icon, then its text.
fn button(text: &str) -> String {
    format!("{} {text}", kernelpulse::ui::icons::PLAY)
}

// ---------------------------------------------------------------------------------------------
// What the banner says

#[test]
fn banner_shows_the_last_record_in_both_modes_and_languages() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let ts = common::FIXTURE_TS - 7_200.0;
    Store::open(&db)
        .unwrap()
        .record_system(&SystemStats {
            ts,
            mem_total: 8 << 30,
            ..SystemStats::default()
        })
        .unwrap();
    let when = format_local(ts, "%Y-%m-%d %H:%M");
    for (lang, sentence, start) in [
        (Lang::En, format!("Last record: {when}"), START),
        (
            Lang::Fr,
            format!("Dernier enregistrement : {when}"),
            "Démarrer le collecteur",
        ),
    ] {
        for ui_mode in [UiMode::Simple, UiMode::Advanced] {
            let script = Script::new(Ok(()), true);
            let h = run(app(&script, ABSENT, ui_mode, lang, &db));
            assert!(has(&h, &sentence), "{lang:?} {ui_mode:?}: {sentence}");
            h.get_by_role_and_label(Role::Button, &button(start));
        }
    }
}

#[test]
fn banner_without_any_record_gives_no_time() {
    let h = absent(&Script::new(Ok(()), true));
    assert!(has(&h, "history is not being recorded"));
    assert!(!has(&h, "Last record"));
}

#[test]
fn autostart_advice_only_when_it_is_not_installed() {
    for installed in [false, true] {
        for ui_mode in [UiMode::Simple, UiMode::Advanced] {
            let script = Script::new(Ok(()), installed);
            let mut app = app(&script, ABSENT, ui_mode, Lang::En, &common::temp_db_path());
            // The empty history of both modes carries the same advice as the banner.
            app.tab = Tab::History;
            let h = run(app);
            assert!(has(&h, "No history yet"), "{ui_mode:?}");
            assert_eq!(
                has(&h, AUTOSTART_COMMAND),
                !installed,
                "{ui_mode:?}, installed: {installed}"
            );
            assert!(has(&h, START), "there is always a way to start it");
        }
    }
}

/// The sentence of the empty history points to the button: only where there is one.
#[test]
fn empty_history_points_to_the_button_only_when_it_is_there() {
    for (mode, shown) in [
        (ABSENT, true),
        (SourceMode::InProcess(FallbackReason::PeerRejected), false),
        (
            SourceMode::InProcess(FallbackReason::VersionMismatch),
            false,
        ),
        (SourceMode::Connecting, false),
    ] {
        for ui_mode in [UiMode::Simple, UiMode::Advanced] {
            let script = Script::new(Ok(()), true);
            let mut app = app(&script, mode, ui_mode, Lang::En, &common::temp_db_path());
            app.tab = Tab::History;
            let h = run(app);
            assert!(has(&h, "No history yet"), "{mode:?} {ui_mode:?}");
            assert_eq!(
                has(&h, "is at the top of the window"),
                shown,
                "{mode:?} {ui_mode:?}"
            );
            assert!(!has(&h, AUTOSTART_COMMAND), "{mode:?} {ui_mode:?}");
        }
    }
}

#[test]
fn only_an_absent_collector_can_be_started() {
    for mode in [
        SourceMode::Collector,
        SourceMode::Connecting,
        SourceMode::Fixed,
        SourceMode::InProcess(FallbackReason::PeerRejected),
        SourceMode::InProcess(FallbackReason::VersionMismatch),
    ] {
        let h = run(app(
            &Script::new(Ok(()), true),
            mode,
            UiMode::Advanced,
            Lang::En,
            &common::temp_db_path(),
        ));
        assert!(
            h.query_by_role_and_label(Role::Button, &button(START))
                .is_none(),
            "{mode:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Starting it

#[test]
fn the_button_starts_the_collector_once() {
    let script = Script::new(Ok(()), true);
    let mut h = absent(&script);
    assert_eq!(script.starts.load(Ordering::SeqCst), 0, "never by itself");
    click_start(&mut h);
    assert_eq!(script.starts.load(Ordering::SeqCst), 1);
    // Until the interface is connected the button waits.
    let starting = h.get_by_label_contains("Starting the collector");
    assert!(starting.accesskit_node().is_disabled());
    h.run_steps(5);
    assert_eq!(script.starts.load(Ordering::SeqCst), 1);

    // Connected, then lost again later: the button is back.
    set_mode(h.state(), SourceMode::Collector);
    h.run_steps(2);
    assert!(!has(&h, "collector"), "no banner left");
    set_mode(h.state(), ABSENT);
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, &button(START));
}

#[test]
fn a_failed_start_is_told_with_what_to_do() {
    for (error, words) in [
        (
            StartError::Missing,
            ["was not found in the folder of KernelPulse", "Reinstall"],
        ),
        (
            StartError::Failed("access denied".into()),
            ["access denied", "Try again"],
        ),
        (
            StartError::Exited(Some(1)),
            ["stopped at once (code 1)", "collector.log"],
        ),
    ] {
        let script = Script::new(Err(error.clone()), true);
        let mut h = absent(&script);
        click_start(&mut h);
        for word in words {
            assert!(has(&h, word), "{error:?}: {word}");
        }
        // It can be tried again.
        click_start(&mut h);
        assert_eq!(script.starts.load(Ordering::SeqCst), 2, "{error:?}");
    }
}

#[test]
fn a_collector_that_never_answers_is_told() {
    let script = Script::new(Ok(()), true);
    let mut app = app(
        &script,
        ABSENT,
        UiMode::Advanced,
        Lang::En,
        &common::temp_db_path(),
    );
    app.collector_start.answer_timeout = Duration::ZERO;
    let mut h = run(app);
    click_start(&mut h);
    assert!(has(&h, "was started but does not answer"));
    h.get_by_role_and_label(Role::Button, &button(START));
}

/// The application starts the collector and reads the facts on worker threads: a slow system
/// never freezes the window.
#[test]
fn the_window_does_not_wait_for_the_system() {
    struct Slow(Arc<AtomicUsize>);
    impl CollectorControl for Slow {
        fn start(&self) -> Result<(), StartError> {
            std::thread::sleep(Duration::from_millis(1_500));
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(StartError::Missing)
        }
        fn autostart_installed(&self) -> bool {
            false
        }
    }
    let starts = Arc::new(AtomicUsize::new(0));
    let mut app = app(
        &Script::new(Ok(()), true),
        ABSENT,
        UiMode::Advanced,
        Lang::En,
        &common::temp_db_path(),
    );
    app.set_collector_control(Box::new(Slow(starts.clone())));
    app.collector_start.inline = false;
    let mut h = run(app);
    click_start(&mut h);
    assert_eq!(starts.load(Ordering::SeqCst), 0, "the frames did not wait");
    assert!(has(&h, "Starting the collector"));
    let begin = Instant::now();
    while !has(&h, "was not found") && begin.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
        h.run_steps(1);
    }
    assert!(has(&h, "was not found"), "the failure arrives later");
    assert!(has(&h, AUTOSTART_COMMAND), "so did the facts");
}

// ---------------------------------------------------------------------------------------------
// The real system, without any real collector

/// Only the collector next to the interface is started, by its full path.
#[test]
fn only_the_collector_of_the_folder_is_started() {
    let dir = tempfile::tempdir().unwrap();
    let spawned = std::cell::Cell::new(false);
    let missing = start_in_folder(dir.path(), Duration::ZERO, |_| {
        spawned.set(true);
        Err(std::io::ErrorKind::NotFound.into())
    });
    assert_eq!(missing, Err(StartError::Missing));
    assert!(!spawned.get(), "nothing else is tried");

    std::fs::write(dir.path().join(COLLECTOR_EXE), b"").unwrap();
    let refused = start_in_folder(dir.path(), Duration::ZERO, |exe| {
        assert_eq!(exe, dir.path().join(COLLECTOR_EXE));
        Err(std::io::ErrorKind::PermissionDenied.into())
    });
    assert!(matches!(refused, Err(StartError::Failed(_))), "{refused:?}");
}

/// A shell that ends at once with `code`: it plays the started collector.
fn ends_with(code: i32) -> std::io::Result<std::process::Child> {
    if cfg!(windows) {
        Command::new("cmd")
            .args(["/c", &format!("exit {code}")])
            .spawn()
    } else {
        Command::new("sh")
            .args(["-c", &format!("exit {code}")])
            .spawn()
    }
}

#[test]
fn a_collector_that_fails_at_once_is_a_failed_start() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(COLLECTOR_EXE), b"").unwrap();
    let watch = Duration::from_secs(20);
    assert_eq!(
        start_in_folder(dir.path(), watch, |_| ends_with(3)),
        Err(StartError::Exited(Some(3)))
    );
    // Code 0: another collector was already running.
    assert_eq!(start_in_folder(dir.path(), watch, |_| ends_with(0)), Ok(()));
}

#[test]
fn autostart_is_what_the_entry_says() {
    for installed in [true, false] {
        let system = SystemCollector::with(None, move || installed);
        assert_eq!(system.autostart_installed(), installed);
        assert_eq!(
            system.start(),
            Err(StartError::Missing),
            "an interface that does not know its folder starts nothing"
        );
    }
}
