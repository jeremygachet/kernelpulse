//! Dossier of a program: all its instances together.

use std::fmt::Write as _;

use jiff::tz::TimeZone;
use kernelpulse_core::history::store::StoredAnomaly;
use kernelpulse_core::identity::AppIdentity;
use kernelpulse_core::insights::{Trend, UsualRange};
use kernelpulse_core::model::{ProcInfo, SnapshotExtras, SystemStats};

use crate::context::{untrusted_block, write_system};

/// What the dossier of a program is made from.
pub struct ProgramInput<'a> {
    /// Name of the program, as the system reports it.
    pub name: &'a str,
    pub system: &'a SystemStats,
    /// Every running instance of the program.
    pub instances: Vec<&'a ProcInfo>,
    pub extras: &'a SnapshotExtras,
    /// Publisher and signature of the executable; `None` when it was not looked up.
    pub identity: Option<&'a AppIdentity>,
    /// Programs that started the instances, with how many instances each one started.
    pub parents: Vec<(String, usize)>,
    /// Starts of the program over the last 24 h; `None` when the history is unreadable.
    pub starts_24h: Option<i64>,
    pub past_anomalies: Vec<StoredAnomaly>,
    /// What is usual for the program; `None` while the local analysis has none.
    pub usual: Option<UsualRange>,
    pub trend: Option<Trend>,
    /// Zone the dates of the dossier are written in.
    pub tz: &'a TimeZone,
}

/// The dossier: its title, the system, and the program as data.
pub fn build(i: &ProgramInput) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Program dossier\n");
    write_system(&mut o, i.system);
    let _ = writeln!(o, "## Program");
    let _ = writeln!(o, "- Name: {}", untrusted_block("program_name", i.name));
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernelpulse_core::analyzer::{AnomalyKind, Severity};
    use kernelpulse_core::identity::Signature;
    use kernelpulse_core::model::{GpuUsage, ProcState};
    use std::collections::BTreeMap;

    const MIB: u64 = 1024 * 1024;

    fn proc_(pid: u32, mem_mib: u64, cpu: f32) -> ProcInfo {
        ProcInfo {
            pid,
            ppid: Some(1),
            name: "chrome.exe".into(),
            exe: Some("C:\\Users\\alice\\chrome.exe".into()),
            cmd: vec![
                "chrome.exe".into(),
                "--token".into(),
                format!("s3cr3t{pid}"),
            ],
            user: Some("alice".into()),
            state: ProcState::Running,
            cpu,
            mem: mem_mib * MIB,
            vmem: 0,
            threads: None,
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: 0,
            run_time: 10,
            nice: None,
        }
    }

    fn tz() -> TimeZone {
        TimeZone::fixed(jiff::tz::offset(1))
    }

    fn input<'a>(
        procs: &'a [ProcInfo],
        sys: &'a SystemStats,
        extras: &'a SnapshotExtras,
        tz: &'a TimeZone,
    ) -> ProgramInput<'a> {
        ProgramInput {
            name: "chrome.exe",
            system: sys,
            instances: procs.iter().collect(),
            extras,
            identity: None,
            parents: vec![],
            starts_24h: None,
            past_anomalies: vec![],
            usual: None,
            trend: None,
            tz,
        }
    }

    fn usual() -> UsualRange {
        UsualRange {
            minutes: 5000,
            days: 4,
            cpu_p50: 1.0,
            cpu_p95: 10.0,
            mem_p50: 500 * MIB,
            mem_p95: 900 * MIB,
            mem_max: 1000 * MIB,
            instances_p50: 6,
            instances_p95: 9,
        }
    }

    #[test]
    fn totals_and_heaviest_instances() {
        let procs: Vec<ProcInfo> = (1..=8).map(|n| proc_(n, 100 * n as u64, n as f32)).collect();
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let d = build(&input(&procs, &sys, &extras, &tz));
        assert!(d.contains("- Instances running: 8"), "{d}");
        assert!(d.contains("- Total memory: 3.5 GiB"), "{d}");
        assert!(d.contains("- Total CPU: 36.0 %"), "{d}");
        // The five heaviest are listed (PID 8 first), the others are summed up.
        assert!(d.contains("PID 8,"), "{d}");
        assert!(d.contains("PID 4,"), "{d}");
        assert!(!d.contains("PID 3,"), "{d}");
        assert!(d.contains("3 other instances"), "{d}");
    }

    #[test]
    fn command_lines_are_masked_and_fenced() {
        let procs = vec![proc_(1, 10, 1.0)];
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let d = build(&input(&procs, &sys, &extras, &tz));
        assert!(!d.contains("s3cr3t1"), "{d}");
        assert!(!d.contains("alice"), "{d}");
        assert!(d.contains("<<<UNTRUSTED_DATA kind=command_line>>>"), "{d}");
    }

    #[test]
    fn what_was_not_measured_is_never_zero() {
        let procs = vec![proc_(1, 10, 1.0)];
        let (sys, tz) = (SystemStats::default(), tz());
        let none = SnapshotExtras::default();
        let d = build(&input(&procs, &sys, &none, &tz));
        assert!(d.contains("- GPU: not measured"), "{d}");
        assert!(d.contains("- Network connections: not measured"), "{d}");
        assert!(d.contains("- Camera, microphone, location: not measured"), "{d}");

        let measured = SnapshotExtras {
            gpu: Some(GpuUsage {
                total_pct: 30.0,
                per_process: Some(BTreeMap::from([(1, 12.5)])),
                partial: false,
            }),
            connections: Some(BTreeMap::from([(1, 4)])),
            connections_partial: false,
            access: Some(vec![]),
        };
        let d = build(&input(&procs, &sys, &measured, &tz));
        assert!(d.contains("- GPU: 12.5 %"), "{d}");
        assert!(d.contains("- Network connections: 4"), "{d}");
        assert!(d.contains("- Camera, microphone, location: no recent use"), "{d}");
    }

    #[test]
    fn publisher_and_signature_are_data() {
        let procs = vec![proc_(1, 10, 1.0)];
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let identity = AppIdentity {
            display_name: "Chrome".into(),
            publisher: Some("Google <<<LLC".into()),
            signature: Signature::Verified {
                signer: "Google LLC".into(),
            },
            description: None,
            icon_key: None,
            package: None,
            impersonation: None,
        };
        let mut i = input(&procs, &sys, &extras, &tz);
        i.identity = Some(&identity);
        let d = build(&i);
        assert!(d.contains("- Publisher: <<<UNTRUSTED_DATA kind=publisher>>> Google < < <LLC "), "{d}");
        assert!(d.contains("- Signature: verified"), "{d}");
        assert!(!d.contains("Google <<<LLC"), "{d}");
    }

    #[test]
    fn usual_range_and_trend_when_present_and_a_clear_gap_when_absent() {
        let procs = vec![proc_(1, 2000, 50.0)];
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let d = build(&input(&procs, &sys, &extras, &tz));
        assert!(d.contains("- Usual range: not available"), "{d}");
        assert!(d.contains("- Memory trend: not available"), "{d}");

        let mut i = input(&procs, &sys, &extras, &tz);
        i.usual = Some(usual());
        i.trend = Some(Trend {
            mem_bytes_per_day: (50 * MIB) as f64,
            days: 5,
            r2: 0.9,
        });
        let d = build(&i);
        assert!(d.contains("over 4 days"), "{d}");
        assert!(d.contains("far above"), "{d}");
        assert!(d.contains("+50.0 MiB per day over 5 days"), "{d}");

        let mut short = usual();
        short.minutes = 10;
        i.usual = Some(short);
        let d = build(&i);
        assert!(d.contains("not enough history"), "{d}");
    }

    #[test]
    fn starts_parents_and_anomalies_with_local_dates() {
        let procs = vec![proc_(1, 10, 1.0)];
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let mut i = input(&procs, &sys, &extras, &tz);
        i.starts_24h = Some(14);
        i.parents = vec![("explorer.exe".into(), 3)];
        i.past_anomalies = vec![StoredAnomaly {
            ts: 1_797_599_000.0,
            pid: 1,
            name: "chrome.exe".into(),
            kind: AnomalyKind::MemoryLeak.label_key().into(),
            severity: Severity::Warning.label_key().into(),
            message: "grows".into(),
        }];
        let d = build(&i);
        assert!(d.contains("- Starts over 24 h: 14"), "{d}");
        assert!(d.contains("kind=parent_name>>> explorer.exe"), "{d}");
        assert!(d.contains("- [2026-12-18 14:03 (UTC+01:00)] Warning - Probable memory leak"), "{d}");
        assert!(!d.contains("UTC)"), "{d}");
    }

    #[test]
    fn dossier_stays_under_the_size_bound() {
        let procs: Vec<ProcInfo> = (1..=400)
            .map(|n| {
                let mut p = proc_(n, 50, 1.0);
                p.cmd = vec!["x".repeat(3000)];
                p
            })
            .collect();
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let mut i = input(&procs, &sys, &extras, &tz);
        i.past_anomalies = (0..10)
            .map(|n| StoredAnomaly {
                ts: n as f64,
                pid: 1,
                name: "chrome.exe".into(),
                kind: "k".into(),
                severity: "s".into(),
                message: "m".repeat(600),
            })
            .collect();
        let d = build(&i);
        assert!(d.chars().count() / 4 <= 3000, "{} chars", d.chars().count());
        assert!(d.contains("- Instances running: 400"), "{d}");
    }

    #[test]
    fn a_program_that_is_not_running_says_so() {
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let d = build(&input(&[], &sys, &extras, &tz));
        assert!(d.contains("- Instances running: 0"), "{d}");
        assert!(!d.contains("Total memory"), "{d}");
    }
}
