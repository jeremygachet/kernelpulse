//! Dossier of a program: all its instances together.

use std::fmt::Write as _;

use jiff::tz::TimeZone;
use kernelpulse_core::access::access_of;
use kernelpulse_core::history::store::StoredAnomaly;
use kernelpulse_core::identity::{AppIdentity, Signature};
use kernelpulse_core::insights::{Deviation, MIN_RELIABLE_MINUTES, Trend, UsualRange, compare};
use kernelpulse_core::model::{AccessKind, ProcInfo, SnapshotExtras, SystemStats};

use crate::context::{
    command_line_block, fmt_bytes_en, one_row_per_alert, private_block, stored_kind_en,
    stored_severity_en, system_measured, when_local, write_system,
};

/// What the dossier of a program is made from.
pub struct ProgramInput<'a> {
    /// Name of the program, as the system reports it.
    pub name: &'a str,
    pub system: &'a SystemStats,
    /// Every running instance of the program.
    pub instances: Vec<&'a ProcInfo>,
    pub extras: &'a SnapshotExtras,
    /// Publisher and signature of each distinct file the instances run from (see
    /// [`distinct_exes`]), in the same order; empty when they were not looked up.
    pub identities: Vec<&'a AppIdentity>,
    /// Programs that started the instances, with how many instances each one started.
    pub parents: Vec<(String, usize)>,
    /// Starts of the program over the last 24 h; `None` when the history is unreadable.
    pub starts_24h: Option<i64>,
    pub past_anomalies: Vec<StoredAnomaly>,
    /// What is usual for the program; `None` while the local analysis has none.
    pub usual: Option<UsualRange>,
    pub trend: Option<Trend>,
    /// The local analysis is switched off: the dossier says so, instead of "not available".
    pub analysis_off: bool,
    /// Zone the dates of the dossier are written in.
    pub tz: &'a TimeZone,
    /// Words that name the user and this computer ([`crate::context::private_words`]): replaced
    /// wherever they appear in a value copied from the computer.
    pub private_words: Vec<String>,
}

/// Files of a program whose identity is looked up for its dossier (each is a signature check).
pub const IDENTIFIED_FILES: usize = 3;

/// Longest dossier, in characters: about 3 000 tokens at four characters each.
const MAX_CHARS: usize = 12_000;
/// Instances listed one by one, the heaviest first.
const LISTED_INSTANCES: usize = 5;
/// Past anomalies listed.
const LISTED_ANOMALIES: usize = 10;
/// Parent programs listed, the one that started most instances first.
const LISTED_PARENTS: usize = 5;

/// How much of the dossier is written out; the levels are tried from the fullest down.
#[derive(Clone, Copy)]
struct Detail {
    instances: usize,
    command_lines: bool,
    anomalies: usize,
}

const LEVELS: [Detail; 4] = [
    Detail {
        instances: LISTED_INSTANCES,
        command_lines: true,
        anomalies: LISTED_ANOMALIES,
    },
    Detail {
        instances: LISTED_INSTANCES,
        command_lines: false,
        anomalies: LISTED_ANOMALIES,
    },
    Detail {
        instances: 0,
        command_lines: false,
        anomalies: 3,
    },
    Detail {
        instances: 0,
        command_lines: false,
        anomalies: 0,
    },
];

/// The distinct files the instances run from, sorted. Instances that run from several files are
/// not one program on disk: a look-alike must not borrow the identity of the genuine one.
pub fn distinct_exes<'a>(instances: &[&'a ProcInfo]) -> Vec<&'a str> {
    let mut exes: Vec<&str> = instances.iter().filter_map(|p| p.exe.as_deref()).collect();
    exes.sort_unstable();
    exes.dedup();
    exes
}

/// The programs that started the instances of a program (other than itself), with how many
/// instances each one started; the one that started most first.
pub fn parent_roles(instances: &[&ProcInfo], all: &[ProcInfo]) -> Vec<(String, usize)> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for parent in instances
        .iter()
        .filter_map(|p| p.ppid)
        .filter_map(|pp| all.iter().find(|x| x.pid == pp))
    {
        if instances.first().is_some_and(|f| f.name == parent.name) {
            continue;
        }
        match counts.iter_mut().find(|(n, _)| *n == parent.name) {
            Some((_, c)) => *c += 1,
            None => counts.push((parent.name.clone(), 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts
}

/// The dossier: its title, the system, and the program as data. Kept under about 3 000 tokens:
/// when the full text is longer, the instances are summed up instead of listed.
pub fn build(i: &ProgramInput) -> String {
    let mut text = String::new();
    for level in LEVELS {
        text = render(i, level);
        if text.chars().count() <= MAX_CHARS {
            break;
        }
    }
    text
}

fn render(i: &ProgramInput, detail: Detail) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Program dossier\n");
    write_system(&mut o, i.system);
    let words = &i.private_words;
    let _ = writeln!(o, "## Program");
    let _ = writeln!(
        o,
        "- Name: {}",
        private_block("program_name", i.name, words)
    );
    write_identities(&mut o, i);
    let no_sample = i.instances.is_empty() && !system_measured(i.system);
    if no_sample {
        // No process and no sample: the list is not empty, it is not there yet.
        let _ = writeln!(o, "- Instances running: not known");
    } else {
        let _ = writeln!(o, "- Instances running: {}", i.instances.len());
    }
    if !i.instances.is_empty() {
        write_instances(&mut o, i, detail);
        write_measures(&mut o, i);
    }
    let _ = writeln!(o);
    write_usual(&mut o, i);
    let _ = writeln!(o, "## Activity");
    match i.starts_24h {
        Some(n) => {
            let _ = writeln!(o, "- Starts over 24 h: {n}");
        }
        None => {
            let _ = writeln!(o, "- Starts over 24 h: not available");
        }
    }
    if no_sample {
        let _ = writeln!(o, "- Started by: not known\n");
    } else if i.parents.is_empty() {
        let _ = writeln!(o, "- Started by: no other program\n");
    } else {
        for (name, n) in i.parents.iter().take(LISTED_PARENTS) {
            let _ = writeln!(
                o,
                "- Started by: {} ({n} instance{})",
                private_block("parent_name", name, words),
                if *n == 1 { "" } else { "s" }
            );
        }
        let more = i.parents.len().saturating_sub(LISTED_PARENTS);
        if more > 0 {
            let _ = writeln!(o, "- and {more} more");
        }
        let _ = writeln!(o);
    }
    let _ = writeln!(o, "## Past anomalies (heuristics)");
    let past = one_row_per_alert(&i.past_anomalies);
    if past.is_empty() {
        let _ = writeln!(o, "- None");
    }
    for a in past.iter().take(detail.anomalies) {
        let _ = writeln!(
            o,
            "- [{}] {} - {}: {}",
            when_local(a.ts, i.tz),
            stored_severity_en(&a.severity),
            stored_kind_en(&a.kind),
            private_block("anomaly_message", &a.message, words)
        );
    }
    let hidden = past.len().saturating_sub(detail.anomalies);
    if hidden > 0 {
        let _ = writeln!(o, "- {hidden} more not listed");
    }
    o
}

/// Identity of the program: one block for one file, one per file (and a warning) for several.
fn write_identities(o: &mut String, i: &ProgramInput) {
    let files = distinct_exes(&i.instances).len();
    // Each file has its own block below; the warning is for the files that have none.
    if files > IDENTIFIED_FILES {
        let _ = writeln!(
            o,
            "- Warning: the instances run from {files} different files; only {} are identified below, none stands for the whole program",
            i.identities.len()
        );
    }
    for (n, id) in i.identities.iter().enumerate() {
        if files > 1 {
            let _ = writeln!(o, "- File {}:", n + 1);
        }
        write_identity(o, id, &i.private_words);
    }
}

/// Publisher and signature, as what the system can say (never a verdict).
fn write_identity(o: &mut String, id: &AppIdentity, words: &[String]) {
    let _ = writeln!(
        o,
        "- Display name: {}",
        private_block("display_name", &id.display_name, words)
    );
    match &id.publisher {
        Some(p) => {
            let _ = writeln!(o, "- Publisher: {}", private_block("publisher", p, words));
        }
        None => {
            let _ = writeln!(o, "- Publisher: unknown");
        }
    }
    match &id.signature {
        Signature::Verified { signer } => {
            let _ = writeln!(
                o,
                "- Signature: verified, signer {}",
                private_block("signer", signer, words)
            );
        }
        Signature::Unsigned => {
            let _ = writeln!(o, "- Signature: none (unsigned)");
        }
        Signature::Packaged { manager } => {
            let _ = writeln!(
                o,
                "- Signature: installed by a package manager ({})",
                private_block("package_manager", manager, words)
            );
        }
        Signature::Unknown => {
            let _ = writeln!(o, "- Signature: could not be determined");
        }
    }
    if let Some(imp) = &id.impersonation {
        let _ = writeln!(
            o,
            "- Warning: the name is the one of the system program {}, but its path or signer is not",
            private_block("claimed_name", &imp.claimed, words)
        );
    }
}

/// Totals, then the heaviest instances; the rest is summed up.
fn write_instances(o: &mut String, i: &ProgramInput, detail: Detail) {
    let mut sorted: Vec<&ProcInfo> = i.instances.clone();
    sorted.sort_by(|a, b| b.mem.cmp(&a.mem).then_with(|| a.pid.cmp(&b.pid)));
    let _ = writeln!(
        o,
        "- Total memory: {}",
        fmt_bytes_en(sorted.iter().map(|p| p.mem).sum())
    );
    let _ = writeln!(
        o,
        "- Total CPU: {:.1} % of one core",
        sorted.iter().map(|p| p.cpu).sum::<f32>()
    );
    let listed = detail.instances.min(sorted.len());
    if listed > 0 {
        let _ = writeln!(o, "- Heaviest instances (by memory):");
    }
    for p in &sorted[..listed] {
        let _ = write!(
            o,
            "  - PID {}, CPU {:.1} %, memory {}",
            p.pid,
            p.cpu,
            fmt_bytes_en(p.mem)
        );
        if detail.command_lines {
            let _ = write!(
                o,
                ", command line {}",
                command_line_block(p, &i.private_words)
            );
        }
        let _ = writeln!(o);
    }
    let rest = &sorted[listed..];
    if !rest.is_empty() {
        let _ = writeln!(
            o,
            "- {} other instances, together {} and {:.1} % CPU",
            rest.len(),
            fmt_bytes_en(rest.iter().map(|p| p.mem).sum()),
            rest.iter().map(|p| p.cpu).sum::<f32>()
        );
    }
}

/// GPU, connections and protected-device use: only what was measured, never a zero for a
/// missing source.
fn write_measures(o: &mut String, i: &ProgramInput) {
    let pids = || i.instances.iter().map(|p| p.pid);
    match i.extras.gpu.as_ref().and_then(|g| g.of_group(pids())) {
        Some(g) => {
            let _ = writeln!(
                o,
                "- GPU: {}{:.1} %",
                if g.partial { "at least " } else { "" },
                g.pct
            );
        }
        None => {
            let _ = writeln!(o, "- GPU: not measured");
        }
    }
    let known: Vec<u32> = pids()
        .filter_map(|pid| i.extras.connections_of(pid))
        .collect();
    if known.is_empty() {
        let _ = writeln!(o, "- Network connections: not measured");
    } else {
        let _ = writeln!(
            o,
            "- Network connections: {}{}",
            if known.len() < i.instances.len() {
                "at least "
            } else {
                ""
            },
            known.iter().sum::<u32>()
        );
    }
    match &i.extras.access {
        None => {
            let _ = writeln!(o, "- Camera, microphone, location: not measured");
        }
        Some(all) => {
            let exes = distinct_exes(&i.instances);
            // An instance without a file cannot be matched with the records: for it, nothing was
            // seen does not mean nothing happened.
            let unmatched = i.instances.iter().filter(|p| p.exe.is_none()).count();
            let unmatched_note = match unmatched {
                0 => String::new(),
                1 => "not measured for 1 instance".to_string(),
                n => format!("not measured for {n} instances"),
            };
            if exes.is_empty() {
                let _ = writeln!(o, "- Camera, microphone, location: {unmatched_note}");
                return;
            }
            let mut kinds: Vec<&str> = exes
                .iter()
                .flat_map(|exe| access_of(all, exe))
                .map(|a| match a.kind {
                    AccessKind::Camera => "camera",
                    AccessKind::Microphone => "microphone",
                    AccessKind::Location => "location",
                })
                .collect();
            kinds.sort_unstable();
            kinds.dedup();
            let seen = if kinds.is_empty() {
                "no recent use".to_string()
            } else {
                format!("recent use of {}", kinds.join(", "))
            };
            match (kinds.is_empty(), unmatched) {
                (_, 0) => {
                    let _ = writeln!(o, "- Camera, microphone, location: {seen}");
                }
                (true, _) => {
                    let _ = writeln!(o, "- Camera, microphone, location: {unmatched_note}");
                }
                (false, _) => {
                    let _ = writeln!(
                        o,
                        "- Camera, microphone, location: {seen}; {unmatched_note}"
                    );
                }
            }
        }
    }
}

/// The comparison with what is usual for the program, and the memory trend.
fn write_usual(o: &mut String, i: &ProgramInput) {
    let _ = writeln!(o, "## Compared with usual (local statistics)");
    if i.analysis_off {
        let _ = writeln!(
            o,
            "- Usual range: not computed (the local analysis is switched off)"
        );
        let _ = writeln!(
            o,
            "- Memory trend: not computed (the local analysis is switched off)\n"
        );
        return;
    }
    match &i.usual {
        None => {
            let _ = writeln!(o, "- Usual range: not available");
        }
        Some(r) if r.minutes < MIN_RELIABLE_MINUTES => {
            let _ = writeln!(o, "- Usual range: not enough history to say");
        }
        Some(r) => {
            let _ = writeln!(
                o,
                "- Usual range over {} days: CPU median {:.1} %, 95th percentile {:.1} %; memory median {}, 95th percentile {}, maximum {}; {} to {} instances",
                r.days,
                r.cpu_p50,
                r.cpu_p95,
                fmt_bytes_en(r.mem_p50),
                fmt_bytes_en(r.mem_p95),
                fmt_bytes_en(r.mem_max),
                r.instances_p50,
                r.instances_p95
            );
            if i.instances.is_empty() {
                let _ = writeln!(o, "- Now: not running");
            } else {
                let cpu = i.instances.iter().map(|p| p.cpu).sum();
                let mem = i.instances.iter().map(|p| p.mem).sum();
                let now = compare(r, cpu, mem, i.instances.len() as u32);
                let _ = writeln!(o, "- Now: {}", deviation_en(now));
            }
        }
    }
    match &i.trend {
        None => {
            let _ = writeln!(
                o,
                "- Memory trend: not available (needs 3 days of history)\n"
            );
        }
        Some(t) => {
            let _ = writeln!(
                o,
                "- Memory trend: {}{} per day over {} days (fit quality {:.2})\n",
                if t.mem_bytes_per_day < 0.0 { "-" } else { "+" },
                fmt_bytes_en(t.mem_bytes_per_day.abs() as u64),
                t.days,
                t.r2
            );
        }
    }
}

fn deviation_en(d: Deviation) -> String {
    match d {
        Deviation::Unknown => "not enough history to say".into(),
        Deviation::WithinUsual => "within the usual range".into(),
        Deviation::Above {
            cpu_ratio,
            mem_ratio,
        } => format!(
            "above the usual range (CPU {cpu_ratio:.1} times, memory {mem_ratio:.1} times the usual upper bound)"
        ),
        Deviation::FarAbove {
            cpu_ratio,
            mem_ratio,
        } => format!(
            "far above the usual range (CPU {cpu_ratio:.1} times, memory {mem_ratio:.1} times the usual upper bound)"
        ),
    }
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
            identities: vec![],
            parents: vec![],
            starts_24h: None,
            past_anomalies: vec![],
            usual: None,
            trend: None,
            analysis_off: false,
            tz,
            private_words: Vec::new(),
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
        let procs: Vec<ProcInfo> = (1..=8)
            .map(|n| proc_(n, 100 * n as u64, n as f32))
            .collect();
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
        assert!(
            d.contains("- Camera, microphone, location: not measured"),
            "{d}"
        );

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
        assert!(
            d.contains("- Camera, microphone, location: no recent use"),
            "{d}"
        );
    }

    fn access(app: &str) -> kernelpulse_core::model::AppAccess {
        kernelpulse_core::model::AppAccess {
            app: app.into(),
            kind: AccessKind::Camera,
            last_start: None,
            last_stop: None,
            in_use: false,
        }
    }

    #[test]
    fn access_of_instances_without_a_known_file_is_not_measured() {
        let mut p = proc_(1, 10, 1.0);
        p.exe = None;
        let procs = vec![p];
        let (sys, tz) = (SystemStats::default(), tz());
        let extras = SnapshotExtras {
            access: Some(vec![]),
            ..SnapshotExtras::default()
        };
        let d = build(&input(&procs, &sys, &extras, &tz));
        assert!(
            d.contains("- Camera, microphone, location: not measured"),
            "{d}"
        );
        assert!(!d.contains("no recent use"), "{d}");
    }

    #[test]
    fn access_of_some_instances_without_a_file_is_never_called_no_recent_use() {
        let mut unknown = proc_(2, 5, 1.0);
        unknown.exe = None;
        let mut other = proc_(3, 5, 1.0);
        other.exe = None;
        let (sys, tz) = (SystemStats::default(), tz());
        let none = SnapshotExtras {
            access: Some(vec![]),
            ..SnapshotExtras::default()
        };
        let procs = vec![proc_(1, 10, 1.0), unknown.clone()];
        let d = build(&input(&procs, &sys, &none, &tz));
        assert!(
            d.contains("- Camera, microphone, location: not measured for 1 instance\n"),
            "{d}"
        );
        assert!(!d.contains("no recent use"), "{d}");
        let procs = vec![proc_(1, 10, 1.0), unknown, other];
        let d = build(&input(&procs, &sys, &none, &tz));
        assert!(d.contains("not measured for 2 instances"), "{d}");
        // What was seen for the instances that have a file is still said.
        let seen = SnapshotExtras {
            access: Some(vec![access("C:\\Users\\alice\\chrome.exe")]),
            ..SnapshotExtras::default()
        };
        let d = build(&input(&procs, &sys, &seen, &tz));
        assert!(
            d.contains("recent use of camera; not measured for 2 instances"),
            "{d}"
        );
    }

    #[test]
    fn access_is_matched_by_the_full_path_of_each_file() {
        let procs = vec![proc_(1, 10, 1.0)];
        let (sys, tz) = (SystemStats::default(), tz());
        let extras = SnapshotExtras {
            access: Some(vec![access("C:\\Users\\alice\\chrome.exe")]),
            ..SnapshotExtras::default()
        };
        let d = build(&input(&procs, &sys, &extras, &tz));
        assert!(d.contains("recent use of camera"), "{d}");
    }

    /// A packaged application is recorded under its package family name, not under its path.
    #[cfg(windows)]
    #[test]
    fn access_of_a_packaged_application_is_found() {
        let mut p = proc_(1, 10, 1.0);
        p.exe = Some("C:\\Program Files\\WindowsApps\\Foo_1.0.0.0_x64__abc123\\foo.exe".into());
        let procs = vec![p];
        let (sys, tz) = (SystemStats::default(), tz());
        let extras = SnapshotExtras {
            access: Some(vec![access("Foo_abc123")]),
            ..SnapshotExtras::default()
        };
        let d = build(&input(&procs, &sys, &extras, &tz));
        assert!(d.contains("recent use of camera"), "{d}");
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
        i.identities = vec![&identity];
        let d = build(&i);
        assert!(
            d.contains("- Publisher: <<<UNTRUSTED_DATA kind=publisher>>> Google < < <LLC "),
            "{d}"
        );
        assert!(d.contains("- Signature: verified"), "{d}");
        assert!(!d.contains("Google <<<LLC"), "{d}");
    }

    #[test]
    fn instances_from_several_files_do_not_share_one_identity() {
        let mut other = proc_(2, 5, 1.0);
        other.exe = Some("C:\\Temp\\chrome.exe".into());
        let procs = vec![proc_(1, 10, 1.0), other];
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let genuine = AppIdentity {
            display_name: "Chrome".into(),
            publisher: Some("Google".into()),
            signature: Signature::Verified {
                signer: "Google LLC".into(),
            },
            description: None,
            icon_key: None,
            package: None,
            impersonation: None,
        };
        let fake = AppIdentity {
            signature: Signature::Unsigned,
            publisher: None,
            ..genuine.clone()
        };
        let mut i = input(&procs, &sys, &extras, &tz);
        i.identities = vec![&fake, &genuine];
        let d = build(&i);
        // Two files, both identified: each has its own block, and nothing is left out to warn of.
        assert!(!d.contains("Warning"), "{d}");
        assert!(d.contains("- File 1:"), "{d}");
        assert!(d.contains("- File 2:"), "{d}");
        assert!(d.contains("Signature: none (unsigned)"), "{d}");
        // More files than are identified: the warning says how many were.
        let mut many = vec![proc_(1, 10, 1.0)];
        for n in 2..=5 {
            let mut p = proc_(n, 5, 1.0);
            p.exe = Some(format!("C:\\Temp\\{n}\\chrome.exe"));
            many.push(p);
        }
        let mut i = input(&many, &sys, &extras, &tz);
        i.identities = vec![&fake, &genuine, &fake];
        let d = build(&i);
        assert!(
            d.contains("run from 5 different files; only 3 are identified"),
            "{d}"
        );
        // One file: no such line.
        let single = vec![proc_(1, 10, 1.0), proc_(2, 5, 1.0)];
        let d = build(&input(&single, &sys, &extras, &tz));
        assert!(!d.contains("different files"), "{d}");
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
    fn with_the_local_analysis_off_the_dossier_says_so_and_not_that_nothing_is_available() {
        let procs = vec![proc_(1, 2000, 50.0)];
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let mut i = input(&procs, &sys, &extras, &tz);
        i.analysis_off = true;
        let d = build(&i);
        assert!(
            d.contains("- Usual range: not computed (the local analysis is switched off)"),
            "{d}"
        );
        assert!(
            d.contains("- Memory trend: not computed (the local analysis is switched off)"),
            "{d}"
        );
        assert!(!d.contains("Usual range: not available"), "{d}");
        assert!(!d.contains("Memory trend: not available"), "{d}");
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
        assert!(
            d.contains("- [2026-12-18 14:03 (UTC+01:00)] Warning - Probable memory leak"),
            "{d}"
        );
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
        let sys = SystemStats {
            ts: 1.0,
            mem_total: 1 << 30,
            ..SystemStats::default()
        };
        let (extras, tz) = (SnapshotExtras::default(), tz());
        let d = build(&input(&[], &sys, &extras, &tz));
        assert!(d.contains("- Instances running: 0"), "{d}");
        assert!(!d.contains("Total memory"), "{d}");
    }

    #[test]
    fn the_parents_are_bounded_like_the_other_lists() {
        let procs = vec![proc_(1, 10, 1.0)];
        let (sys, extras, tz) = (SystemStats::default(), SnapshotExtras::default(), tz());
        let mut i = input(&procs, &sys, &extras, &tz);
        i.parents = (0..300)
            .map(|n| (format!("launcher-{n:03}-{}.exe", "x".repeat(400)), 300 - n))
            .collect();
        let d = build(&i);
        assert_eq!(d.matches("- Started by: ").count(), 5, "{d}");
        assert!(d.contains("launcher-000-"), "{d}");
        assert!(!d.contains("launcher-005-"), "{d}");
        assert!(d.contains("- and 295 more"), "{d}");
        assert!(d.chars().count() / 4 <= 3000, "{} chars", d.chars().count());
        // Five or fewer are all listed, with no "more".
        i.parents.truncate(5);
        let d = build(&i);
        assert_eq!(d.matches("- Started by: ").count(), 5, "{d}");
        assert!(!d.contains(" more"), "{d}");
    }
}
