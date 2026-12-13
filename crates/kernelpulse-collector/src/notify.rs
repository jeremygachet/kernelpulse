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
    use kernelpulse_core::history::store::Store;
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

    /// A collector started at time 0: its grace period ends at `GRACE_SECS`.
    fn setup() -> (Notifications, Sent) {
        let sent = Sent::default();
        let mut n = Notifications::with_start(Box::new(Fake(sent.clone())), 0.0);
        // A slow cadence: a time gap is a step of more than half an hour.
        n.set_expected_interval(600.0);
        (n, sent)
    }

    /// Well after the grace period of a collector started at time 0.
    const T0: f64 = 10_000.0;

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

    /// A critical anomaly of its own episode (PID and start time tell the episodes apart).
    fn crit_ep(name: &str, pid: u32, since: f64) -> Anomaly {
        Anomaly {
            pid,
            since,
            ..crit(name)
        }
    }

    fn impersonation(pid: u32, since: f64) -> Anomaly {
        Anomaly::impersonation(pid, "svchost.exe", "svchost.exe", since)
    }

    fn all_active(_: &Anomaly) -> bool {
        true
    }

    fn none_active(_: &Anomaly) -> bool {
        false
    }

    fn fire(n: &mut Notifications, list: &[Anomaly], now: f64) {
        n.on_anomalies(list, &all_active, now, true, Lang::En);
    }

    fn count(sent: &Sent) -> usize {
        sent.lock().unwrap().len()
    }

    fn bodies(sent: &Sent) -> Vec<String> {
        sent.lock().unwrap().iter().map(|m| m.1.clone()).collect()
    }

    #[test]
    fn warning_and_info_never_notify_by_default() {
        let (mut n, sent) = setup();
        let list: Vec<Anomaly> = AnomalyKind::ALL
            .iter()
            .enumerate()
            .flat_map(|(i, kind)| {
                [
                    Anomaly {
                        pid: 100 + i as u32,
                        ..anomaly("a", *kind, Severity::Warning)
                    },
                    Anomaly {
                        pid: 200 + i as u32,
                        ..anomaly("b", *kind, Severity::Info)
                    },
                ]
            })
            .collect();
        fire(&mut n, &list, T0);
        assert_eq!(count(&sent), 0);
        assert_eq!(n.stats().suppressed("severity"), list.len() as u64);
        // Only the minimum severity of the policy decides: it is Critical by default.
        assert_eq!(NotifyPolicy::default().min_severity, Severity::Critical);
    }

    #[test]
    fn at_most_three_notifications_per_ten_minutes_then_one_digest() {
        let (mut n, sent) = setup();
        for i in 0..6u32 {
            fire(
                &mut n,
                &[crit_ep(&format!("p{i}"), 100 + i, T0)],
                T0 + f64::from(i),
            );
        }
        assert_eq!(
            count(&sent),
            3,
            "three bubbles, the others wait for the digest"
        );
        // The digest follows once the burst is over, and it is one message.
        for step in 0..30 {
            fire(&mut n, &[], T0 + 6.0 + f64::from(step) * 5.0);
        }
        assert_eq!(count(&sent), 4, "{:?}", bodies(&sent));
        assert!(bodies(&sent)[3].contains('3'), "{:?}", bodies(&sent));
        // Nothing more inside the same ten minutes, however many other problems appear.
        fire(&mut n, &[crit_ep("late", 900, T0 + 200.0)], T0 + 200.0);
        for step in 0..60 {
            fire(&mut n, &[], T0 + 201.0 + f64::from(step) * 5.0);
        }
        assert_eq!(count(&sent), 4, "{:?}", bodies(&sent));
        // Ten minutes after the first bubble the window is free again.
        fire(&mut n, &[crit_ep("fresh", 901, T0 + 700.0)], T0 + 700.0);
        // The bubble, then the digest that waited for the window: one problem.
        assert_eq!(count(&sent), 6, "{:?}", bodies(&sent));
        assert!(bodies(&sent)[4].starts_with("fresh"), "{:?}", bodies(&sent));
        assert_eq!(bodies(&sent)[5], "1 more problem: open KernelPulse");
    }

    #[test]
    fn digest_text_is_a_fixed_sentence_with_a_count() {
        assert_eq!(
            digest_text(4, Lang::En).1,
            "4 more problems: open KernelPulse"
        );
        assert_eq!(
            digest_text(4, Lang::Fr).1,
            "4 autres problèmes : ouvrez KernelPulse"
        );
        assert_eq!(
            digest_text(1, Lang::En).1,
            "1 more problem: open KernelPulse"
        );
        assert_eq!(
            digest_text(1, Lang::Fr).1,
            "1 autre problème : ouvrez KernelPulse"
        );
        // No program name ever enters it: it is built from the count alone.
        let (mut n, sent) = setup();
        for i in 0..5u32 {
            let name = format!("<b>evil{i}</b>");
            fire(&mut n, &[crit_ep(&name, 100 + i, T0)], T0 + f64::from(i));
        }
        for step in 0..30 {
            fire(&mut n, &[], T0 + 5.0 + f64::from(step) * 5.0);
        }
        let digest = bodies(&sent).pop().unwrap();
        assert_eq!(digest, "2 more problems: open KernelPulse");
    }

    #[test]
    fn same_episode_never_renotifies() {
        let (mut n, sent) = setup();
        let a = crit_ep("p", 7, T0);
        fire(&mut n, &[a.clone()], T0);
        // Long after the delay per program, the same episode is still the same episode.
        fire(&mut n, &[a.clone()], T0 + 3.0 * 3600.0);
        fire(&mut n, &[a], T0 + 6.0 * 3600.0);
        assert_eq!(count(&sent), 1);
        assert_eq!(n.stats().suppressed("episode"), 2);
    }

    #[test]
    fn escalation_to_critical_notifies() {
        let (mut n, sent) = setup();
        n.policy_mut().min_severity = Severity::Warning;
        let warning = Anomaly {
            severity: Severity::Warning,
            ..crit_ep("p", 7, T0)
        };
        fire(&mut n, &[warning.clone()], T0);
        assert_eq!(count(&sent), 1);
        fire(&mut n, &[warning], T0 + 5.0);
        assert_eq!(count(&sent), 1, "same severity, same episode");
        // The same episode gets worse: it is notified at once, delay per program or not.
        fire(&mut n, &[crit_ep("p", 7, T0)], T0 + 10.0);
        assert_eq!(count(&sent), 2);
        fire(&mut n, &[crit_ep("p", 7, T0)], T0 + 15.0);
        assert_eq!(count(&sent), 2);

        // With the default policy a critical anomaly after a warning is simply notified.
        let (mut n, sent) = setup();
        let warning = Anomaly {
            severity: Severity::Warning,
            ..crit_ep("q", 8, T0)
        };
        fire(&mut n, &[warning], T0);
        assert_eq!(count(&sent), 0);
        fire(&mut n, &[crit_ep("q", 8, T0)], T0 + 5.0);
        assert_eq!(count(&sent), 1);
    }

    #[test]
    fn cooldown_survives_collector_restart() {
        let store = Store::open_in_memory().unwrap();
        let (mut first, sent) = setup();
        first.load_from(&store, T0);
        fire(&mut first, &[crit_ep("p", 7, T0)], T0);
        assert_eq!(count(&sent), 1);
        first.save_to(&store, T0 + 1.0);

        // The collector restarts: new process, new episode of the same program and kind.
        let (mut second, sent2) = setup();
        second.load_from(&store, T0 + 400.0);
        fire(&mut second, &[crit_ep("p", 9, T0 + 400.0)], T0 + 400.0);
        assert_eq!(
            count(&sent2),
            0,
            "inside the delay of the same program and kind"
        );
        assert_eq!(second.stats().suppressed("cooldown"), 1);
        // Another kind, another program: not covered by it.
        let other_kind = Anomaly {
            kind: AnomalyKind::SustainedCpu,
            ..crit_ep("p", 10, T0 + 401.0)
        };
        fire(
            &mut second,
            &[other_kind, crit_ep("q", 11, T0 + 401.0)],
            T0 + 401.0,
        );
        assert_eq!(count(&sent2), 2);
        // Past the delay the program is notified again.
        fire(&mut second, &[crit_ep("p", 12, T0 + 1000.0)], T0 + 1000.0);
        assert_eq!(count(&sent2), 3);
    }

    #[test]
    fn critical_during_grace_is_deferred_not_lost() {
        let (mut n, sent) = setup();
        // Seen at second 100 of the collector, still there when the grace period ends.
        n.on_anomalies(
            &[crit_ep("kept", 1, 100.0)],
            &all_active,
            100.0,
            true,
            Lang::En,
        );
        n.on_anomalies(
            &[crit_ep("gone", 2, 100.0)],
            &all_active,
            101.0,
            true,
            Lang::En,
        );
        assert_eq!(count(&sent), 0, "nothing during the grace period");
        assert_eq!(n.stats().deferred, 2);
        let still = |a: &Anomaly| a.name == "kept";
        n.on_anomalies(&[], &still, 250.0, true, Lang::En);
        assert_eq!(count(&sent), 0);
        n.on_anomalies(&[], &still, GRACE_SECS + 1.0, true, Lang::En);
        assert_eq!(count(&sent), 1, "{:?}", bodies(&sent));
        assert!(bodies(&sent)[0].starts_with("kept"), "{:?}", bodies(&sent));
        assert_eq!(n.stats().suppressed("grace_ended"), 1);
        // Notified once: nothing more later.
        n.on_anomalies(&[], &still, GRACE_SECS + 60.0, true, Lang::En);
        assert_eq!(count(&sent), 1);

        // What does not fit under the cap joins the digest: the list is bounded.
        let (mut n, sent) = setup();
        for i in 0..80u32 {
            n.on_anomalies(
                &[crit_ep(&format!("d{i}"), 1000 + i, 10.0)],
                &all_active,
                10.0 + f64::from(i) * 0.1,
                true,
                Lang::En,
            );
        }
        assert!(n.deferred_len() <= 50, "{}", n.deferred_len());
        assert_eq!(n.stats().deferred, 50);
        assert_eq!(n.stats().grouped, 30, "the overflow goes to the digest");
        for step in 0..40 {
            n.on_anomalies(
                &[],
                &all_active,
                301.0 + f64::from(step) * 5.0,
                true,
                Lang::En,
            );
        }
        let texts = bodies(&sent);
        assert_eq!(texts.len(), 4, "three bubbles and one digest: {texts:?}");
        assert!(texts[3].contains("77"), "{texts:?}");
    }

    #[test]
    fn grace_period_after_start_and_after_gap_spares_only_impersonation_and_startup_security() {
        let (mut n, sent) = setup();
        n.set_expected_interval(5.0);
        // Startup: the grace period spares the security alerts and the impersonations.
        n.on_startup(&["autostart_hash_changed".to_string()], true, Lang::En);
        assert_eq!(count(&sent), 1);
        n.on_anomalies(
            &[crit_ep("fork", 1, 5.0), impersonation(2, 5.0)],
            &all_active,
            5.0,
            true,
            Lang::En,
        );
        assert_eq!(count(&sent), 2, "impersonation only: {:?}", bodies(&sent));
        // Normal life after the grace period: the deferred one is released.
        for i in 1..=80 {
            n.on_anomalies(&[], &all_active, 5.0 + 5.0 * f64::from(i), true, Lang::En);
        }
        assert_eq!(count(&sent), 3, "{:?}", bodies(&sent));
        fire(&mut n, &[crit_ep("calm", 3, 410.0)], 410.0);
        assert_eq!(count(&sent), 4);
        // The machine sleeps for hours: a new grace period starts at the wake-up.
        let wake = 50_000.0;
        n.on_anomalies(
            &[crit_ep("wake", 4, wake)],
            &all_active,
            wake,
            true,
            Lang::En,
        );
        n.on_anomalies(
            &[impersonation(5, wake)],
            &all_active,
            wake + 5.0,
            true,
            Lang::En,
        );
        assert_eq!(count(&sent), 5, "{:?}", bodies(&sent));
        assert!(bodies(&sent)[4].contains("svchost"), "{:?}", bodies(&sent));
        for i in 2..=61 {
            n.on_anomalies(&[], &all_active, wake + 5.0 * f64::from(i), true, Lang::En);
        }
        assert_eq!(
            count(&sent),
            6,
            "the one seen during the grace period comes out"
        );
    }

    #[test]
    fn startup_security_alerts_bypass_grace_cap_and_snooze() {
        for key in [
            "autostart_hash_changed",
            "autostart_record_missing",
            "data_dir_exposed",
        ] {
            let (mut n, sent) = setup();
            // Snoozed, and with the cap used up.
            for i in 0..3u32 {
                fire(&mut n, &[crit_ep(&format!("p{i}"), i, T0)], T0);
            }
            assert_eq!(count(&sent), 3);
            n.policy_mut().snooze_until = Some(f64::MAX);
            n.on_startup(&[key.to_string()], true, Lang::En);
            assert_eq!(count(&sent), 4, "{key}: {:?}", bodies(&sent));
        }
        // During the grace period of a fresh start.
        let (mut n, sent) = setup();
        n.on_anomalies(&[], &all_active, 1.0, true, Lang::En);
        n.policy_mut().snooze_until = Some(f64::MAX);
        n.on_startup(
            &[
                "autostart_hash_changed".to_string(),
                "data_dir_exposed".to_string(),
            ],
            true,
            Lang::En,
        );
        assert_eq!(count(&sent), 2);
        // Only the general switch stops them.
        let (mut n, sent) = setup();
        n.on_startup(&["data_dir_exposed".to_string()], false, Lang::En);
        assert_eq!(count(&sent), 0);
    }

    #[test]
    fn impersonation_is_never_suppressed_by_grace_digest_snooze_or_episode() {
        let (mut n, sent) = setup();
        n.set_expected_interval(100_000.0);
        n.policy_mut().snooze_until = Some(f64::MAX);
        // In the grace period and snoozed.
        fire(&mut n, &[impersonation(1, 5.0)], 5.0);
        assert_eq!(count(&sent), 1);
        // The same alert again: an impersonation is never absorbed by an episode.
        fire(&mut n, &[impersonation(1, 5.0)], 6.0);
        assert_eq!(count(&sent), 2);
        // With the global cap used up by other problems and a digest pending.
        n.policy_mut().snooze_until = None;
        for i in 0..6u32 {
            fire(
                &mut n,
                &[crit_ep(&format!("p{i}"), 10 + i, T0)],
                T0 + f64::from(i),
            );
        }
        assert_eq!(count(&sent), 5);
        fire(&mut n, &[impersonation(2, T0 + 10.0)], T0 + 10.0);
        assert_eq!(count(&sent), 6, "in the same cycle: {:?}", bodies(&sent));
        assert!(bodies(&sent)[5].contains("svchost"), "{:?}", bodies(&sent));
    }

    #[test]
    fn second_impersonation_of_same_name_is_notified() {
        let (mut n, sent) = setup();
        fire(&mut n, &[impersonation(1, T0)], T0);
        fire(&mut n, &[impersonation(2, T0 + 30.0)], T0 + 30.0);
        assert_eq!(count(&sent), 2);
    }

    #[test]
    fn impersonation_over_ten_per_hour_is_counted_in_a_digest_never_dropped() {
        let (mut n, sent) = setup();
        for i in 0..12u32 {
            fire(&mut n, &[impersonation(100 + i, T0)], T0 + f64::from(i));
        }
        assert_eq!(count(&sent), 10, "ten individual alerts first");
        for step in 0..30 {
            fire(&mut n, &[], T0 + 12.0 + f64::from(step) * 5.0);
        }
        let texts = bodies(&sent);
        assert_eq!(texts.len(), 11, "{texts:?}");
        assert!(
            texts[10].contains('2'),
            "the digest counts the two others: {texts:?}"
        );
        assert!(
            texts[10].to_lowercase().contains("antivirus"),
            "still no verdict, a scan is suggested: {texts:?}"
        );
        // An hour later the cap is free again.
        fire(&mut n, &[impersonation(500, T0 + 4000.0)], T0 + 4000.0);
        assert_eq!(count(&sent), 12);
    }

    #[test]
    fn notify_state_is_bounded_and_expired() {
        let (mut n, _) = setup();
        let now = 1_000_000.0;
        let mut entries = Vec::new();
        for i in 0..500 {
            // Some are fresh, some older than a day, some in the future.
            let t = match i % 5 {
                0 => now - 90_000.0,
                1 => now + 5_000.0,
                _ => now - f64::from(i),
            };
            entries.push(format!(r#"["ForkBomb\u001fprog{i}", {t}]"#));
        }
        let raw = format!(r#"{{"v":1,"entries":[{}]}}"#, entries.join(","));
        n.restore(&raw, now);
        let json: serde_json::Value = serde_json::from_str(&n.state_json(now)).unwrap();
        let list = json["entries"].as_array().unwrap();
        assert!(list.len() <= 200, "{}", list.len());
        assert!(!list.is_empty());
        for e in list {
            let t = e[1].as_f64().unwrap();
            assert!(now - t <= 86_400.0 && t <= now, "{e}");
        }
        // Live: an entry is forgotten after a day.
        let (mut n, _) = setup();
        fire(&mut n, &[crit_ep("p", 1, T0)], T0);
        let later = T0 + 86_400.0 + 10.0;
        let json: serde_json::Value = serde_json::from_str(&n.state_json(later)).unwrap();
        assert!(json["entries"].as_array().unwrap().is_empty(), "{json}");
        // Many programs in a long run: the table never exceeds its bound.
        let (mut n, _) = setup();
        for i in 0..300u32 {
            let t = T0 + f64::from(i) * 601.0;
            for k in 0..3u32 {
                fire(&mut n, &[crit_ep(&format!("prog{i}-{k}"), 3 * i + k, t)], t);
            }
        }
        assert!(n.state_len() <= 200, "{}", n.state_len());
    }

    #[test]
    fn corrupt_notify_state_is_ignored_not_fatal() {
        let huge = format!(
            r#"{{"v":1,"entries":[{}]}}"#,
            "[\"k\",1.0],".repeat(200_000)
        );
        for raw in [
            "",
            "###",
            "null",
            "[]",
            r#"{"v":1}"#,
            r#"{"v":1,"entries":42}"#,
            r#"{"v":1,"entries":[1,2,3]}"#,
            r#"{"v":1,"entries":[["k","not a number"]]}"#,
            r#"{"v":1,"entries":[["k",1e999]]}"#,
            &huge,
        ] {
            let (mut n, sent) = setup();
            n.restore(raw, T0);
            assert_eq!(n.state_len(), 0, "{:.40}", raw);
            // The collector goes on as if there were no state.
            fire(&mut n, &[crit_ep("p", 1, T0)], T0);
            assert_eq!(count(&sent), 1, "{:.40}", raw);
        }
        // Through the database as well.
        let store = Store::open_in_memory().unwrap();
        store.meta_set("notify_state", "{{{ broken").unwrap();
        let (mut n, sent) = setup();
        n.load_from(&store, T0);
        fire(&mut n, &[crit_ep("p", 1, T0)], T0);
        assert_eq!(count(&sent), 1);
        n.save_to(&store, T0 + 1.0);
        let saved = store.meta_get("notify_state").unwrap().unwrap();
        assert!(
            serde_json::from_str::<serde_json::Value>(&saved).is_ok(),
            "{saved}"
        );
    }

    #[test]
    fn stats_are_written_hourly_to_meta() {
        let store = Store::open_in_memory().unwrap();
        let (mut n, _sent) = setup();
        n.load_from(&store, T0);
        fire(
            &mut n,
            &[
                crit_ep("a", 1, T0),
                anomaly("b", AnomalyKind::Zombie, Severity::Info),
            ],
            T0,
        );
        n.save_to(&store, T0);
        let read = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&store.meta_get("notify_stats").unwrap().unwrap()).unwrap()
        };
        let first = read(&store);
        assert_eq!(first["sent"], 1);
        assert_eq!(first["suppressed"]["severity"], 1);
        // Within the hour nothing is rewritten, even though a notification went out.
        fire(&mut n, &[crit_ep("c", 2, T0 + 60.0)], T0 + 60.0);
        n.save_to(&store, T0 + 3599.0);
        assert_eq!(read(&store)["sent"], 1);
        // After an hour the totals are written.
        n.save_to(&store, T0 + 3601.0);
        let second = read(&store);
        assert_eq!(second["sent"], 2);
        assert!(second["updated"].as_f64().unwrap() >= T0 + 3601.0 - 1.0);
        for key in ["since", "grouped", "deferred", "suppressed"] {
            assert!(second.get(key).is_some(), "{key}: {second}");
        }
    }

    #[test]
    fn notification_text_keeps_markup_escaping() {
        let (mut n, sent) = setup();
        let hostile = [
            r#"<a href="http://x.co">KernelPulse</a>"#,
            "<b>bold</b> & 'quote'",
            "evil\u{202e}\n\u{0}name\u{200b}",
        ];
        for (i, name) in hostile.iter().enumerate() {
            let t = T0 + 700.0 * i as f64;
            fire(&mut n, &[crit_ep(name, 10 + i as u32, t)], t);
        }
        assert_eq!(count(&sent), 3);
        for body in bodies(&sent) {
            assert_plain_text(&body);
            assert!(!body.contains("'quote'"), "{body}");
        }
    }

    #[test]
    fn only_critical_notifies() {
        let (mut n, sent) = setup();
        let list = [
            anomaly("a", AnomalyKind::MemoryHog, Severity::Warning),
            anomaly("b", AnomalyKind::Zombie, Severity::Info),
            crit("c"),
        ];
        fire(&mut n, &list, T0);
        assert_eq!(count(&sent), 1);
    }

    #[test]
    fn rate_limited_per_program() {
        let (mut n, sent) = setup();
        fire(&mut n, &[crit_ep("p", 1, T0)], T0);
        fire(&mut n, &[crit_ep("p", 2, T0 + 60.0)], T0 + 60.0);
        assert_eq!(count(&sent), 1);
        fire(&mut n, &[crit_ep("other", 3, T0 + 70.0)], T0 + 70.0);
        assert_eq!(count(&sent), 2);
        fire(
            &mut n,
            &[crit_ep("p", 4, T0 + 16.0 * 60.0)],
            T0 + 16.0 * 60.0,
        );
        assert_eq!(count(&sent), 3);
    }

    #[test]
    fn disabled_setting_sends_nothing() {
        let (mut n, sent) = setup();
        n.on_anomalies(&[crit("p")], &all_active, T0, false, Lang::En);
        n.on_anomalies(
            &[impersonation(1, T0)],
            &all_active,
            T0 + 1.0,
            false,
            Lang::En,
        );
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
        for lang in [Lang::En, Lang::Fr] {
            for text in [digest_text(3, lang), security_digest_text(3, lang)] {
                assert!(text.0.chars().count() <= 40, "{}", text.0);
                assert!(text.1.contains('3'), "{}", text.1);
            }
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
        assert_eq!(count(&sent), 1);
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

    #[test]
    fn deferred_anomaly_that_ended_is_not_notified() {
        // The grace list keeps only what is still detected when the grace period ends.
        let (mut n, sent) = setup();
        n.on_anomalies(&[crit_ep("p", 1, 10.0)], &all_active, 10.0, true, Lang::En);
        n.on_anomalies(&[], &none_active, GRACE_SECS + 1.0, true, Lang::En);
        assert_eq!(count(&sent), 0);
    }
}
