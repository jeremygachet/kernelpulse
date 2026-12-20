//! "Background tasks" section of the Diagnostic tab: the list the collector gives, drawn with
//! plain data (no collector, no network, nothing read from the machine).

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{Vec2, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use jiff::tz::TimeZone;
use kernelpulse::i18n;
use kernelpulse::ui::jobs_view::{JobSource, JobsPanel, show};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::jobs::{
    Conditions, JobAction, JobInfo, JobKind, JobState, Trigger, UnknownSources, WaitReason,
};
use kernelpulse_core::lang::Lang;

const T0: f64 = common::FIXTURE_TS;

fn job(id: u64, kind: JobKind, state: JobState) -> JobInfo {
    JobInfo {
        id,
        kind,
        state,
        progress: None,
        trigger: Trigger::Now,
        conditions: Conditions::default(),
        created: T0,
        updated: T0,
        unchecked: UnknownSources::default(),
    }
}

/// A source that answers with a fixed list and records what it is asked.
#[derive(Default)]
struct Fake {
    jobs: Mutex<Vec<JobInfo>>,
    listed: AtomicUsize,
    controls: Mutex<Vec<(u64, JobAction)>>,
    /// How long a listing takes.
    slow: Mutex<Duration>,
    error: Mutex<Option<String>>,
}

impl Fake {
    fn with(jobs: Vec<JobInfo>) -> Arc<Self> {
        let fake = Arc::new(Self::default());
        *fake.jobs.lock().unwrap() = jobs;
        fake
    }
}

impl JobSource for Fake {
    fn list(&self) -> anyhow::Result<Vec<JobInfo>> {
        self.listed.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(*self.slow.lock().unwrap());
        if let Some(e) = self.error.lock().unwrap().clone() {
            anyhow::bail!("{e}");
        }
        Ok(self.jobs.lock().unwrap().clone())
    }

    fn control(&self, id: u64, action: JobAction) -> anyhow::Result<()> {
        self.controls.lock().unwrap().push((id, action));
        Ok(())
    }
}

type H = Harness<'static, JobsPanel>;

fn harness_in(lang: Lang, fake: &Arc<Fake>, interval: Duration) -> H {
    i18n::set_lang(lang);
    let mut panel = JobsPanel::default();
    panel.set_source(fake.clone());
    panel.set_interval(interval);
    panel.set_zone(TimeZone::UTC);
    Harness::builder()
        .with_size(Vec2::new(1100.0, 600.0))
        .with_context_setup(|ctx| kernelpulse::ui::init_context(ctx, Default::default(), 1.0))
        .build_ui_state(|ui, panel: &mut JobsPanel| show(ui, panel), panel)
}

fn harness(fake: &Arc<Fake>) -> H {
    harness_in(Lang::En, fake, Duration::from_secs(3600))
}

/// Steps until `cond` holds: the listing runs on a worker thread.
fn wait_until(h: &mut H, what: &str, cond: impl Fn(&H) -> bool) {
    for _ in 0..500 {
        h.step();
        if cond(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}");
}

fn has(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn button_named<'a>(h: &'a H, text: &str) -> Option<egui_kittest::Node<'a>> {
    h.query_all_by_role(Role::Button).find(|b| {
        b.accesskit_node()
            .label()
            .is_some_and(|l| l.starts_with(text))
    })
}

fn enabled(h: &H, text: &str) -> bool {
    button_named(h, text).is_some_and(|b| !b.accesskit_node().is_disabled())
}

#[test]
fn an_empty_list_says_there_is_no_background_task() {
    let fake = Fake::with(Vec::new());
    let mut h = harness(&fake);
    wait_until(&mut h, "the listing", |_| {
        fake.listed.load(Ordering::SeqCst) == 1
    });
    h.step();
    assert!(has(&h, "No background task"));
    assert!(has(&h, "Background tasks"));
}

#[test]
fn a_running_task_shows_kind_state_progress_and_the_right_buttons() {
    let mut running = job(1, JobKind::HistoryScan, JobState::Running);
    running.progress = Some((3, 10));
    let fake = Fake::with(vec![running]);
    let mut h = harness(&fake);
    wait_until(&mut h, "the row", |h| has(h, "Scan of the history"));
    // The state is a word, next to its icon: never a colour alone.
    assert!(has(&h, "Running"));
    assert!(has(&h, "3 of 10"));
    assert!(enabled(&h, "Suspend"));
    assert!(!enabled(&h, "Resume"));
    assert!(enabled(&h, "Cancel"));
}

#[test]
fn a_suspended_task_can_only_be_resumed_or_cancelled() {
    let fake = Fake::with(vec![job(2, JobKind::BaselineRefresh, JobState::Suspended)]);
    let mut h = harness(&fake);
    wait_until(&mut h, "the row", |h| has(h, "Suspended"));
    assert!(!enabled(&h, "Suspend"));
    assert!(enabled(&h, "Resume"));
    assert!(enabled(&h, "Cancel"));
}

#[test]
fn finished_tasks_have_no_action() {
    let fake = Fake::with(vec![
        job(1, JobKind::HistoryScan, JobState::Done),
        job(
            2,
            JobKind::BaselineRefresh,
            JobState::Failed("disk full".into()),
        ),
        job(3, JobKind::HistoryScan, JobState::Cancelled),
    ]);
    let mut h = harness(&fake);
    wait_until(&mut h, "the rows", |h| has(h, "Failed"));
    assert!(has(&h, "Done"));
    assert!(has(&h, "Failed"));
    assert!(has(&h, "Cancelled"));
    for name in ["Suspend", "Resume", "Cancel"] {
        assert!(!enabled(&h, name), "{name} is enabled on a finished task");
    }
}

#[test]
fn a_failure_is_said_in_the_language_of_the_screen_and_the_raw_reason_is_the_hover_detail() {
    const RAW: &str = "a scheduled analysis runs in the interface, not in the collector";
    for (lang, sentence) in [
        (Lang::En, "The task could not finish"),
        (Lang::Fr, "La tâche n'a pas pu se terminer"),
    ] {
        let fake = Fake::with(vec![job(
            2,
            JobKind::BaselineRefresh,
            JobState::Failed(RAW.into()),
        )]);
        let mut h = harness_in(lang, &fake, Duration::from_secs(3600));
        wait_until(&mut h, "the row", |h| has(h, sentence));
        assert!(
            !has(&h, "scheduled analysis"),
            "{lang:?}: the raw text shows"
        );
        h.get_by_label_contains(sentence).hover();
        wait_until(&mut h, "the detail on hover", |h| {
            has(h, "scheduled analysis")
        });
    }
}

#[test]
fn a_condition_that_cannot_be_checked_is_said() {
    let mut idle = job(1, JobKind::HistoryScan, JobState::Running);
    idle.unchecked = UnknownSources {
        idle: true,
        power: false,
    };
    let mut both = job(2, JobKind::BaselineRefresh, JobState::Running);
    both.unchecked = UnknownSources {
        idle: true,
        power: true,
    };
    let plain = job(3, JobKind::BaselineRefresh, JobState::Suspended);
    for (lang, idle_text, power_text) in [
        (Lang::En, "when it is idle", "whether it is on battery"),
        (Lang::Fr, "quand il est inactif", "s'il est sur batterie"),
    ] {
        let fake = Fake::with(vec![idle.clone(), both.clone(), plain.clone()]);
        let mut h = harness_in(lang, &fake, Duration::from_secs(3600));
        wait_until(&mut h, "the rows", |h| has(h, idle_text));
        assert_eq!(h.query_all_by_label_contains(idle_text).count(), 2);
        assert_eq!(h.query_all_by_label_contains(power_text).count(), 1);
    }
}

#[test]
fn the_reason_of_a_wait_is_written() {
    let mut until = job(
        3,
        JobKind::HistoryScan,
        JobState::Waiting(WaitReason::NotYet),
    );
    // 2023-11-15 03:00 UTC.
    until.trigger = Trigger::At(1_700_017_200.0);
    let fake = Fake::with(vec![
        job(
            1,
            JobKind::BaselineRefresh,
            JobState::Waiting(WaitReason::OnBattery),
        ),
        job(
            2,
            JobKind::BaselineRefresh,
            JobState::Waiting(WaitReason::NotIdle),
        ),
        until,
    ]);
    let mut h = harness(&fake);
    wait_until(&mut h, "the rows", |h| has(h, "Waiting for AC power"));
    assert!(has(&h, "Waiting for the PC to be idle"));
    assert!(has(&h, "Waiting until 03:00"));
}

#[test]
fn a_button_asks_the_collector_for_that_task() {
    let fake = Fake::with(vec![
        job(1, JobKind::HistoryScan, JobState::Running),
        job(2, JobKind::BaselineRefresh, JobState::Running),
    ]);
    let mut h = harness(&fake);
    wait_until(&mut h, "the rows", |h| has(h, "Update of the usual ranges"));
    // Each button names its task, so that a screen reader can tell them apart.
    h.query_all_by_role(Role::Button)
        .find(|b| {
            b.accesskit_node()
                .label()
                .is_some_and(|l| l.contains("Suspend") && l.contains("Update of the usual"))
        })
        .expect("a named button")
        .click();
    wait_until(&mut h, "the request", |_| {
        !fake.controls.lock().unwrap().is_empty()
    });
    assert_eq!(*fake.controls.lock().unwrap(), [(2, JobAction::Suspend)]);
}

#[test]
fn the_buttons_are_reachable_with_the_keyboard() {
    let fake = Fake::with(vec![job(1, JobKind::HistoryScan, JobState::Running)]);
    let mut h = harness(&fake);
    wait_until(&mut h, "the row", |h| has(h, "Running"));
    let suspend = button_named(&h, "Suspend").unwrap();
    suspend.focus();
    h.step();
    h.key_press(eframe::egui::Key::Enter);
    wait_until(&mut h, "the request", |_| {
        !fake.controls.lock().unwrap().is_empty()
    });
    assert_eq!(*fake.controls.lock().unwrap(), [(1, JobAction::Suspend)]);
}

#[test]
fn the_list_is_read_slowly_and_off_the_interface_thread() {
    let fake = Fake::with(vec![job(1, JobKind::HistoryScan, JobState::Running)]);
    *fake.slow.lock().unwrap() = Duration::from_millis(300);
    let mut h = harness_in(Lang::En, &fake, Duration::from_millis(1500));
    // A frame never waits for the listing.
    let start = Instant::now();
    for _ in 0..10 {
        h.step();
    }
    assert!(
        start.elapsed() < Duration::from_millis(250),
        "frames waited for the collector"
    );
    wait_until(&mut h, "the first listing", |h| has(h, "Running"));
    // Many frames in a short time make one request, not one per frame.
    for _ in 0..50 {
        h.step();
    }
    assert_eq!(fake.listed.load(Ordering::SeqCst), 1);
    // The next one comes after the interval, while the section is drawn.
    wait_until(&mut h, "the second listing", |_| {
        fake.listed.load(Ordering::SeqCst) >= 2
    });
}

#[test]
fn nothing_is_read_while_the_section_is_not_drawn() {
    let fake = Fake::with(Vec::new());
    let mut h = harness_in(Lang::En, &fake, Duration::from_millis(30));
    wait_until(&mut h, "the first listing", |_| {
        fake.listed.load(Ordering::SeqCst) >= 1
    });
    // No frame, no request: the panel has no thread of its own.
    let seen = fake.listed.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(300));
    assert!(fake.listed.load(Ordering::SeqCst) <= seen + 1);
}

#[test]
fn a_collector_that_cannot_answer_is_told_not_hidden() {
    let fake = Fake::with(Vec::new());
    *fake.error.lock().unwrap() = Some("not supported".into());
    let mut h = harness(&fake);
    wait_until(&mut h, "the message", |h| has(h, "cannot be read"));
    assert!(has(&h, "not supported"));
    // An error is not "no task".
    assert!(!has(&h, "No background task"));
}

#[test]
fn without_a_source_the_section_says_so() {
    i18n::set_lang(Lang::En);
    let mut h = Harness::builder()
        .with_size(Vec2::new(900.0, 400.0))
        .with_context_setup(|ctx| kernelpulse::ui::init_context(ctx, Default::default(), 1.0))
        .build_ui_state(
            |ui, panel: &mut JobsPanel| show(ui, panel),
            JobsPanel::default(),
        );
    h.step();
    assert!(has(&h, "not connected"));
}

#[test]
fn the_texts_are_in_french_too() {
    let mut waiting = job(
        1,
        JobKind::HistoryScan,
        JobState::Waiting(WaitReason::OnBattery),
    );
    waiting.progress = Some((1, 4));
    let fake = Fake::with(vec![
        waiting,
        job(2, JobKind::BaselineRefresh, JobState::Suspended),
    ]);
    let mut h = harness_in(Lang::Fr, &fake, Duration::from_secs(3600));
    wait_until(&mut h, "the rows", |h| has(h, "Suspendue"));
    assert!(has(&h, "Tâches de fond"));
    assert!(has(&h, "En attente"));
    assert!(has(&h, "En attente du secteur"));
    assert!(button_named(&h, "Reprendre").is_some());
    assert!(button_named(&h, "Annuler").is_some());
}

#[test]
fn the_diagnostic_tab_has_the_section() {
    let mut app = common::test_app(None);
    app.tab = Tab::Diagnostic;
    let fake = Fake::with(vec![job(1, JobKind::HistoryScan, JobState::Running)]);
    app.diagnostic.view.jobs.set_source(fake.clone());
    let mut h: Harness<'static, App> = common::harness(app);
    for _ in 0..500 {
        h.step();
        if has_app(&h, "Scan of the history") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(has_app(&h, "Background tasks"));
    assert!(has_app(&h, "Scan of the history"));
}

fn has_app(h: &Harness<'static, App>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}
