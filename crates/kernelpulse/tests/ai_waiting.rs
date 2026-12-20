//! While a request is out the page shows that it waits (an icon, the seconds), and does not
//! ask for a new frame sixty times a second to draw a turning wheel: the window is repainted a
//! few times a second, by the application, and not at all while it is hidden.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::keys::{MemoryStore, SecretStore};
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_ai::{AiProvider, AiReport, ProviderKind, Turn};
use kernelpulse_core::lang::Lang;

/// A provider that answers when the test lets it.
struct Held {
    open: Arc<AtomicBool>,
}

impl AiProvider for Held {
    fn converse(&self, _: &str, _: &str, _: &[Turn]) -> anyhow::Result<AiReport> {
        while !self.open.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(AiReport {
            text: "## In short\nA web browser.\n".into(),
            model: "fake-model".into(),
            input_tokens: 1,
            output_tokens: 1,
        })
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        unreachable!("the AI tab never tests the connection")
    }
}

type H = Harness<'static, App>;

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

fn waiting_page(lang: Lang) -> (H, Arc<AtomicBool>) {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Process(801));
    let store = Arc::new(MemoryStore::default());
    store.set(ProviderKind::ClaudeApi, "sk-test").unwrap();
    app.ai.set_store(store);
    let open = Arc::new(AtomicBool::new(false));
    let provider_open = open.clone();
    app.ai.set_provider_builder(Arc::new(move |_, _| {
        Ok(Box::new(Held {
            open: provider_open.clone(),
        }) as Box<dyn AiProvider>)
    }));
    (common::harness(app), open)
}

fn start_request(h: &mut H, analyze: &str) {
    wait_until(h, "the analysis is possible", |h| {
        h.query_all_by_role(Role::Button).any(|b| {
            b.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(analyze))
                && !b.accesskit_node().is_disabled()
        })
    });
    h.query_all_by_role(Role::Button)
        .find(|b| {
            b.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(analyze))
        })
        .expect("the button")
        .click();
    wait_until(h, "the request is out", |h| h.state().ai.is_running());
}

#[test]
fn a_waiting_request_shows_the_seconds_and_no_turning_wheel() {
    for (lang, analyze, waiting) in [
        (Lang::En, "Analyze firefox", "Analysis in progress"),
        (Lang::Fr, "Analyser firefox", "Analyse en cours"),
    ] {
        let (mut h, open) = waiting_page(lang);
        start_request(&mut h, analyze);
        h.step();
        h.get_by_label_contains(waiting);
        assert!(
            h.query_by_role(Role::ProgressIndicator).is_none(),
            "{lang:?}: a spinner asks for a frame every time it is drawn"
        );
        // Frames come when the application asks for them (a few times a second), not at once:
        // `run` stops when no frame is wanted straight away.
        h.run();
        open.store(true, Ordering::SeqCst);
        wait_until(&mut h, "the answer", |h| !h.state().ai.is_running());
    }
}
