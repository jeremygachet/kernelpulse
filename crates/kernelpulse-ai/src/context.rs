//! Builds the context dossier sent to the model.

use std::fmt::Write as _;

use kernelpulse_core::analyzer::Anomaly;
use kernelpulse_core::analyzer::{AnomalyKind, Severity};
use kernelpulse_core::history::ProcSeries;
use kernelpulse_core::history::store::StoredAnomaly;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{
    ProcInfo, ProcState, SystemStats, fmt_bytes, fmt_duration, fmt_rate,
};

// The dossier is still written in French until T16 rewrites it: these helpers keep its output
// as it was while the core formatters take a language.
fn fmt_bytes_fr(b: u64) -> String {
    fmt_bytes(b, Lang::Fr)
}

fn fmt_rate_fr(bps: f64) -> String {
    fmt_rate(bps, Lang::Fr)
}

fn fmt_duration_fr(secs: u64) -> String {
    fmt_duration(secs, Lang::Fr)
}

fn state_label_fr(state: ProcState) -> &'static str {
    match state {
        ProcState::Running => "En cours",
        ProcState::Sleeping => "En attente",
        ProcState::DiskSleep => "Bloqué (I/O)",
        ProcState::Stopped => "Arrêté",
        ProcState::Zombie => "Zombie",
        ProcState::Idle => "Inactif",
        ProcState::Other => "Autre",
    }
}

fn severity_label_fr(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "Info",
        Severity::Warning => "Attention",
        Severity::Critical => "Critique",
    }
}

fn kind_label_fr(kind: AnomalyKind) -> &'static str {
    match kind {
        AnomalyKind::SustainedCpu => "CPU soutenu",
        AnomalyKind::MemoryHog => "Mémoire excessive",
        AnomalyKind::MemoryLeak => "Fuite mémoire probable",
        AnomalyKind::Zombie => "Zombie",
        AnomalyKind::StuckIo => "Bloqué en I/O",
        AnomalyKind::IoStorm => "Tempête d'I/O disque",
        AnomalyKind::CrashLoop => "Boucle de crash / redémarrage",
        AnomalyKind::ForkBomb => "Explosion de processus enfants",
        AnomalyKind::Impersonation => "Usurpation d'identité probable",
        AnomalyKind::NewApplication => "Nouvelle application",
    }
}

/// Stored anomalies hold label keys; legacy rows may hold plain text, shown as is.
fn stored_severity_fr(stored: &str) -> &str {
    [Severity::Info, Severity::Warning, Severity::Critical]
        .into_iter()
        .find(|s| s.label_key() == stored)
        .map_or(stored, |s| severity_label_fr(s))
}

fn stored_kind_fr(stored: &str) -> &str {
    AnomalyKind::ALL
        .iter()
        .find(|k| k.label_key() == stored)
        .map_or(stored, |k| kind_label_fr(*k))
}

use crate::redact::{redact_args, redact_home};

pub struct ContextInput<'a> {
    pub proc_: &'a ProcInfo,
    pub parent: Option<&'a ProcInfo>,
    pub children: Vec<&'a ProcInfo>,
    pub system: &'a SystemStats,
    pub series: Option<&'a ProcSeries>,
    pub active_anomalies: Vec<&'a Anomaly>,
    pub past_anomalies: Vec<StoredAnomaly>,
    /// Number of starts of the program over the last 24 h (persistent history).
    pub starts_24h: Option<i64>,
    pub user_question: String,
}

fn safe_path(p: &str) -> String {
    redact_home(p)
}

fn line_for(p: &ProcInfo) -> String {
    let cmd = redact_args(&p.cmd)
        .into_iter()
        .map(|a| safe_path(&a))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "PID {} « {} » — CPU {:.1} %, mémoire {} — {}",
        p.pid,
        p.name,
        p.cpu,
        fmt_bytes_fr(p.mem),
        if cmd.is_empty() {
            "(commande inconnue)".into()
        } else {
            cmd
        }
    )
}

pub fn build(i: &ContextInput) -> String {
    let p = i.proc_;
    let s = i.system;
    let mut o = String::new();

    let _ = writeln!(o, "# Dossier du processus {} (PID {})\n", p.name, p.pid);
    if !i.user_question.trim().is_empty() {
        let _ = writeln!(
            o,
            "## Question de l'utilisateur\n{}\n",
            i.user_question.trim()
        );
    }

    let _ = writeln!(o, "## Système");
    let _ = writeln!(
        o,
        "- OS : {}",
        if s.os_name.is_empty() {
            std::env::consts::OS
        } else {
            &s.os_name
        }
    );
    let _ = writeln!(o, "- Cœurs logiques : {}", s.per_core.len());
    let _ = writeln!(o, "- CPU global : {:.1} %", s.cpu_total);
    let _ = writeln!(
        o,
        "- Mémoire : {} / {}",
        fmt_bytes_fr(s.mem_used),
        fmt_bytes_fr(s.mem_total)
    );
    let _ = writeln!(
        o,
        "- Swap : {} / {}",
        fmt_bytes_fr(s.swap_used),
        fmt_bytes_fr(s.swap_total)
    );
    let _ = writeln!(
        o,
        "- Charge : {:.2} {:.2} {:.2}",
        s.load[0], s.load[1], s.load[2]
    );
    let _ = writeln!(o, "- Uptime : {}\n", fmt_duration_fr(s.uptime));

    let _ = writeln!(o, "## Identité");
    let _ = writeln!(o, "- Nom : {}", p.name);
    let _ = writeln!(
        o,
        "- Exécutable : {}",
        p.exe
            .as_deref()
            .map(safe_path)
            .unwrap_or_else(|| "inconnu".into())
    );
    let cmd = redact_args(&p.cmd)
        .into_iter()
        .map(|a| safe_path(&a))
        .collect::<Vec<_>>()
        .join(" ");
    let _ = writeln!(
        o,
        "- Ligne de commande (secrets masqués) : {}",
        if cmd.is_empty() { "inconnue" } else { &cmd }
    );
    let user = match p.user.as_deref() {
        Some("root") | Some("SYSTEM") => p.user.clone().unwrap_or_default(),
        Some(_) => "utilisateur standard".into(),
        None => "inconnu".into(),
    };
    let _ = writeln!(o, "- Compte : {user}");
    let _ = writeln!(
        o,
        "- État : {} ({})",
        state_label_fr(p.state),
        p.state.letter()
    );
    let _ = writeln!(o, "- Durée d'exécution : {}", fmt_duration_fr(p.run_time));
    if let Some(t) = p.threads {
        let _ = writeln!(o, "- Threads : {t}");
    }
    let _ = writeln!(o);

    let _ = writeln!(o, "## Ressources actuelles");
    let _ = writeln!(o, "- CPU : {:.1} % d'un cœur", p.cpu);
    let _ = writeln!(
        o,
        "- Mémoire résidente : {} ({:.1} % de la RAM), virtuelle : {}",
        fmt_bytes_fr(p.mem),
        if s.mem_total > 0 {
            p.mem as f64 * 100.0 / s.mem_total as f64
        } else {
            0.0
        },
        fmt_bytes_fr(p.vmem)
    );
    let _ = writeln!(
        o,
        "- Disque : lecture {}, écriture {}\n",
        fmt_rate_fr(p.read_bps),
        fmt_rate_fr(p.write_bps)
    );

    if let Some(series) = i.series
        && let (Some(first), Some(last)) = (series.samples.front(), series.samples.back())
    {
        let span = last.ts - first.ts;
        let _ = writeln!(
            o,
            "## Historique récent ({:.0} min, {} échantillons)",
            span / 60.0,
            series.samples.len()
        );
        let _ = writeln!(
            o,
            "- CPU moyen {:.1} %, max {:.1} %",
            series.avg_cpu(),
            series.max_cpu()
        );
        let _ = writeln!(
            o,
            "- Mémoire : début {}, fin {}, max {}",
            fmt_bytes_fr(first.mem),
            fmt_bytes_fr(last.mem),
            fmt_bytes_fr(series.max_mem())
        );
        // Curve summarized in ~12 points to give the trend without drowning the model.
        let step = (series.samples.len() / 12).max(1);
        let pts: Vec<String> = series
            .samples
            .iter()
            .step_by(step)
            .map(|x| {
                format!(
                    "t+{:.0}s: {:.0}% / {}",
                    x.ts - first.ts,
                    x.cpu,
                    fmt_bytes_fr(x.mem)
                )
            })
            .collect();
        let _ = writeln!(o, "- Tendance (CPU / mémoire) : {}\n", pts.join(" ; "));
    }
    if let Some(n) = i.starts_24h {
        let _ = writeln!(o, "- Démarrages de ce programme sur 24 h : {n}\n");
    }

    let _ = writeln!(o, "## Arborescence");
    match i.parent {
        Some(pp) => {
            let _ = writeln!(o, "- Parent : {}", line_for(pp));
        }
        None => {
            let _ = writeln!(o, "- Parent : aucun ou inaccessible (PPID {:?})", p.ppid);
        }
    }
    let _ = writeln!(o, "- Enfants directs : {}", i.children.len());
    for c in i.children.iter().take(15) {
        let _ = writeln!(o, "  - {}", line_for(c));
    }
    let _ = writeln!(o);

    let _ = writeln!(o, "## Anomalies détectées (heuristiques)");
    if i.active_anomalies.is_empty() && i.past_anomalies.is_empty() {
        let _ = writeln!(o, "- Aucune");
    }
    for a in &i.active_anomalies {
        let _ = writeln!(
            o,
            "- [actif] {} — {} : {}",
            severity_label_fr(a.severity),
            kind_label_fr(a.kind),
            a.message
        );
    }
    for a in i.past_anomalies.iter().take(10) {
        let when = chrono::DateTime::from_timestamp(a.ts as i64, 0)
            .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        let _ = writeln!(
            o,
            "- [passé {when}] {} — {} : {}",
            stored_severity_fr(&a.severity),
            stored_kind_fr(&a.kind),
            a.message
        );
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernelpulse_core::model::ProcState;

    #[test]
    fn context_contains_no_secret() {
        let p = ProcInfo {
            pid: 7,
            ppid: Some(1),
            name: "worker".into(),
            exe: Some("/home/alice/bin/worker".into()),
            cmd: vec![
                "/home/alice/bin/worker".into(),
                "--token".into(),
                "s3cr3t".into(),
            ],
            user: Some("alice".into()),
            state: ProcState::Running,
            cpu: 12.0,
            mem: 1024,
            vmem: 2048,
            threads: Some(4),
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: 0,
            run_time: 100,
            nice: None,
        };
        let sys = SystemStats::default();
        let ctx = build(&ContextInput {
            proc_: &p,
            parent: None,
            children: vec![],
            system: &sys,
            series: None,
            active_anomalies: vec![],
            past_anomalies: vec![],
            starts_24h: None,
            user_question: String::new(),
        });
        assert!(!ctx.contains("s3cr3t"));
        assert!(!ctx.contains("alice"));
        assert!(ctx.contains("worker"));
    }

    #[test]
    fn past_anomalies_print_readable_labels_not_keys() {
        let p = ProcInfo {
            pid: 7,
            ppid: Some(1),
            name: "worker".into(),
            exe: None,
            cmd: vec![],
            user: None,
            state: ProcState::Running,
            cpu: 1.0,
            mem: 1024,
            vmem: 2048,
            threads: None,
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: 0,
            run_time: 100,
            nice: None,
        };
        let sys = SystemStats::default();
        let past = |kind: &str, severity: &str| StoredAnomaly {
            ts: 0.0,
            pid: 7,
            name: "worker".into(),
            kind: kind.into(),
            severity: severity.into(),
            message: "m".into(),
        };
        let ctx = build(&ContextInput {
            proc_: &p,
            parent: None,
            children: vec![],
            system: &sys,
            series: None,
            active_anomalies: vec![],
            past_anomalies: vec![
                past(
                    AnomalyKind::MemoryHog.label_key(),
                    Severity::Warning.label_key(),
                ),
                past("Legacy kind", "Legacy severity"),
            ],
            starts_24h: None,
            user_question: String::new(),
        });
        assert!(!ctx.contains("problems."), "{ctx}");
        let expected = format!(
            "{} — {} : m",
            severity_label_fr(Severity::Warning),
            kind_label_fr(AnomalyKind::MemoryHog)
        );
        assert!(ctx.contains(&expected), "{ctx}");
        assert!(ctx.contains("Legacy severity — Legacy kind : m"), "{ctx}");
    }
}
