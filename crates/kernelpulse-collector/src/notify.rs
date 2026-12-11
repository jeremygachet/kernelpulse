//! Owned by T20.
//!
//! Desktop notifications of critical anomalies and of collector startup warnings.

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
        let a = anomaly("svchost.exe", AnomalyKind::Impersonation, Severity::Critical);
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
