//! The detail sheet of the simple mode (E9): consumption tiles, "About" and "File" blocks, last
//! uses of camera, microphone and location, and the two system actions. Nothing is read from the
//! machine: the file facts and the actions are scripted, the measures are injected.

mod common;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::i18n;
use kernelpulse::ui::App;
use kernelpulse::ui::simple::IdentityProvider;
use kernelpulse::ui::simple::app_card::{self, CardFacts, CardMeasures};
use kernelpulse::ui::simple::app_list::build_rows;
use kernelpulse::ui::simple::file_details::{FileInfoProvider, FileState};
use kernelpulse::ui::tour::model::TOUR_VERSION;
use kernelpulse_core::access::{AccessSources, Source};
use kernelpulse_core::config::{Offer, Settings, ThemePref, TutorialState, UiMode};
use kernelpulse_core::identity::file_info::FileInfo;
use kernelpulse_core::identity::{AppIdentity, Signature};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{AccessKind, AppAccess, GpuUsage, Snapshot};

const FIREFOX_EXE: &str = "/usr/bin/firefox";
const OWN_PID: u32 = 4_000_000_000;

struct Plain;

impl IdentityProvider for Plain {
    fn identify(&self, exe: &Path, _lang: Lang) -> AppIdentity {
        AppIdentity {
            display_name: exe
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            publisher: None,
            signature: Signature::Unknown,
            description: None,
            icon_key: None,
            package: None,
            impersonation: None,
        }
    }
}

/// Facts and actions scripted; the calls are recorded.
#[derive(Clone, Default)]
struct Files {
    calls: Arc<Mutex<Vec<String>>>,
    /// The launches fail.
    fail: bool,
    /// What the machine offers for access records (all complete by default).
    sources: Option<AccessSources>,
}

impl Files {
    fn launched(&self, what: String) -> Option<Receiver<bool>> {
        self.calls.lock().unwrap().push(what);
        let (answer, result) = channel();
        answer.send(!self.fail).unwrap();
        Some(result)
    }
}

impl FileInfoProvider for Files {
    fn read(&self, exe: &Path) -> FileInfo {
        FileInfo {
            file_name: exe.file_name().unwrap().to_string_lossy().into_owned(),
            version: Some("1.2.3.4".into()),
            size: Some(2048),
            created: Some(common::FIXTURE_TS - 86_400.0 * 400.0),
            modified: Some(common::FIXTURE_TS - 86_400.0 * 30.0),
            first_seen: Some(common::FIXTURE_TS - 86_400.0 * 10.0),
            signer_country: Some("FR".into()),
        }
    }

    fn access_sources(&self) -> AccessSources {
        self.sources.unwrap_or(AccessSources {
            connections: Source::Complete,
            camera: Source::Complete,
            microphone: Source::Complete,
            location: Source::Complete,
        })
    }

    fn open_location(&self, exe: &Path) -> Option<Receiver<bool>> {
        self.launched(format!("open {}", exe.display()))
    }

    fn show_properties(&self, exe: &Path) -> Option<Receiver<bool>> {
        self.launched(format!("props {}", exe.display()))
    }

    fn has_properties(&self) -> bool {
        true
    }
}

fn settings() -> Settings {
    Settings {
        ui_mode: Some(UiMode::Simple),
        language: Some(Lang::En),
        theme: ThemePref::Dark,
        not_antivirus_notice_seen: true,
        tutorial: TutorialState {
            version_seen: TOUR_VERSION,
            offer: Offer::Done,
        },
        ..Settings::default()
    }
}

/// The fixture with two more `firefox` processes (three instances).
fn snapshot() -> Snapshot {
    let mut snapshot = common::fixture_snapshot();
    let firefox = snapshot
        .processes
        .iter()
        .find(|p| p.pid == 801)
        .expect("firefox")
        .clone();
    for pid in [802, 803] {
        snapshot.processes.push(kernelpulse_core::model::ProcInfo {
            pid,
            ..firefox.clone()
        });
    }
    snapshot
}

fn app(files: &Files) -> App {
    let mut app = App::new_for_test(settings(), snapshot(), common::temp_db_path());
    app.set_identity_provider(Box::new(Plain));
    app.set_file_info_provider(Box::new(files.clone()));
    app.simple.identity_lookup_inline = true;
    app
}

/// The app with the card of firefox open.
fn open_card(app: App) -> Harness<'static, App> {
    let mut h = common::harness(app);
    h.run();
    h.get_by_role_and_label(Role::Button, "firefox").click();
    h.run();
    h
}

fn text_of(node: &egui_kittest::Node<'_>) -> String {
    let n = node.accesskit_node();
    n.value()
        .or_else(|| n.label())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn texts(h: &Harness<'static, App>) -> Vec<String> {
    h.query_all_by_label_contains("")
        .map(|n| text_of(&n))
        .collect()
}

fn on_screen(h: &Harness<'static, App>, needle: &str) -> bool {
    texts(h).iter().any(|t| t.contains(needle))
}

fn inject(app: &App, change: impl FnOnce(&mut Snapshot)) {
    let mut shared = app.collector.shared.lock().expect("shared state");
    change(&mut shared.snapshot);
}

#[test]
fn unmeasured_values_are_said_so_never_zero() {
    let files = Files::default();
    let h = open_card(app(&files));
    for title in ["GPU", "Connections", "Network"] {
        assert!(
            texts(&h)
                .iter()
                .any(|t| t.starts_with(title) && t.contains("Not measured")),
            "{title} is not shown as not measured: {:?}",
            texts(&h)
        );
    }
    assert!(
        on_screen(&h, "The system gives no network rate per program"),
        "the network tile says why"
    );
    // The access block too.
    assert!(texts(&h).iter().any(|t| t == "Not measured"), "access");
}

#[test]
fn measured_values_are_summed_over_the_instances() {
    let files = Files::default();
    let app = app(&files);
    inject(&app, |s| {
        s.extras.gpu = Some(GpuUsage {
            total_pct: 40.0,
            per_process: Some([(801, 10.0), (802, 5.0), (1, 30.0)].into()),
            partial: false,
        });
        s.extras.connections = Some([(801, 3), (803, 4), (1, 50)].into());
        s.extras.access = Some(vec![
            AppAccess {
                app: FIREFOX_EXE.into(),
                kind: AccessKind::Camera,
                last_start: Some(common::FIXTURE_TS - 100.0),
                last_stop: None,
                in_use: true,
            },
            AppAccess {
                app: FIREFOX_EXE.into(),
                kind: AccessKind::Microphone,
                last_start: Some(common::FIXTURE_TS - 5000.0),
                last_stop: Some(common::FIXTURE_TS - 4000.0),
                in_use: false,
            },
            AppAccess {
                app: "/usr/bin/other".into(),
                kind: AccessKind::Location,
                last_start: Some(1.0),
                last_stop: Some(2.0),
                in_use: false,
            },
        ]);
    });
    let h = open_card(app);
    let all = texts(&h);
    assert!(
        all.iter().any(|t| t.starts_with("GPU") && t.contains("15")),
        "{all:?}"
    );
    assert!(
        all.iter()
            .any(|t| t.starts_with("Connections") && t.ends_with('7')),
        "{all:?}"
    );
    assert!(all.iter().any(|t| t == "Camera: in use now"), "{all:?}");
    assert!(
        all.iter()
            .any(|t| t.starts_with("Microphone: last used 2023-11-1")),
        "{all:?}"
    );
    assert!(
        all.iter().any(|t| t == "Location: nothing seen"),
        "another program's access is not this one's: {all:?}"
    );
}

#[test]
fn file_block_shows_what_is_known_about_the_file() {
    let files = Files::default();
    let h = open_card(app(&files));
    for expected in [
        "Name: firefox",
        "Version: 1.2.3.4",
        "Size: 2.0 KiB",
        "Created: 2022-1",
        "Modified: 2023-10-",
        "First seen by KernelPulse: 2023-11-0",
        "Certificate country: FR",
        "Location: /usr/bin/firefox",
    ] {
        assert!(
            on_screen(&h, expected),
            "{expected:?} missing in {:?}",
            texts(&h)
        );
    }
    assert!(
        on_screen(&h, "No plain-language description"),
        "about block"
    );
}

#[test]
fn location_and_properties_buttons_call_the_system_once() {
    let files = Files::default();
    let mut h = open_card(app(&files));
    h.get_by_role_and_label(Role::Button, "Open location")
        .click();
    h.run();
    h.get_by_role_and_label(Role::Button, "File properties")
        .click();
    h.run();
    assert_eq!(
        *files.calls.lock().unwrap(),
        [
            format!("open {FIREFOX_EXE}"),
            format!("props {FIREFOX_EXE}"),
        ]
    );
}

#[test]
fn texts_exist_in_french() {
    let files = Files::default();
    let mut s = settings();
    s.language = Some(Lang::Fr);
    let mut app = App::new_for_test(s, snapshot(), common::temp_db_path());
    app.set_identity_provider(Box::new(Plain));
    app.set_file_info_provider(Box::new(files));
    app.simple.identity_lookup_inline = true;
    let mut h = common::harness(app);
    h.run();
    h.get_by_role_and_label(Role::Button, "firefox").click();
    h.run();
    for expected in [
        "Ouvrir l'emplacement",
        "Propriétés du fichier",
        "Non mesuré",
    ] {
        assert!(on_screen(&h, expected), "{expected:?} missing");
    }
}

#[test]
fn sheet_fits_the_narrowest_side_panel() {
    let snapshot = snapshot();
    let rows = build_rows(&snapshot.processes, &snapshot.system, OWN_PID);
    let row = rows
        .iter()
        .find(|r| r.name == "firefox")
        .expect("firefox")
        .clone();
    let identity = Plain.identify(Path::new(FIREFOX_EXE), Lang::En);
    let measures = CardMeasures::new(&snapshot, &row);
    let info = FileState::Ready(Files::default().read(&PathBuf::from(FIREFOX_EXE)));
    const WIDTH: f32 = 280.0;
    // A long name, the biggest text scale, both languages: nothing leaves the panel and the name
    // never runs under the dismiss button.
    for (lang, scale) in [
        (Lang::En, 1.0),
        (Lang::Fr, 1.0),
        (Lang::En, 1.5),
        (Lang::Fr, 1.5),
    ] {
        let mut identity = identity.clone();
        identity.display_name = "A_very_long_program_name_without_any_space_at_all.exe".into();
        let (row, measures, info) = (row.clone(), measures.clone(), info.clone());
        let mut h = Harness::builder()
            .with_size(egui::vec2(WIDTH, 2400.0))
            .with_context_setup(move |ctx| {
                kernelpulse::ui::init_context(ctx, ThemePref::Dark, scale)
            })
            .build_ui(move |ui| {
                i18n::set_lang(lang);
                let facts = CardFacts {
                    measures: &measures,
                    file: &info,
                    sources: None,
                    launch_failed: true,
                    can_show_properties: true,
                    usual: None,
                    show_usual: true,
                };
                app_card::show(ui, &row, &identity, lang, &facts);
            });
        h.run();
        for node in h.query_all_by_label_contains("") {
            let rect = node.rect();
            assert!(
                rect.max.x <= WIDTH + 0.5 && rect.min.x >= -0.5,
                "{lang:?} x{scale}: {:?} leaves the {WIDTH} px panel: {rect:?}",
                text_of(&node)
            );
        }
        let dismiss = if lang == Lang::En {
            "Close the details"
        } else {
            "Fermer les détails"
        };
        let button = h.get_by_role_and_label(Role::Button, dismiss).rect();
        for node in h.query_all_by_label_contains("A_very_long") {
            assert!(
                !node.rect().intersects(button),
                "{lang:?} x{scale}: the name runs under the dismiss button"
            );
        }
    }
}

#[test]
fn an_access_without_known_end_says_so() {
    let files = Files::default();
    let app = app(&files);
    inject(&app, |s| {
        s.extras.access = Some(vec![AppAccess {
            app: FIREFOX_EXE.into(),
            kind: AccessKind::Location,
            last_start: Some(common::FIXTURE_TS - 100.0),
            last_stop: None,
            in_use: false,
        }]);
    });
    let h = open_card(app);
    assert!(
        texts(&h)
            .iter()
            .any(|t| t.starts_with("Location: started 2023-11-1") && t.ends_with("end unknown")),
        "{:?}",
        texts(&h)
    );
}

#[test]
fn a_gpu_total_without_per_process_figures_is_not_measured() {
    let files = Files::default();
    let app = app(&files);
    inject(&app, |s| {
        s.extras.gpu = Some(GpuUsage {
            total_pct: 40.0,
            per_process: None,
            partial: false,
        });
    });
    let h = open_card(app);
    assert!(
        texts(&h)
            .iter()
            .any(|t| t.starts_with("GPU") && t.contains("Not measured")),
        "{:?}",
        texts(&h)
    );
}

/// The instances of the card are 801, 802 and 803.
fn card_with_gpu(per_process: &[(u32, f32)], partial: bool) -> Vec<String> {
    let files = Files::default();
    let app = app(&files);
    inject(&app, |s| {
        s.extras.gpu = Some(GpuUsage {
            total_pct: 40.0,
            per_process: Some(per_process.iter().copied().collect()),
            partial,
        });
    });
    texts(&open_card(app))
}

#[test]
fn a_gpu_figure_with_unread_instances_is_partial() {
    // 803 could not be read: what is known is a lower bound.
    let all = card_with_gpu(&[(801, 10.0), (802, 5.0)], true);
    assert!(
        all.iter()
            .any(|t| t.starts_with("GPU") && t.contains("15") && t.ends_with("(partial)")),
        "{all:?}"
    );
}

#[test]
fn a_gpu_figure_of_instances_that_all_could_be_read_is_exact() {
    let all = card_with_gpu(&[(801, 10.0), (802, 5.0), (803, 0.0)], true);
    assert!(
        all.iter()
            .any(|t| t.starts_with("GPU") && t.contains("15") && !t.contains("partial")),
        "{all:?}"
    );
}

#[test]
fn no_instance_among_the_readable_ones_is_not_measured_not_zero() {
    let all = card_with_gpu(&[(1, 30.0)], true);
    assert!(
        all.iter()
            .any(|t| t.starts_with("GPU") && t.contains("Not measured")),
        "{all:?}"
    );
}

#[test]
fn instances_missing_from_a_complete_reading_are_idle() {
    let all = card_with_gpu(&[(1, 30.0)], false);
    assert!(
        all.iter().any(|t| t.starts_with("GPU")
            && t.contains('0')
            && !t.contains("Not measured")
            && !t.contains("partial")),
        "{all:?}"
    );
}

#[test]
fn connections_known_for_some_instances_are_partial_and_none_known_is_not_measured() {
    let files = Files::default();
    // Only 801 could be read: the figure is partial.
    let partial = app(&files);
    inject(&partial, |s| {
        s.extras.connections = Some([(801, 3)].into());
        s.extras.connections_partial = true;
    });
    let h = open_card(partial);
    assert!(
        texts(&h)
            .iter()
            .any(|t| t.starts_with("Connections") && t.ends_with("3 (partial)")),
        "{:?}",
        texts(&h)
    );
    // Nothing known for any instance: not measured, never 0.
    let none = app(&files);
    inject(&none, |s| {
        s.extras.connections = Some([(1, 9)].into());
        s.extras.connections_partial = true;
    });
    let h = open_card(none);
    assert!(
        texts(&h)
            .iter()
            .any(|t| t.starts_with("Connections") && t.contains("Not measured")),
        "{:?}",
        texts(&h)
    );
}

#[test]
fn a_failed_launch_tells_the_user() {
    let files = Files {
        fail: true,
        ..Files::default()
    };
    let mut h = open_card(app(&files));
    assert!(!on_screen(&h, "The system could not do that."));
    h.get_by_role_and_label(Role::Button, "Open location")
        .click();
    h.run();
    h.run();
    assert!(
        on_screen(&h, "The system could not do that."),
        "{:?}",
        texts(&h)
    );
}

#[test]
fn access_is_collected_over_every_file_the_instances_run_from() {
    let files = Files::default();
    let mut snap = snapshot();
    for p in &mut snap.processes {
        if p.pid == 802 {
            p.exe = Some("/opt/other/firefox".into());
        }
    }
    snap.extras.access = Some(vec![AppAccess {
        app: "/opt/other/firefox".into(),
        kind: AccessKind::Camera,
        last_start: Some(common::FIXTURE_TS - 100.0),
        last_stop: None,
        in_use: true,
    }]);
    let mut app = App::new_for_test(settings(), snap, common::temp_db_path());
    app.set_identity_provider(Box::new(Plain));
    app.set_file_info_provider(Box::new(files));
    app.simple.identity_lookup_inline = true;
    let h = open_card(app);
    assert!(on_screen(&h, "Camera: in use now"), "{:?}", texts(&h));
}

#[test]
fn access_without_any_known_path_is_not_measured_and_the_file_says_why() {
    let files = Files::default();
    let mut snap = snapshot();
    for p in &mut snap.processes {
        if p.name == "firefox" {
            p.exe = None;
        }
    }
    snap.extras.access = Some(vec![]);
    let mut app = App::new_for_test(settings(), snap, common::temp_db_path());
    app.set_identity_provider(Box::new(Plain));
    app.set_file_info_provider(Box::new(files));
    app.simple.identity_lookup_inline = true;
    let h = open_card(app);
    assert!(
        texts(&h).iter().any(|t| t == "Not measured"),
        "{:?}",
        texts(&h)
    );
    assert!(
        on_screen(&h, "location of this program is unknown"),
        "{:?}",
        texts(&h)
    );
}

#[test]
fn a_kind_without_source_is_not_measured_and_a_limited_one_is_incomplete() {
    let files = Files {
        sources: Some(AccessSources {
            connections: Source::Complete,
            camera: Source::Limited("through_video_devices"),
            microphone: Source::Complete,
            location: Source::Missing("not_supported_on_os"),
        }),
        ..Files::default()
    };
    let app = app(&files);
    inject(&app, |s| s.extras.access = Some(vec![]));
    let h = open_card(app);
    let all = texts(&h);
    assert!(all.iter().any(|t| t == "Location: Not measured"), "{all:?}");
    assert!(
        all.iter()
            .any(|t| t == "Camera: nothing seen (information incomplete)"),
        "{all:?}"
    );
    assert!(
        all.iter().any(|t| t == "Microphone: nothing seen"),
        "{all:?}"
    );
}

#[test]
fn french_says_in_use_the_same_way_for_every_kind() {
    let files = Files::default();
    let mut s = settings();
    s.language = Some(Lang::Fr);
    let mut snap = snapshot();
    snap.extras.access = Some(vec![AppAccess {
        app: FIREFOX_EXE.into(),
        kind: AccessKind::Microphone,
        last_start: Some(1.0),
        last_stop: None,
        in_use: true,
    }]);
    let mut app = App::new_for_test(s, snap, common::temp_db_path());
    app.set_identity_provider(Box::new(Plain));
    app.set_file_info_provider(Box::new(files));
    app.simple.identity_lookup_inline = true;
    let h = open_card(app);
    assert!(
        on_screen(&h, "Micro : en cours d'utilisation"),
        "{:?}",
        texts(&h)
    );
}

#[test]
fn unknown_sources_are_not_measured_rather_than_nothing_seen() {
    let mut snapshot = snapshot();
    snapshot.extras.access = Some(vec![]);
    let rows = build_rows(&snapshot.processes, &snapshot.system, OWN_PID);
    let row = rows
        .iter()
        .find(|r| r.name == "firefox")
        .expect("firefox")
        .clone();
    let identity = Plain.identify(Path::new(FIREFOX_EXE), Lang::En);
    let measures = CardMeasures::new(&snapshot, &row);
    let mut h = Harness::builder()
        .with_size(egui::vec2(400.0, 1600.0))
        .with_context_setup(|ctx| kernelpulse::ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui(move |ui| {
            i18n::set_lang(Lang::En);
            let facts = CardFacts {
                measures: &measures,
                file: &FileState::Loading,
                sources: None,
                launch_failed: false,
                can_show_properties: false,
                usual: None,
                show_usual: true,
            };
            app_card::show(ui, &row, &identity, Lang::En, &facts);
        });
    h.run();
    let all: Vec<String> = h
        .query_all_by_label_contains("Camera")
        .map(|n| text_of(&n))
        .collect();
    assert!(all.iter().any(|t| t == "Camera: Not measured"), "{all:?}");
}

#[test]
fn the_sheet_of_an_app_says_what_is_usual_from_the_shared_set() {
    use kernelpulse_core::insights::{BaselineSet, UsualRange};
    const MIB: u64 = 1 << 20;
    let files = Files::default();
    let h = open_card(app(&files));
    assert!(
        on_screen(&h, "Usual: not enough history"),
        "{:?}",
        texts(&h)
    );
    // Once the set is built, the next frame shows the range of the program.
    let app = app(&files);
    app.collector
        .baseline
        .set(std::sync::Arc::new(BaselineSet::from_ranges([(
            "firefox".to_string(),
            UsualRange {
                minutes: 5_000,
                days: 5,
                cpu_p50: 0.2,
                cpu_p95: 4.6,
                mem_p50: 137 * MIB,
                mem_p95: 547 * MIB,
                mem_max: 900 * MIB,
                instances_p50: 1,
                instances_p95: 3,
            },
        )])));
    let h = open_card(app);
    assert!(
        on_screen(&h, "Usual: processor 0.2 to 4.6 % of one core"),
        "{:?}",
        texts(&h)
    );
}
