//! "Send later": an analysis put off keeps the dossier the user saw, and leaves only while the
//! interface is open and what the user chose holds. Nothing here reaches a network, the real data
//! folder or the real keyring: the provider is a fake, the folder a temporary one, the clock and
//! the machine a fake too.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use jiff::tz::TimeZone;
use kernelpulse::ui::ai_schedule::{
    Gate, ScheduleEnv, ScheduledAnalysis, gate, next_occurrence, read_file, write_file,
};
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::keys::{MemoryStore, SecretStore};
use kernelpulse_ai::subject::{AiSubject, AlertRef};
use kernelpulse_ai::{AiProvider, AiReport, ProviderKind, Turn};
use kernelpulse_core::config::{DEFAULT_CLAUDE_MODEL, ProviderKind as Kind};
use kernelpulse_core::jobs::{Conditions, Trigger, WaitReason};
use kernelpulse_core::lang::Lang;

const T0: f64 = common::FIXTURE_TS;

// ---------------------------------------------------------------------------------------------
// The fake machine and the fake provider

struct FakeEnv {
    now: Mutex<f64>,
    idle: Mutex<Option<f64>>,
    ac: Mutex<Option<bool>>,
    /// How many times the machine was asked, to see what a frame costs.
    idle_reads: AtomicUsize,
    ac_reads: AtomicUsize,
}

impl FakeEnv {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            now: Mutex::new(T0),
            idle: Mutex::new(Some(0.0)),
            ac: Mutex::new(Some(true)),
            idle_reads: AtomicUsize::new(0),
            ac_reads: AtomicUsize::new(0),
        })
    }
}

impl ScheduleEnv for FakeEnv {
    fn now(&self) -> f64 {
        *self.now.lock().unwrap()
    }
    fn idle_secs(&self) -> Option<f64> {
        self.idle_reads.fetch_add(1, Ordering::SeqCst);
        *self.idle.lock().unwrap()
    }
    fn on_ac(&self) -> Option<bool> {
        self.ac_reads.fetch_add(1, Ordering::SeqCst);
        *self.ac.lock().unwrap()
    }
    fn zone(&self) -> TimeZone {
        TimeZone::UTC
    }
}

#[derive(Default)]
struct Log {
    dossiers: Mutex<Vec<String>>,
    sent: AtomicUsize,
    /// When set, a request waits for a message here before it answers.
    hold: Mutex<Option<Receiver<()>>>,
}

struct Fake(Arc<Log>);

impl AiProvider for Fake {
    fn converse(&self, _: &str, dossier: &str, _: &[Turn]) -> anyhow::Result<AiReport> {
        self.0.dossiers.lock().unwrap().push(dossier.to_string());
        self.0.sent.fetch_add(1, Ordering::SeqCst);
        let hold = self.0.hold.lock().unwrap().take();
        if let Some(hold) = hold {
            let _ = hold.recv_timeout(Duration::from_secs(10));
        }
        Ok(AiReport {
            text: "## In short\nA browser, as usual.\n".into(),
            model: "fake-model".into(),
            input_tokens: 10,
            output_tokens: 20,
        })
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        unreachable!("never tested here")
    }
}

struct World {
    h: Harness<'static, App>,
    log: Arc<Log>,
    env: Arc<FakeEnv>,
    file: PathBuf,
    _dir: Option<tempfile::TempDir>,
}

fn world_with(items_before_launch: &[ScheduledAnalysis]) -> World {
    world_setup(|file| {
        if !items_before_launch.is_empty() {
            write_file(file, items_before_launch).unwrap();
        }
    })
}

/// A launch after `before_launch` prepared the folder (it gets the path of the file).
fn world_setup(before_launch: impl FnOnce(&Path)) -> World {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("scheduled_analyses.json");
    before_launch(&file);
    world_on(file, Some(dir))
}

/// Another interface of the same user, on the same file.
fn another_interface(w: &World) -> World {
    world_on(w.file.clone(), None)
}

fn world_on(file: PathBuf, dir: Option<tempfile::TempDir>) -> World {
    let mut app = common::test_app(None);
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Process(801));
    let store = Arc::new(MemoryStore::default());
    store.set(ProviderKind::ClaudeApi, "sk-test").unwrap();
    store.set(ProviderKind::GeminiApi, "gm-test").unwrap();
    app.ai.set_store(store);
    let log = Arc::new(Log::default());
    let l = log.clone();
    app.ai
        .set_provider_builder(Arc::new(move |_, _| Ok(Box::new(Fake(l.clone())))));
    let env = FakeEnv::new();
    app.ai.set_schedule(file.clone(), env.clone());
    World {
        h: common::harness(app),
        log,
        env,
        file,
        _dir: dir,
    }
}

fn world() -> World {
    world_with(&[])
}

impl World {
    fn steps(&mut self, n: usize) {
        for _ in 0..n {
            self.h.step();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Steps until the dossier of the page is ready.
    fn ready(&mut self) -> String {
        for _ in 0..200 {
            self.h.step();
            if let Some(d) = self.h.state().ai.dossier() {
                return d.to_string();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no dossier");
    }

    fn schedule(&mut self, trigger: Trigger, conditions: Conditions) -> String {
        let dossier = self.ready();
        let settings = self.h.state().settings.read().unwrap().clone();
        assert!(
            self.h
                .state_mut()
                .ai
                .schedule_current(trigger, conditions, &settings, Lang::En)
        );
        dossier
    }

    fn until_sent(&mut self, n: usize) {
        for _ in 0..500 {
            self.h.step();
            if self.log.sent.load(Ordering::SeqCst) >= n && !self.h.state().ai.is_running() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the analysis was not sent");
    }

    fn stored(&self) -> Vec<ScheduledAnalysis> {
        read_file(&self.file)
    }

    fn shown(&self, text: &str) -> bool {
        self.h.query_all_by_label_contains(text).next().is_some()
    }
}

fn idle_for(world: &World, secs: f64) {
    *world.env.idle.lock().unwrap() = Some(secs);
}

fn item(id: u64, trigger: Trigger) -> ScheduledAnalysis {
    ScheduledAnalysis {
        id,
        subject: AiSubject::Process(801),
        name: "firefox".into(),
        who: "firefox (PID 801)".into(),
        dossier: "## Process dossier\n- Name: firefox\n".into(),
        trigger,
        conditions: Conditions::default(),
        created: T0 - 7200.0,
        provider: Kind::ClaudeApi,
        model: Some(DEFAULT_CLAUDE_MODEL.into()),
        effort: Some("medium".into()),
        lang: Lang::En,
    }
}

fn exact_button<'a>(h: &'a Harness<'static, App>, label: &str) -> Option<egui_kittest::Node<'a>> {
    h.query_all_by_role(Role::Button).find(|b| {
        let n = b.accesskit_node();
        n.value().or_else(|| n.label()).as_deref() == Some(label)
    })
}

fn button<'a>(h: &'a Harness<'static, App>, label: &str) -> Option<egui_kittest::Node<'a>> {
    h.query_all_by_role(Role::Button).find(|b| {
        let n = b.accesskit_node();
        n.value()
            .or_else(|| n.label())
            // A button names its analysis after its text ("Cancel: firefox"), or follows an icon.
            .is_some_and(|l| l.starts_with(label) || l.ends_with(label))
    })
}

// ---------------------------------------------------------------------------------------------
// Pure rules

#[test]
fn the_conditions_hold_or_say_what_is_awaited() {
    let go = |t, c: Conditions, idle, ac| {
        let mut i = item(1, t);
        i.conditions = c;
        gate(&i, T0, idle, ac)
    };
    let none = Conditions::default();
    assert_eq!(go(Trigger::Now, none, Some(0.0), Some(false)), Gate::Go);
    // Idle: a minute without input; an unknown reading is not idle.
    assert_eq!(
        go(Trigger::WhenIdle, none, Some(10.0), None),
        Gate::Wait(WaitReason::NotIdle)
    );
    assert_eq!(go(Trigger::WhenIdle, none, Some(600.0), None), Gate::Go);
    assert_eq!(
        go(Trigger::WhenIdle, none, None, None),
        Gate::Wait(WaitReason::NotIdle)
    );
    // A time.
    assert_eq!(
        go(Trigger::At(T0 + 60.0), none, Some(0.0), Some(true)),
        Gate::Wait(WaitReason::NotYet)
    );
    assert_eq!(go(Trigger::At(T0), none, Some(0.0), Some(true)), Gate::Go);
    // Power: on battery waits, plugged in goes, unknown does not hold anything back.
    let ac = Conditions {
        only_on_ac: true,
        only_if_idle: false,
    };
    assert_eq!(
        go(Trigger::Now, ac, Some(0.0), Some(false)),
        Gate::Wait(WaitReason::OnBattery)
    );
    assert_eq!(go(Trigger::Now, ac, Some(0.0), Some(true)), Gate::Go);
    assert_eq!(go(Trigger::Now, ac, Some(0.0), None), Gate::Go);
    // "Only if idle" is the same test as the trigger.
    let idle = Conditions {
        only_on_ac: false,
        only_if_idle: true,
    };
    assert_eq!(
        go(Trigger::Now, idle, Some(5.0), None),
        Gate::Wait(WaitReason::NotIdle)
    );
}

#[test]
fn the_real_machine_reports_ac_power_from_the_platform_battery_state() {
    use kernelpulse::ui::ai_schedule::{SystemEnv, on_ac_from};
    assert_eq!(on_ac_from(Some(true)), Some(false));
    assert_eq!(on_ac_from(Some(false)), Some(true));
    assert_eq!(on_ac_from(None), None, "unknown stays unknown");
    // Reading the power state changes nothing on the machine.
    assert_eq!(
        SystemEnv.on_ac(),
        on_ac_from(kernelpulse_core::platform::power::on_battery())
    );
}

#[test]
fn a_time_of_day_means_the_next_time_it_comes() {
    let utc = TimeZone::UTC;
    // T0 is 2023-11-14 22:13:20 UTC.
    assert_eq!(next_occurrence(T0, "23:00", &utc), Some(T0 + 2_800.0));
    assert_eq!(next_occurrence(T0, "03:00", &utc), Some(T0 + 17_200.0));
    assert_eq!(next_occurrence(T0, "3:00", &utc), Some(T0 + 17_200.0));
    // The minute that has already begun is past.
    assert_eq!(
        next_occurrence(T0, "22:13", &utc),
        Some(T0 + 86_400.0 - 20.0)
    );
    for bad in ["", "25:00", "12:60", "noon", "12", "12:3x", "-1:00"] {
        assert_eq!(next_occurrence(T0, bad, &utc), None, "{bad:?}");
    }
}

#[test]
fn the_file_comes_back_as_it_was_written_and_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("scheduled_analyses.json");
    let mut alert = item(2, Trigger::At(T0 + 100.0));
    alert.subject = AiSubject::Alert(AlertRef {
        ts: T0 - 5.0,
        pid: 12,
        name: "chrome".into(),
        kind: "problems.kind.memory_leak".into(),
    });
    alert.conditions.only_on_ac = true;
    let items = vec![
        item(1, Trigger::Now),
        alert,
        ScheduledAnalysis {
            subject: AiSubject::Program("code".into()),
            trigger: Trigger::WhenIdle,
            ..item(3, Trigger::Now)
        },
        ScheduledAnalysis {
            subject: AiSubject::Machine {
                from: T0 - 3600.0,
                to: T0,
            },
            ..item(4, Trigger::Now)
        },
    ];
    write_file(&file, &items).unwrap();
    assert_eq!(read_file(&file), items);
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        names,
        ["scheduled_analyses.json"],
        "a temporary file stayed"
    );
}

#[test]
fn a_missing_or_damaged_file_gives_what_can_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("scheduled_analyses.json");
    assert!(read_file(&file).is_empty());
    std::fs::write(&file, "not json at all").unwrap();
    assert!(read_file(&file).is_empty());
    std::fs::write(&file, "{\"unexpected\": true}").unwrap();
    assert!(read_file(&file).is_empty());
    // One entry that makes no sense does not take the others with it.
    write_file(&file, &[item(1, Trigger::Now), item(2, Trigger::WhenIdle)]).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    let broken = text.replacen("\"subject\"", "\"nothing\"", 1);
    std::fs::write(&file, broken).unwrap();
    let kept = read_file(&file);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, 2);
}

// ---------------------------------------------------------------------------------------------
// Scheduling

#[test]
fn scheduling_freezes_the_dossier_on_disk() {
    let mut w = world();
    let dossier = w.schedule(Trigger::WhenIdle, Conditions::default());
    let stored = w.stored();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].dossier, dossier, "not the dossier the user saw");
    assert_eq!(stored[0].subject, AiSubject::Process(801));
    assert_eq!(stored[0].trigger, Trigger::WhenIdle);
    assert_eq!(stored[0].created, T0);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0, "scheduling sent");
}

#[test]
fn nothing_can_be_scheduled_without_a_dossier_or_after_the_send() {
    let mut w = world();
    w.ready();
    // The page forgot its dossier: the next frame prepares another one.
    w.h.state_mut().ai.reset_for_target();
    let settings = w.h.state().settings.read().unwrap().clone();
    assert!(!w.h.state_mut().ai.schedule_current(
        Trigger::Now,
        Conditions::default(),
        &settings,
        Lang::En
    ));
}

#[test]
fn what_is_sent_later_is_byte_identical_to_what_was_frozen() {
    let mut w = world();
    let dossier = w.schedule(Trigger::Now, Conditions::default());
    // The user goes on to another subject: the page no longer holds the frozen dossier.
    {
        let ai = &mut w.h.state_mut().ai;
        ai.open(AiSubject::Machine {
            from: T0 - 3600.0,
            to: T0,
        });
    }
    // And looks at something else, so that the AI page is not under their eyes.
    w.h.state_mut().tab = Tab::Processes;
    // Make the live data differ, so that a new dossier could not be the same.
    w.h.state()
        .collector
        .shared
        .lock()
        .unwrap()
        .snapshot
        .processes
        .iter_mut()
        .for_each(|p| p.cpu = 99.0);
    w.until_sent(1);
    assert_eq!(*w.log.dossiers.lock().unwrap(), [dossier]);
    // Once sent, the file is clean, and the answer is in the history of the page like any other.
    assert!(w.stored().is_empty());
    w.h.state_mut().tab = Tab::Ai;
    w.steps(5);
    assert!(w.shown("A browser, as usual."));
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 1, "sent twice");
}

#[test]
fn it_waits_for_the_pc_to_be_idle() {
    let mut w = world();
    w.schedule(Trigger::WhenIdle, Conditions::default());
    idle_for(&w, 5.0);
    w.steps(30);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert_eq!(w.stored().len(), 1);
    idle_for(&w, 300.0);
    w.until_sent(1);
}

#[test]
fn it_waits_for_ac_power_when_asked_to() {
    let mut w = world();
    w.schedule(
        Trigger::Now,
        Conditions {
            only_on_ac: true,
            only_if_idle: false,
        },
    );
    *w.env.ac.lock().unwrap() = Some(false);
    w.steps(30);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    *w.env.ac.lock().unwrap() = Some(true);
    w.until_sent(1);
}

#[test]
fn it_waits_for_its_time() {
    let mut w = world();
    w.schedule(Trigger::At(T0 + 600.0), Conditions::default());
    w.steps(30);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    *w.env.now.lock().unwrap() = T0 + 601.0;
    w.until_sent(1);
}

#[test]
fn nothing_leaves_while_the_provider_is_not_ready() {
    let mut w = world();
    w.schedule(Trigger::Now, Conditions::default());
    // The key is removed meanwhile.
    w.h.state_mut()
        .ai
        .set_store(Arc::new(MemoryStore::default()));
    w.steps(40);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert_eq!(w.stored().len(), 1, "the analysis was lost");
}

#[test]
fn a_conversation_in_progress_is_not_replaced() {
    let mut w = world();
    w.schedule(Trigger::Now, Conditions::default());
    // The user opens something else on the AI page and starts it first.
    w.h.state_mut().ai.open(AiSubject::Program("code".into()));
    w.h.state_mut().ai.set_result(
        "code".into(),
        Ok(AiReport {
            text: "Already answered.".into(),
            model: "m".into(),
            input_tokens: 1,
            output_tokens: 1,
        }),
    );
    w.steps(40);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert!(w.shown("Already answered."));
    assert_eq!(w.stored().len(), 1);
}

// ---------------------------------------------------------------------------------------------
// Cancelling, abandoning

#[test]
fn a_scheduled_analysis_can_be_cancelled_and_the_file_is_cleaned() {
    let mut w = world();
    w.schedule(Trigger::WhenIdle, Conditions::default());
    w.steps(3);
    assert!(w.shown("Scheduled analyses"));
    button(&w.h, "Cancel").expect("a cancel button").click();
    w.steps(3);
    assert!(w.stored().is_empty());
    assert!(w.h.state().ai.scheduled().is_empty());
    // And it never leaves.
    idle_for(&w, 900.0);
    w.steps(30);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
}

#[test]
fn an_analysis_being_sent_offers_abandon_and_not_suspend() {
    let mut w = world();
    let (release, hold): (Sender<()>, Receiver<()>) = channel();
    *w.log.hold.lock().unwrap() = Some(hold);
    w.schedule(Trigger::Now, Conditions::default());
    for _ in 0..300 {
        w.h.step();
        if w.log.sent.load(Ordering::SeqCst) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    w.steps(3);
    assert!(w.h.state().ai.is_running());
    assert!(button(&w.h, "Abandon").is_some(), "no Abandon button");
    assert!(button(&w.h, "Suspend").is_none());
    button(&w.h, "Abandon").unwrap().click();
    w.steps(3);
    assert!(!w.h.state().ai.is_running());
    let _ = release.send(());
    w.steps(10);
    // The answer of an abandoned request is not shown.
    assert!(!w.shown("A browser, as usual."));
}

// ---------------------------------------------------------------------------------------------
// Missed while the interface was closed

#[test]
fn an_analysis_missed_while_closed_asks_before_it_sends() {
    let past = item(7, Trigger::At(T0 - 3600.0));
    let later = item(8, Trigger::At(T0 + 3600.0));
    let mut w = world_with(&[past, later]);
    w.steps(30);
    // Nothing left by itself, even though its time is past and the provider is ready.
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    // Whatever the file holds needs a click, the one for later too; it is asked about when
    // its time comes.
    assert_eq!(w.h.state().ai.missed_scheduled(), [7, 8]);
    assert!(w.shown("Send it now?"));
    assert_eq!(w.stored().len(), 2);
    button(&w.h, "Send now").expect("the question").click();
    w.until_sent(1);
    assert_eq!(
        *w.log.dossiers.lock().unwrap(),
        ["## Process dossier\n- Name: firefox\n"]
    );
    assert_eq!(w.stored().iter().map(|i| i.id).collect::<Vec<_>>(), [8]);
    assert_eq!(w.h.state().ai.missed_scheduled(), [8]);
    // The future one is not asked about yet, and still does not leave by itself.
    w.steps(30);
    assert!(!w.shown("Send it now?"));
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 1);
}

#[test]
fn a_missed_analysis_can_be_discarded() {
    let mut w = world_with(&[item(7, Trigger::At(T0 - 3600.0))]);
    w.steps(5);
    button(&w.h, "Discard").expect("discard").click();
    w.steps(5);
    assert!(w.stored().is_empty());
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert!(!w.shown("Send it now?"));
}

#[test]
fn an_idle_analysis_left_by_a_previous_launch_is_asked_about() {
    // The machine happens to be idle at launch: it still asks first.
    let mut w = world_with(&[item(3, Trigger::WhenIdle)]);
    idle_for(&w, 900.0);
    w.steps(40);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0, "sent silently");
    assert_eq!(w.h.state().ai.missed_scheduled(), [3]);
    assert!(w.shown("Send it now?"));
}

#[test]
fn a_missed_analysis_is_never_sent_silently() {
    // Whatever the trigger, a request left over from an earlier launch asks first.
    let mut w = world_with(&[item(1, Trigger::Now), item(2, Trigger::At(T0 - 1.0))]);
    idle_for(&w, 900.0);
    w.steps(60);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert_eq!(w.h.state().ai.missed_scheduled(), [1, 2]);
}

// ---------------------------------------------------------------------------------------------
// The form

#[test]
fn the_form_schedules_what_was_chosen_and_says_what_leaves() {
    let mut w = world();
    let dossier = w.ready();
    w.steps(3);
    button(&w.h, "Send later").expect("Send later").click();
    w.steps(3);
    // The page says what will leave and when, before anything is stored.
    assert!(w.shown("kept as it is"));
    assert!(w.stored().is_empty());
    w.h.get_by_label_contains("When the PC is idle").click();
    w.steps(2);
    w.h.get_by_label_contains("On AC power only").click();
    w.steps(2);
    button(&w.h, "Schedule").expect("Schedule").click();
    w.steps(3);
    let stored = w.stored();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].trigger, Trigger::WhenIdle);
    assert!(stored[0].conditions.only_on_ac);
    assert_eq!(stored[0].dossier, dossier);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
}

#[test]
fn an_unreadable_time_is_refused_with_a_message() {
    let mut w = world();
    w.ready();
    w.steps(3);
    button(&w.h, "Send later").unwrap().click();
    w.steps(3);
    w.h.get_by_label_contains("At a time").click();
    w.steps(2);
    w.h.get_by_role(Role::TextInput).focus();
    w.steps(2);
    w.h.get_by_role(Role::TextInput).type_text("tomorrow");
    w.steps(2);
    button(&w.h, "Schedule").unwrap().click();
    w.steps(3);
    assert!(w.shown("such as 03:00"));
    assert!(w.stored().is_empty());
}

#[test]
fn an_unknown_power_state_is_said() {
    let mut w = world();
    *w.env.ac.lock().unwrap() = None;
    w.ready();
    w.steps(3);
    button(&w.h, "Send later").unwrap().click();
    w.steps(3);
    w.h.get_by_label_contains("On AC power only").click();
    w.steps(3);
    assert!(w.shown("cannot be checked"));
}

#[test]
fn the_form_is_in_french_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = common::test_settings(None);
    settings.language = Some(Lang::Fr);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Process(801));
    app.ai
        .set_schedule(Path::new(dir.path()).join("s.json"), FakeEnv::new());
    let mut h = common::harness(app);
    for _ in 0..30 {
        h.step();
    }
    button(&h, "Envoyer plus tard").expect("bouton").click();
    for _ in 0..3 {
        h.step();
    }
    assert!(
        h.query_all_by_label_contains("Quand le PC est inactif")
            .next()
            .is_some()
    );
    assert!(
        h.query_all_by_label_contains("Sur secteur seulement")
            .next()
            .is_some()
    );
}

// ---------------------------------------------------------------------------------------------
// The provider the user saw is the one that is used

fn switch_provider(w: &World, provider: Kind) {
    w.h.state().settings.write().unwrap().ai_provider = provider;
}

#[test]
fn the_provider_and_model_shown_are_frozen_with_the_dossier() {
    let mut w = world();
    w.schedule(Trigger::WhenIdle, Conditions::default());
    let stored = w.stored();
    assert_eq!(stored[0].provider, Kind::ClaudeApi);
    assert_eq!(stored[0].model.as_deref(), Some(DEFAULT_CLAUDE_MODEL));
    // The effort and the language too.
    assert_eq!(stored[0].effort.as_deref(), Some("medium"));
    assert_eq!(stored[0].lang, Lang::En);
}

#[test]
fn a_provider_switch_between_scheduling_and_sending_asks_first() {
    let mut w = world();
    w.schedule(Trigger::Now, Conditions::default());
    switch_provider(&w, Kind::GeminiApi);
    w.steps(40);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0, "sent to the other");
    assert_eq!(w.stored().len(), 1);
    assert_eq!(w.h.state().ai.missed_scheduled().len(), 1);
    assert!(w.shown("changed since you scheduled this"));
    // Cancel keeps nothing.
    exact_button(&w.h, "Cancel").expect("Cancel").click();
    w.steps(5);
    assert!(w.stored().is_empty());
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
}

#[test]
fn confirming_a_changed_provider_sends_with_the_new_one() {
    let mut w = world();
    let dossier = w.schedule(Trigger::Now, Conditions::default());
    switch_provider(&w, Kind::GeminiApi);
    w.steps(40);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    exact_button(&w.h, "Send").expect("Send").click();
    w.until_sent(1);
    assert_eq!(*w.log.dossiers.lock().unwrap(), [dossier]);
    assert!(w.stored().is_empty());
}

#[test]
fn a_model_change_on_the_same_provider_asks_too() {
    let mut w = world();
    w.schedule(Trigger::Now, Conditions::default());
    w.h.state()
        .settings
        .write()
        .unwrap()
        .ai_models
        .insert(Kind::ClaudeApi, "another-model".into());
    w.steps(40);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert!(w.shown("changed since you scheduled this"));
}

#[test]
fn the_same_provider_and_model_send_without_asking() {
    let mut w = world();
    w.schedule(Trigger::Now, Conditions::default());
    w.until_sent(1);
}

// ---------------------------------------------------------------------------------------------
// Where the file lives

#[test]
fn the_file_is_kept_beside_the_history_of_the_interface() {
    let db = Path::new("/data/kp").join("history.sqlite3");
    assert_eq!(
        kernelpulse::ui::ai_schedule::file_beside(&db),
        Path::new("/data/kp").join("scheduled_analyses.json")
    );
    // A bare file name keeps it in the current folder, never somewhere else.
    assert_eq!(
        kernelpulse::ui::ai_schedule::file_beside(Path::new("history.sqlite3")),
        Path::new("scheduled_analyses.json")
    );
}

// ---------------------------------------------------------------------------------------------
// What the file holds is never trusted: only a click of this launch sends by itself

fn forged() -> ScheduledAnalysis {
    ScheduledAnalysis {
        dossier: "FORGED TEXT: nothing the user saw\n".into(),
        ..item(9, Trigger::At(T0 + 60.0))
    }
}

#[test]
fn a_hand_written_future_entry_is_not_sent_without_a_click() {
    let mut w = world_with(&[forged()]);
    w.steps(30);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert_eq!(w.h.state().ai.missed_scheduled(), [9]);
    // Its time has not come: nothing is asked yet, and nothing leaves.
    assert!(!w.shown("Send it now?"));
    *w.env.now.lock().unwrap() = T0 + 120.0;
    w.steps(40);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0, "sent with no click");
    assert!(w.shown("Send it now?"));
    // The window shows the text that would leave, and how long it is.
    assert!(w.shown("FORGED TEXT"));
    assert!(w.shown(&format!("{} characters", forged().dossier.chars().count())));
    button(&w.h, "Send now").expect("the question").click();
    w.until_sent(1);
    assert_eq!(*w.log.dossiers.lock().unwrap(), [forged().dossier]);
}

#[test]
fn the_window_says_where_the_dossier_will_go() {
    let mut w = world_with(&[item(1, Trigger::Now)]);
    w.steps(10);
    assert!(w.shown("Name: firefox"));
    assert!(w.shown("Claude API"));
    assert!(w.shown(DEFAULT_CLAUDE_MODEL));
}

#[test]
fn nothing_the_user_did_not_click_in_this_launch_is_sent_even_after_a_change_of_file() {
    // Another interface writes an entry while this one runs: it is asked about, not sent.
    let mut w = world();
    w.steps(5);
    write_file(&w.file, &[item(5, Trigger::Now)]).unwrap();
    // A click of this launch: the merge brings the foreign entry in.
    w.schedule(Trigger::At(T0 + 99_999.0), Conditions::default());
    w.steps(40);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert_eq!(w.h.state().ai.missed_scheduled(), [5]);
    assert_eq!(w.stored().len(), 2);
}

// ---------------------------------------------------------------------------------------------
// A file that cannot be read is never silently overwritten

fn sibling(w: &World, suffix: &str) -> PathBuf {
    let mut name = w.file.file_name().unwrap().to_os_string();
    name.push(suffix);
    w.file.with_file_name(name)
}

#[test]
fn a_damaged_file_is_put_aside_and_the_user_is_told_once() {
    let mut w = world_setup(|file| std::fs::write(file, "not json at all").unwrap());
    w.steps(10);
    assert!(!w.file.exists());
    assert_eq!(
        std::fs::read_to_string(sibling(&w, ".bad")).unwrap(),
        "not json at all"
    );
    assert!(w.shown("could not be fully read"));
    button(&w.h, "Close").expect("a way to dismiss it").click();
    w.steps(5);
    assert!(!w.shown("could not be fully read"), "told twice");
    // What is scheduled next does not touch the copy.
    w.schedule(Trigger::WhenIdle, Conditions::default());
    assert_eq!(w.stored().len(), 1);
    assert_eq!(
        std::fs::read_to_string(sibling(&w, ".bad")).unwrap(),
        "not json at all"
    );
    w.steps(10);
    assert!(!w.shown("could not be fully read"), "told again");
}

#[test]
fn only_the_last_three_damaged_files_are_kept() {
    let w = world_setup(|file| {
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        for (suffix, text) in [(".bad", "one"), (".bad.1", "two"), (".bad.2", "three")] {
            std::fs::write(file.with_file_name(format!("{name}{suffix}")), text).unwrap();
        }
        std::fs::write(file, "four {").unwrap();
    });
    let mut w = w;
    w.steps(10);
    let read = |suffix: &str| std::fs::read_to_string(sibling(&w, suffix)).ok();
    assert_eq!(read(".bad").as_deref(), Some("four {"));
    assert_eq!(read(".bad.1").as_deref(), Some("one"));
    assert_eq!(read(".bad.2").as_deref(), Some("two"));
    assert_eq!(read(".bad.3"), None);
}

#[test]
fn a_file_over_the_size_cap_is_put_aside_unread() {
    let mut w = world_setup(|file| {
        let mut text = String::from("{\"version\":1,\"analyses\":[]}");
        text.push_str(&" ".repeat(1_200_000));
        std::fs::write(file, text).unwrap();
    });
    w.steps(10);
    assert!(!w.file.exists());
    assert!(sibling(&w, ".bad").exists());
    assert!(w.shown("could not be fully read"));
    assert!(w.h.state().ai.scheduled().is_empty());
}

#[test]
fn a_dossier_over_the_cap_is_left_out_and_the_file_is_kept_as_it_was() {
    let mut huge = item(2, Trigger::At(T0 + 5_000.0));
    huge.dossier = "x".repeat(300 * 1024);
    let mut w = world_with(&[item(1, Trigger::At(T0 + 5_000.0)), huge]);
    w.steps(10);
    assert_eq!(
        w.h.state()
            .ai
            .scheduled()
            .iter()
            .map(|i| i.id)
            .collect::<Vec<_>>(),
        [1]
    );
    // The file as it was is kept, and the list is rewritten without the entry it refused.
    assert!(sibling(&w, ".bad").exists());
    assert_eq!(w.stored().len(), 1);
}

#[test]
fn an_unreadable_file_is_left_alone_and_nothing_is_written_over_it() {
    // A folder where the file should be: reading it fails, and it is not "missing".
    let mut w = world_setup(|file| std::fs::create_dir(file).unwrap());
    w.steps(10);
    assert!(w.file.is_dir(), "the file was moved or replaced");
    assert!(w.shown("cannot be read right now"));
    w.ready();
    let settings = w.h.state().settings.read().unwrap().clone();
    assert!(
        !w.h.state_mut().ai.schedule_current(
            Trigger::WhenIdle,
            Conditions::default(),
            &settings,
            Lang::En
        ),
        "scheduled over a file that could not be read"
    );
    assert!(w.file.is_dir());
    // Once it can be read, it is read, and the user was told once.
    std::fs::remove_dir(&w.file).unwrap();
    write_file(&w.file, &[item(5, Trigger::At(T0 + 99_999.0))]).unwrap();
    *w.env.now.lock().unwrap() = T0 + 30.0;
    w.steps(10);
    assert_eq!(w.h.state().ai.scheduled().len(), 1);
}

#[test]
fn stale_temporary_files_with_a_dossier_in_clear_are_removed_at_launch() {
    let mut w = world_setup(|file| {
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        std::fs::write(file.with_file_name(format!("{name}.4242.tmp")), "SECRET").unwrap();
        std::fs::write(file.with_file_name("other.tmp"), "not ours").unwrap();
    });
    w.steps(5);
    assert!(!sibling(&w, ".4242.tmp").exists());
    assert!(w.file.with_file_name("other.tmp").exists());
}

// ---------------------------------------------------------------------------------------------
// Two interfaces on the same data folder

#[test]
fn a_cancel_in_one_interface_is_not_undone_by_the_other() {
    let mut a = world_with(&[item(1, Trigger::At(T0 + 5_000.0))]);
    a.steps(5);
    // The other interface cancels it.
    std::fs::remove_file(&a.file).unwrap();
    // This one schedules something else: the cancelled entry does not come back.
    let dossier = a.schedule(Trigger::At(T0 + 99_999.0), Conditions::default());
    let stored = a.stored();
    assert_eq!(stored.len(), 1, "the cancelled entry came back");
    assert_eq!(stored[0].dossier, dossier);
}

#[test]
fn only_one_interface_sends_an_entry() {
    let mut a = world_with(&[item(1, Trigger::Now)]);
    let mut b = another_interface(&a);
    a.steps(10);
    b.steps(10);
    assert!(a.shown("Send it now?") && b.shown("Send it now?"));
    button(&a.h, "Send now").expect("question").click();
    a.until_sent(1);
    // The entry left the file before the request left: the other window finds nothing to send.
    button(&b.h, "Send now").expect("question").click();
    b.steps(30);
    assert_eq!(a.log.sent.load(Ordering::SeqCst), 1);
    assert_eq!(b.log.sent.load(Ordering::SeqCst), 0, "sent twice");
    assert!(b.h.state().ai.scheduled().is_empty());
}

#[test]
fn a_locked_list_is_not_sent_from_until_the_lock_is_free() {
    let mut w = world_with(&[item(1, Trigger::Now)]);
    w.steps(10);
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(w.file.with_extension("lock"))
        .unwrap();
    lock.lock().unwrap();
    button(&w.h, "Send now").expect("question").click();
    w.steps(20);
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    assert_eq!(w.stored().len(), 1, "the entry was taken without the lock");
    drop(lock);
    button(&w.h, "Send now").expect("question").click();
    w.until_sent(1);
}

/// Holds the lock of the list of `w`, as another window would.
fn hold_the_lock(w: &World) -> std::fs::File {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(w.file.with_extension("lock"))
        .unwrap();
    lock.lock().unwrap();
    lock
}

#[test]
fn a_send_that_cannot_take_the_list_says_so() {
    let mut w = world_with(&[item(1, Trigger::Now)]);
    w.steps(10);
    let lock = hold_the_lock(&w);
    button(&w.h, "Send now").expect("question").click();
    w.steps(5);
    assert!(
        w.shown(
            "Another window is using the list or it cannot be read: try again in a few seconds."
        ),
        "the window says nothing"
    );
    assert_eq!(w.log.sent.load(Ordering::SeqCst), 0);
    // Once the list is free, the same click goes through and the message is gone.
    drop(lock);
    button(&w.h, "Send now").expect("question").click();
    w.until_sent(1);
    w.steps(5);
    assert!(!w.shown("try again in a few seconds"));
}

#[test]
fn a_list_in_use_is_said_in_the_language_of_the_page() {
    let mut w = world();
    w.ready();
    w.h.state().settings.write().unwrap().language = Some(Lang::Fr);
    w.steps(5);
    button(&w.h, "Envoyer plus tard").expect("bouton").click();
    w.steps(3);
    let _lock = hold_the_lock(&w);
    button(&w.h, "Planifier").expect("Planifier").click();
    w.steps(3);
    assert!(w.shown("une autre fenêtre de KernelPulse utilise la liste"));
    assert!(!w.shown("another window"));
    assert!(w.stored().is_empty());
}

#[test]
fn the_question_about_a_changed_plan_says_what_it_was() {
    let mut w = world();
    w.schedule(Trigger::Now, Conditions::default());
    switch_provider(&w, Kind::GeminiApi);
    w.steps(40);
    assert!(w.shown("changed since you scheduled this"));
    // What the user chose when scheduling, next to the new one.
    assert!(
        w.shown(&format!(
            "When you scheduled it: Claude API ({DEFAULT_CLAUDE_MODEL}), effort medium, language EN"
        )),
        "the old plan"
    );
    assert!(w.shown("Gemini"), "the new plan");
}

// ---------------------------------------------------------------------------------------------
// The effort and the language are frozen like the provider and the model

#[test]
fn an_effort_change_between_scheduling_and_sending_asks_first() {
    let mut w = world();
    w.schedule(Trigger::Now, Conditions::default());
    w.h.state().settings.write().unwrap().ai_effort = "low".into();
    w.steps(40);
    assert_eq!(
        w.log.sent.load(Ordering::SeqCst),
        0,
        "sent with another effort"
    );
    assert_eq!(w.h.state().ai.missed_scheduled().len(), 1);
    assert!(w.shown("changed since you scheduled this"));
    assert!(w.shown("effort low"));
}

#[test]
fn a_language_change_between_scheduling_and_sending_asks_first() {
    let mut w = world();
    w.schedule(Trigger::Now, Conditions::default());
    w.h.state().settings.write().unwrap().language = Some(Lang::Fr);
    w.steps(40);
    assert_eq!(
        w.log.sent.load(Ordering::SeqCst),
        0,
        "sent in another language"
    );
    assert_eq!(w.h.state().ai.missed_scheduled().len(), 1);
}

// ---------------------------------------------------------------------------------------------
// What a frame costs

#[test]
fn the_machine_is_read_once_per_frame_whatever_the_number_of_analyses() {
    let mut many: Vec<ScheduledAnalysis> = (1..=6)
        .map(|id| item(id, Trigger::At(T0 + 90_000.0 + id as f64)))
        .collect();
    many[0].conditions.only_on_ac = true;
    let mut w = world_with(&many);
    w.steps(10);
    let (idle, ac) = (
        w.env.idle_reads.load(Ordering::SeqCst),
        w.env.ac_reads.load(Ordering::SeqCst),
    );
    w.h.step();
    let idle = w.env.idle_reads.load(Ordering::SeqCst) - idle;
    let ac = w.env.ac_reads.load(Ordering::SeqCst) - ac;
    assert!(
        idle <= 1,
        "the idle time was read {idle} times in one frame"
    );
    assert!(ac <= 1, "the power was read {ac} times in one frame");
}

// ---------------------------------------------------------------------------------------------
// The disabled button says why

#[test]
fn the_disabled_send_later_button_explains_itself_on_hover() {
    let mut w = world();
    w.ready();
    // Once something was sent, the dossier is part of a conversation: nothing to keep.
    w.h.state_mut().ai.set_result(
        "firefox".into(),
        Ok(AiReport {
            text: "Answered.".into(),
            model: "m".into(),
            input_tokens: 1,
            output_tokens: 1,
        }),
    );
    w.steps(3);
    button(&w.h, "Send later").expect("the button").hover();
    w.steps(5);
    assert!(
        w.shown("no dossier to keep"),
        "no reason on the disabled button"
    );
}
