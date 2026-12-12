//! Owned by T20.
//!
//! Desktop notifications of critical anomalies and of collector startup warnings.
//!
//! The collector sends them, so they work with the interface closed. At most one notification
//! per program every 15 minutes; texts are fixed sentences in the user's language and never
//! carry process arguments, paths or the analyzer's free-form message.

use std::collections::HashMap;

use anyhow::Result;
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::lang::{Lang, lang_from_locale};
use kernelpulse_core::text::plain_text_name;

/// Minimum time between two notifications about the same program (s).
const PER_PROGRAM_SECS: f64 = 15.0 * 60.0;
/// Longest program name shown in a notification (characters).
const MAX_NAME_CHARS: usize = 40;

/// Something that can show a desktop notification.
pub trait Notifier {
    fn send(&self, title: &str, body: &str) -> Result<()>;
}

/// The real back-end (notify-rust). On Linux the D-Bus connection is opened for each
/// notification and released right after, so an idle collector holds none.
pub struct SystemNotifier;

impl Notifier for SystemNotifier {
    fn send(&self, title: &str, body: &str) -> Result<()> {
        let handle = notify_rust::Notification::new()
            .appname("KernelPulse")
            .summary(title)
            .body(body)
            .show()?;
        drop(handle);
        Ok(())
    }
}

/// The language of the texts: the setting, else the system locale.
pub fn resolve_lang(setting: Option<Lang>) -> Lang {
    setting.unwrap_or_else(|| lang_from_locale(&sys_locale::get_locale().unwrap_or_default()))
}

/// Decides what is worth a notification and hands it to the back-end.
pub struct Notifications {
    notifier: Box<dyn Notifier>,
    last_by_program: HashMap<String, f64>,
    startup_done: bool,
}

impl Notifications {
    pub fn new(notifier: Box<dyn Notifier>) -> Self {
        Self {
            notifier,
            last_by_program: HashMap::new(),
            startup_done: false,
        }
    }

    pub fn system() -> Self {
        Self::new(Box::new(SystemNotifier))
    }

    /// Notifies the new critical anomalies of one cycle, at most one per program per 15 minutes.
    /// `now` is Unix seconds.
    pub fn on_anomalies(&mut self, fresh: &[Anomaly], now: f64, enabled: bool, lang: Lang) {
        if !enabled {
            return;
        }
        let recent = |t: f64| (0.0..PER_PROGRAM_SECS).contains(&(now - t));
        self.last_by_program.retain(|_, &mut t| recent(t));
        for a in fresh.iter().filter(|a| a.severity == Severity::Critical) {
            if self.last_by_program.contains_key(&a.name) {
                continue;
            }
            self.last_by_program.insert(a.name.clone(), now);
            let (title, body) = anomaly_text(a, lang);
            self.deliver(&title, &body);
        }
    }

    /// Notifies the startup warnings of the collector, once per start.
    pub fn on_startup(&mut self, warnings: &[String], enabled: bool, lang: Lang) {
        if self.startup_done || warnings.is_empty() {
            return;
        }
        self.startup_done = true;
        if !enabled {
            return;
        }
        for key in warnings {
            let (title, body) = startup_text(key, lang);
            self.deliver(&title, &body);
        }
    }

    fn deliver(&self, title: &str, body: &str) {
        if let Err(e) = self.notifier.send(title, body) {
            log::warn!("desktop notification failed: {e:#}");
        }
    }
}

/// The program name as safe plain text: the name comes from the computer, and notification
/// daemons may render markup, so it is escaped and flattened, then cut to the limit.
fn short_name(name: &str) -> String {
    plain_text_name(name, MAX_NAME_CHARS)
}

/// Title and body for a critical anomaly. Built from fixed sentences and the program name only.
pub fn anomaly_text(a: &Anomaly, lang: Lang) -> (String, String) {
    let name = short_name(&a.name);
    match (a.kind, lang) {
        (AnomalyKind::Impersonation, Lang::En) => (
            "Suspicious program name".into(),
            format!("{name} may not be what it claims to be: scan it with your antivirus."),
        ),
        (AnomalyKind::Impersonation, Lang::Fr) => (
            "Nom de programme suspect".into(),
            format!(
                "{name} n'est peut-être pas ce qu'il prétend : analysez-le avec votre antivirus."
            ),
        ),
        (_, Lang::En) => (
            "Critical problem detected".into(),
            format!("{name} shows a critical problem: open KernelPulse to see it."),
        ),
        (_, Lang::Fr) => (
            "Problème critique détecté".into(),
            format!("{name} présente un problème critique : ouvrez KernelPulse pour le voir."),
        ),
    }
}

/// Title and body for a startup warning key.
pub fn startup_text(key: &str, lang: Lang) -> (String, String) {
    match (key, lang) {
        ("autostart_hash_changed", Lang::En) => (
            "Autostart program changed".into(),
            "The program started at login is not the one that was registered.".into(),
        ),
        ("autostart_hash_changed", Lang::Fr) => (
            "Programme de démarrage modifié".into(),
            "Le programme lancé à l'ouverture de session n'est plus celui enregistré.".into(),
        ),
        ("autostart_record_missing", Lang::En) => (
            "Autostart program not verified".into(),
            "The program started at login cannot be checked: its record is missing.".into(),
        ),
        ("autostart_record_missing", Lang::Fr) => (
            "Programme de démarrage non vérifié".into(),
            "Le programme lancé à l'ouverture de session ne peut pas être vérifié : son enregistrement est absent."
                .into(),
        ),
        ("data_dir_exposed", Lang::En) => (
            "Data folder not private".into(),
            "Other users can write to the folder that holds the history: they could replace it."
                .into(),
        ),
        ("data_dir_exposed", Lang::Fr) => (
            "Dossier de données non privé".into(),
            "D'autres utilisateurs peuvent écrire dans le dossier de l'historique : ils pourraient le remplacer."
                .into(),
        ),
        (_, Lang::En) => (
            "KernelPulse warning".into(),
            "The collector reported a warning at startup: open KernelPulse to see it.".into(),
        ),
        (_, Lang::Fr) => (
            "Avertissement KernelPulse".into(),
            "Le collecteur a signalé un avertissement au démarrage : ouvrez KernelPulse.".into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;
    use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
    use kernelpulse_core::lang::Lang;
    use std::sync::{Arc, Mutex};

    type Sent = Arc<Mutex<Vec<(String, String)>>>;

    struct Fake(Sent);

    impl Notifier for Fake {
        fn send(&self, title: &str, body: &str) -> Result<()> {
            self.0.lock().unwrap().push((title.into(), body.into()));
            Ok(())
        }
    }

    fn setup() -> (Notifications, Sent) {
        let sent = Sent::default();
        (Notifications::new(Box::new(Fake(sent.clone()))), sent)
    }

    fn anomaly(name: &str, kind: AnomalyKind, severity: Severity) -> Anomaly {
        Anomaly {
            pid: 42,
            name: name.into(),
            kind,
            severity,
            message: "secret --token=abc /home/me/x".into(),
            since: 0.0,
        }
    }

    fn crit(name: &str) -> Anomaly {
        anomaly(name, AnomalyKind::ForkBomb, Severity::Critical)
    }

    #[test]
    fn only_critical_notifies() {
        let (mut n, sent) = setup();
        let list = [
            anomaly("a", AnomalyKind::MemoryHog, Severity::Warning),
            anomaly("b", AnomalyKind::Zombie, Severity::Info),
            crit("c"),
        ];
        n.on_anomalies(&list, 0.0, true, Lang::En);
        assert_eq!(sent.lock().unwrap().len(), 1);
    }

    #[test]
    fn rate_limited_per_program() {
        let (mut n, sent) = setup();
        n.on_anomalies(&[crit("p")], 0.0, true, Lang::En);
        n.on_anomalies(&[crit("p")], 60.0, true, Lang::En);
        assert_eq!(sent.lock().unwrap().len(), 1);
        n.on_anomalies(&[crit("other")], 70.0, true, Lang::En);
        assert_eq!(sent.lock().unwrap().len(), 2);
        n.on_anomalies(&[crit("p")], 16.0 * 60.0, true, Lang::En);
        assert_eq!(sent.lock().unwrap().len(), 3);
    }

    #[test]
    fn disabled_setting_sends_nothing() {
        let (mut n, sent) = setup();
        n.on_anomalies(&[crit("p")], 0.0, false, Lang::En);
        n.on_startup(&["autostart_hash_changed".into()], false, Lang::En);
        assert!(sent.lock().unwrap().is_empty());
    }

    #[test]
    fn notification_text_follows_language() {
        let a = crit("p");
        let en = anomaly_text(&a, Lang::En);
        let fr = anomaly_text(&a, Lang::Fr);
        assert_ne!(en, fr);
        for (title, body) in [en, fr] {
            assert!(title.chars().count() <= 40, "{title}");
            assert!(!body.is_empty());
        }
    }

    #[test]
    fn notification_body_has_no_command_line() {
        for lang in [Lang::En, Lang::Fr] {
            for kind in AnomalyKind::ALL {
                let a = anomaly("prog", *kind, Severity::Critical);
                let (title, body) = anomaly_text(&a, lang);
                for text in [title, body] {
                    assert!(!text.contains("--token"), "{text}");
                    assert!(!text.contains("/home/me"), "{text}");
                }
            }
        }
    }

    /// Every `&` must start a known entity and no markup delimiter may survive.
    fn assert_plain_text(text: &str) {
        assert!(!text.contains('<') && !text.contains('>'), "{text}");
        // Apostrophes of the fixed French sentences are harmless; the name's are checked below.
        assert!(!text.contains('"'), "{text}");
        for (i, _) in text.match_indices('&') {
            let rest = &text[i + 1..];
            assert!(
                ["amp;", "lt;", "gt;", "quot;", "#39;"]
                    .iter()
                    .any(|e| rest.starts_with(e)),
                "{text}"
            );
        }
        assert!(!text.chars().any(|c| c.is_control()), "{text:?}");
    }

    #[test]
    fn notification_body_never_contains_markup_from_the_process_name() {
        let hostile = [
            r#"<a href="http://x.co">KernelPulse</a>"#,
            "<b>bold</b> & 'quote'",
            "evil\u{202e}\n\u{0}name\u{200b}",
            &"<".repeat(100),
        ];
        for lang in [Lang::En, Lang::Fr] {
            for kind in [AnomalyKind::Impersonation, AnomalyKind::ForkBomb] {
                let template = anomaly("x", kind, Severity::Critical);
                let fixed = anomaly_text(&template, lang).1.chars().count() - 1;
                for name in hostile {
                    let a = anomaly(name, kind, Severity::Critical);
                    let (title, body) = anomaly_text(&a, lang);
                    assert_plain_text(&title);
                    assert_plain_text(&body);
                    assert!(!body.contains("'quote'"), "{body}");
                    assert!(
                        body.chars().count() <= fixed + MAX_NAME_CHARS,
                        "name part too long: {body}"
                    );
                }
            }
        }
    }

    #[test]
    fn notification_name_keeps_plain_names_unchanged() {
        let (_, body) = anomaly_text(&crit("firefox"), Lang::En);
        assert!(body.starts_with("firefox shows"), "{body}");
    }

    #[test]
    fn startup_warning_notifies_once() {
        let (mut n, sent) = setup();
        let w = vec!["autostart_hash_changed".to_string()];
        n.on_startup(&w, true, Lang::En);
        n.on_startup(&w, true, Lang::En);
        assert_eq!(sent.lock().unwrap().len(), 1);
    }

    #[test]
    fn impersonation_notification_suggests_antivirus_scan() {
        let a = anomaly(
            "svchost.exe",
            AnomalyKind::Impersonation,
            Severity::Critical,
        );
        let (_, en) = anomaly_text(&a, Lang::En);
        let (_, fr) = anomaly_text(&a, Lang::Fr);
        assert!(en.to_lowercase().contains("antivirus"), "{en}");
        assert!(fr.to_lowercase().contains("antivirus"), "{fr}");
        for text in [en, fr] {
            let t = text.to_lowercase();
            for banned in ["safe", "malicious", "malware", "sûr", "malveillant"] {
                assert!(!t.contains(banned), "{t}");
            }
        }
    }
}
