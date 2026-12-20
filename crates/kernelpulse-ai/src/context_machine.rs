//! Dossier of the whole machine over a period.
//!
//! It carries what the local analysis sorted out, not raw lists: the system mean and peak, five
//! consumers by CPU time and five by memory, ten incidents at most, the programs above their
//! usual range, the memory trends, the programs that start most. Every list is cut, every name is
//! cut and fenced as data, so the dossier stays under [`MAX_TOKENS`] whatever the machine. A
//! figure the local analysis did not compute is said not to be computed, never left out as if it
//! were zero. Dates are local, each with the offset it had then.

use std::collections::HashMap;
use std::fmt::Write as _;

use jiff::tz::TimeZone;
use kernelpulse_core::analyzer::{AnomalyKind, Severity};
use kernelpulse_core::history::store::GroupedAnomaly;
use kernelpulse_core::history::summary::{PeriodFacts, ProgramUse};
use kernelpulse_core::insights::{BaselineSet, Deviation, Incident, Trend, compare};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{ProcInfo, SystemStats, fmt_bytes, fmt_duration};

use crate::context::{
    BLOCK_CLOSE, BLOCK_OPEN, private_text, sanitize, stored_kind_en, write_system,
};

/// The size the dossier is kept under, in tokens (about four characters each).
pub const MAX_TOKENS: usize = 4_000;

/// Incidents (or alert groups) listed.
const MAX_INCIDENTS: usize = 10;
/// Programs of each other list (usual range, memory trend).
const MAX_PROGRAMS: usize = 5;
/// Programs named in one incident.
const PROGRAMS_PER_INCIDENT: usize = 3;
/// Kinds named in one incident.
const KINDS_PER_INCIDENT: usize = 4;
/// Longest name of a program, and longest probable cause, in characters.
const NAME_CHARS: usize = 48;
const CAUSE_CHARS: usize = 80;
/// Longest stored kind or severity that is not one of ours, in characters.
const LEGACY_CHARS: usize = 24;
/// Longest name of the operating system, in characters.
const OS_CHARS: usize = 64;
/// Under this much history (seconds), nothing can be said about what is usual.
const SHORT_SECS: f64 = 3_600.0;

/// What the dossier of the machine is made from.
pub struct MachineInput<'a> {
    /// The period (Unix seconds).
    pub from: f64,
    pub to: f64,
    pub system: &'a SystemStats,
    /// The zone the dates are written in.
    pub zone: TimeZone,
    /// What the history says of the period; `None` when it could not be read.
    pub facts: Option<&'a PeriodFacts>,
    /// The incidents of the period; `None` when the grouping is not computed (the dossier then
    /// lists the stored alerts by program and kind), `Some` of an empty list when it was and
    /// found none.
    pub incidents: Option<Vec<Incident>>,
    /// Programs against their usual range, in any order; only those above it are listed.
    pub deviations: Vec<(String, Deviation)>,
    /// Memory trends, in any order.
    pub trends: Vec<(String, Trend)>,
    /// Alerts the triage lowered from Warning to Info in the period; `None` when not computed.
    pub lowered_alerts: Option<usize>,
    /// The local analysis is switched off: what it gives is said not to be computed because of
    /// that, and an empty list is never read as "none found".
    pub analysis_off: bool,
    /// Words that name the user and this computer ([`crate::context::private_words`]): replaced
    /// in every name and cause copied from the history.
    pub private_words: Vec<String>,
}

impl<'a> MachineInput<'a> {
    /// A period with nothing read for it, dates in UTC.
    pub fn new(from: f64, to: f64, system: &'a SystemStats) -> Self {
        Self {
            from,
            to,
            system,
            zone: TimeZone::UTC,
            facts: None,
            incidents: None,
            deviations: Vec::new(),
            trends: Vec::new(),
            lowered_alerts: None,
            analysis_off: false,
            private_words: Vec::new(),
        }
    }
}

/// A moment, local, to the minute, with its offset: `2026-12-19 14:03 +01:00`. Empty for a
/// timestamp no calendar can hold.
fn when(ts: f64, zone: &TimeZone) -> String {
    jiff::Timestamp::from_second(ts.floor() as i64)
        .map(|t| {
            t.to_zoned_datetime(zone.clone())
                .strftime("%Y-%m-%d %H:%M %:z")
                .to_string()
        })
        .unwrap_or_default()
}

/// A value from the computer as a data block of at most `max` characters, with everything
/// private replaced first.
fn block(kind: &str, value: &str, words: &[String], max: usize) -> String {
    format!(
        "{BLOCK_OPEN} kind={kind}>>> {} {BLOCK_CLOSE}",
        sanitize(&private_text(value, words), max)
    )
}

/// The name of a program, fenced and cut.
fn program(name: &str, words: &[String]) -> String {
    block("process_name", name, words, NAME_CHARS)
}

fn bytes(b: i64) -> String {
    fmt_bytes(b.max(0) as u64, Lang::En)
}

fn severity_text(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "Info",
        Severity::Warning => "Warning",
        Severity::Critical => "Critical",
    }
}

/// A severity as the history stores it; one that is not ours comes from the database.
fn stored_severity(stored: &str, words: &[String]) -> String {
    [Severity::Info, Severity::Warning, Severity::Critical]
        .into_iter()
        .find(|s| s.label_key() == stored)
        .map_or_else(
            || block("anomaly_severity", stored, words, LEGACY_CHARS),
            |s| severity_text(s).to_string(),
        )
}

/// A kind as the history stores it; one that is not ours comes from the database.
fn stored_kind(stored: &str, words: &[String]) -> String {
    if AnomalyKind::ALL.iter().any(|k| k.label_key() == stored) {
        stored_kind_en(stored)
    } else {
        block("anomaly_kind", stored, words, LEGACY_CHARS)
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The dossier of the machine over the period.
pub fn build(i: &MachineInput) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Machine report dossier\n");
    write_period(&mut o, i);
    // The operating system is the one long value of the section: it is cut to its own limit.
    let mut system = i.system.clone();
    system.os_name = sanitize(&system.os_name, OS_CHARS);
    write_system(&mut o, &system);
    if let Some(facts) = i.facts {
        write_system_over_period(&mut o, facts);
        write_consumers(&mut o, facts, &i.private_words);
    }
    write_alerts(&mut o, i);
    write_deviations(&mut o, i);
    write_trends(&mut o, i);
    if let Some(facts) = i.facts {
        write_starts(&mut o, facts, &i.zone, &i.private_words);
    }
    o
}

fn write_period(o: &mut String, i: &MachineInput) {
    let _ = writeln!(o, "## Period");
    let _ = writeln!(o, "- From: {}", when(i.from, &i.zone));
    let _ = writeln!(o, "- To: {}", when(i.to, &i.zone));
    let length = (i.to - i.from).max(0.0);
    let _ = writeln!(o, "- Length: {}", fmt_duration(length as u64, Lang::En));
    let mut found = 0.0;
    match i.facts {
        None => {
            let _ = writeln!(o, "- History: not available (it could not be read)");
        }
        Some(facts) => match &facts.system {
            None => {
                let _ = writeln!(o, "- History found: none for this period");
            }
            Some(s) => {
                found = (s.last - s.first).max(0.0);
                let _ = writeln!(
                    o,
                    "- History found: {} to {} ({:.0} % of the period)",
                    when(s.first, &i.zone),
                    when(s.last, &i.zone),
                    if length > 0.0 {
                        (found * 100.0 / length).min(100.0)
                    } else {
                        100.0
                    }
                );
            }
        },
    }
    if length < SHORT_SECS || (i.facts.is_some() && found < SHORT_SECS) {
        let _ = writeln!(
            o,
            "- Short period: under one hour of history, too short to say what is usual."
        );
    }
    if let Some(facts) = i.facts
        && facts.sampling.is_sampled()
    {
        let _ = writeln!(
            o,
            "- Sampling: to keep the cost low, the programs were read from one minute in {} (one hour in {} for the oldest data): means are estimates and peaks can be missed.",
            facts.sampling.minute_stride, facts.sampling.hour_stride
        );
    }
    let _ = writeln!(
        o,
        "- The System section below is the state when the dossier was made, not over the period.\n"
    );
}

fn write_system_over_period(o: &mut String, facts: &PeriodFacts) {
    let _ = writeln!(o, "## System over the period");
    let Some(s) = &facts.system else {
        let _ = writeln!(o, "- No system measure recorded in this period.\n");
        return;
    };
    let _ = writeln!(o, "- CPU: mean {:.1} %, peak {:.1} %", s.avg_cpu, s.max_cpu);
    let _ = writeln!(
        o,
        "- Memory used: mean {}, peak {} of {}",
        bytes(s.avg_mem_used as i64),
        bytes(s.max_mem_used),
        bytes(s.mem_total)
    );
    let _ = writeln!(
        o,
        "- Swap used: mean {}, peak {}\n",
        bytes(s.avg_swap_used as i64),
        bytes(s.max_swap_used)
    );
}

fn write_consumers(o: &mut String, facts: &PeriodFacts, words: &[String]) {
    let _ = writeln!(o, "## Biggest consumers");
    if facts.top_cpu.is_empty() {
        let _ = writeln!(o, "- No program measure recorded in this period.\n");
        return;
    }
    let _ = writeln!(
        o,
        "{} seen in the period; CPU is a share of one core, all instances of a program added.",
        plural(facts.programs, "program", "programs")
    );
    let line = |o: &mut String, n: usize, p: &ProgramUse| {
        let _ = writeln!(
            o,
            "{n}. {} - mean CPU {:.1} %, peak {:.1} % of a core; mean memory {}, peak {}; up to {} instances",
            program(&p.name, words),
            p.avg_cpu,
            p.max_cpu,
            bytes(p.avg_mem as i64),
            bytes(p.max_mem),
            p.instances
        );
    };
    let _ = writeln!(o, "By CPU time:");
    for (n, p) in facts.top_cpu.iter().enumerate() {
        line(o, n + 1, p);
    }
    let _ = writeln!(o, "By memory:");
    for (n, p) in facts.top_mem.iter().enumerate() {
        line(o, n + 1, p);
    }
    let _ = writeln!(o);
}

fn write_alerts(o: &mut String, i: &MachineInput) {
    let _ = writeln!(o, "## Alerts and incidents");
    match &i.incidents {
        None => write_alert_groups(o, i),
        Some(found) if found.is_empty() => {
            let _ = writeln!(
                o,
                "- Incidents: none found, no alert is recorded in this period."
            );
        }
        Some(found) => {
            write_found_incidents(o, found, &i.zone, &i.private_words);
        }
    }
    match i.lowered_alerts {
        None => {
            let _ = writeln!(o, "- Alerts lowered by the triage: {}.\n", not_computed(i));
        }
        Some(0) => {
            let _ = writeln!(o, "- No alert was lowered by the triage.\n");
        }
        Some(n) => {
            let _ = writeln!(
                o,
                "- {} lowered from Warning to Info by the triage, because they stay in the usual range of their program.\n",
                plural(n, "alert was", "alerts were")
            );
        }
    }
}

/// "not computed", with the reason when it is that the local analysis is switched off.
fn not_computed(i: &MachineInput) -> &'static str {
    if i.analysis_off {
        "not computed (the local analysis is switched off)"
    } else {
        "not computed"
    }
}

fn write_found_incidents(o: &mut String, found: &[Incident], zone: &TimeZone, words: &[String]) {
    {
        let mut incidents: Vec<&Incident> = found.iter().collect();
        incidents.sort_by(|a, b| {
            b.max_severity
                .cmp(&a.max_severity)
                .then(b.alerts.cmp(&a.alerts))
                .then(b.from.total_cmp(&a.from))
        });
        let total = incidents.len();
        incidents.truncate(MAX_INCIDENTS);
        if total > incidents.len() {
            let _ = writeln!(
                o,
                "- Incidents: the {} most severe, {} of {total} incidents.",
                incidents.len(),
                incidents.len()
            );
        } else {
            let _ = writeln!(
                o,
                "- Incidents: {}.",
                plural(total, "incident", "incidents")
            );
        }
        for inc in incidents {
            write_incident(o, inc, zone, words);
        }
    }
}

fn write_incident(o: &mut String, inc: &Incident, zone: &TimeZone, words: &[String]) {
    let shown: Vec<String> = inc
        .programs
        .iter()
        .take(PROGRAMS_PER_INCIDENT)
        .map(|p| program(p, words))
        .collect();
    let more = inc.programs.len().saturating_sub(PROGRAMS_PER_INCIDENT);
    let kinds: Vec<String> = inc
        .kinds
        .iter()
        .take(KINDS_PER_INCIDENT)
        .map(|k| stored_kind_en(k.label_key()))
        .collect();
    let _ = write!(
        o,
        "- {} to {}: {}, {}; programs: {}",
        when(inc.from, zone),
        when(inc.to, zone),
        severity_text(inc.max_severity),
        plural(inc.alerts, "alert", "alerts"),
        shown.join(", ")
    );
    if more > 0 {
        let _ = write!(o, " (+{more} more)");
    }
    let _ = write!(o, "; kinds: {}", kinds.join(", "));
    if let Some(cause) = &inc.cause {
        let _ = write!(
            o,
            "; probable cause: {}",
            block("incident_cause", cause, words, CAUSE_CHARS)
        );
    }
    let _ = writeln!(o);
}

/// The stored alerts by program and kind, for when the incidents are not computed.
fn write_alert_groups(o: &mut String, i: &MachineInput) {
    let Some(facts) = i.facts else {
        let _ = writeln!(
            o,
            "- Incidents: {}, and the history is not available.",
            not_computed(i)
        );
        return;
    };
    if facts.alert_groups.is_empty() {
        if i.analysis_off {
            let _ = writeln!(o, "- Incidents: {}.", not_computed(i));
        }
        let _ = writeln!(o, "- No alert recorded in this period.");
        return;
    }
    let _ = writeln!(
        o,
        "- Incidents: {}. {} in {}, listed by program and kind, most severe first:",
        not_computed(i),
        plural(facts.alerts as usize, "alert", "alerts"),
        plural(facts.alert_group_total, "group", "groups")
    );
    for g in facts.alert_groups.iter().take(MAX_INCIDENTS) {
        write_alert_group(o, g, &i.zone, &i.private_words);
    }
}

fn write_alert_group(o: &mut String, g: &GroupedAnomaly, zone: &TimeZone, words: &[String]) {
    let _ = writeln!(
        o,
        "- {}: {}, {}, {}, from {} to {}",
        program(&g.name, words),
        stored_kind(&g.kind, words),
        stored_severity(&g.severity, words),
        plural(g.count as usize, "alert", "alerts"),
        when(g.first_ts, zone),
        when(g.last_ts, zone)
    );
}

/// A deviation that is above the usual range: whether it is far above, and the ratios.
fn gap(d: &Deviation) -> Option<(bool, f32, f32)> {
    match *d {
        Deviation::Above {
            cpu_ratio,
            mem_ratio,
        } => Some((false, cpu_ratio, mem_ratio)),
        Deviation::FarAbove {
            cpu_ratio,
            mem_ratio,
        } => Some((true, cpu_ratio, mem_ratio)),
        Deviation::Unknown | Deviation::WithinUsual => None,
    }
}

/// The worst gap first: far above before above, then the larger ratio, then by name.
fn worse(a: (&str, bool, f32, f32), b: (&str, bool, f32, f32)) -> std::cmp::Ordering {
    b.1.cmp(&a.1)
        .then(b.2.max(b.3).total_cmp(&a.2.max(a.3)))
        .then_with(|| a.0.cmp(b.0))
}

/// What one program uses at this moment, all its instances added.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveUse {
    pub name: String,
    /// Processor, % of one core.
    pub cpu: f32,
    /// Resident memory, bytes.
    pub mem: u64,
    pub instances: u32,
}

/// The live figures of each program of `processes`.
pub fn live_use(processes: &[ProcInfo]) -> Vec<LiveUse> {
    let mut by_name: HashMap<&str, LiveUse> = HashMap::new();
    for p in processes {
        let one = by_name.entry(p.name.as_str()).or_insert_with(|| LiveUse {
            name: p.name.clone(),
            cpu: 0.0,
            mem: 0,
            instances: 0,
        });
        one.cpu += p.cpu;
        one.mem += p.mem;
        one.instances += 1;
    }
    by_name.into_values().collect()
}

/// The programs most above their usual range right now, worst first, five at most. A program
/// with no range, or too little history, is not in it.
pub fn deviations(usual: &BaselineSet, live: &[LiveUse]) -> Vec<(String, Deviation)> {
    let mut above: Vec<(&str, bool, f32, f32, Deviation)> = live
        .iter()
        .filter_map(|l| {
            let d = compare(usual.get(&l.name)?, l.cpu, l.mem, l.instances);
            gap(&d).map(|(far, cpu, mem)| (l.name.as_str(), far, cpu, mem, d))
        })
        .collect();
    above.sort_by(|a, b| worse((a.0, a.1, a.2, a.3), (b.0, b.1, b.2, b.3)));
    above
        .into_iter()
        .take(MAX_PROGRAMS)
        .map(|(name, _, _, _, d)| (name.to_string(), d))
        .collect()
}

fn write_deviations(o: &mut String, i: &MachineInput) {
    let _ = writeln!(o, "## Programs above their usual range");
    if i.analysis_off {
        let _ = writeln!(
            o,
            "- Programs above their usual range: {}.\n",
            not_computed(i)
        );
        return;
    }
    let mut above: Vec<(&str, bool, f32, f32)> = i
        .deviations
        .iter()
        .filter_map(|(name, d)| gap(d).map(|(far, cpu, mem)| (name.as_str(), far, cpu, mem)))
        .collect();
    above.sort_by(|a, b| worse(*a, *b));
    if above.is_empty() {
        let _ = writeln!(
            o,
            "- Programs above their usual range: none found, or the usual ranges are not computed on this machine yet.\n"
        );
        return;
    }
    for (name, far, cpu, mem) in above.into_iter().take(MAX_PROGRAMS) {
        let _ = writeln!(
            o,
            "- {}: {} its usual range (CPU {cpu:.1}x, memory {mem:.1}x the usual upper bound)",
            program(name, &i.private_words),
            if far { "far above" } else { "above" }
        );
    }
    let _ = writeln!(o);
}

fn write_trends(o: &mut String, i: &MachineInput) {
    let _ = writeln!(o, "## Memory trends");
    if i.analysis_off {
        let _ = writeln!(o, "- Memory trends: {}.\n", not_computed(i));
        return;
    }
    if i.trends.is_empty() {
        let _ = writeln!(
            o,
            "- Memory trends: not computed (they need three days of history).\n"
        );
        return;
    }
    let mut trends: Vec<&(String, Trend)> = i.trends.iter().collect();
    trends.sort_by(|a, b| {
        b.1.mem_bytes_per_day
            .total_cmp(&a.1.mem_bytes_per_day)
            .then_with(|| a.0.cmp(&b.0))
    });
    for (name, t) in trends.into_iter().take(MAX_PROGRAMS) {
        let rate = t.mem_bytes_per_day;
        let _ = writeln!(
            o,
            "- {}: {}{} per day over {} days (fit {:.2})",
            program(name, &i.private_words),
            if rate < 0.0 { "-" } else { "+" },
            fmt_bytes(rate.abs() as u64, Lang::En),
            t.days,
            t.r2
        );
    }
    let _ = writeln!(o);
}

fn write_starts(o: &mut String, facts: &PeriodFacts, _zone: &TimeZone, words: &[String]) {
    let _ = writeln!(o, "## Programs started most often");
    if facts.most_started.is_empty() {
        let _ = writeln!(o, "- No start recorded in this period.");
        return;
    }
    if !facts.starts_complete {
        let _ = writeln!(o, "Only the newest starts of the period were counted.");
    }
    for (name, n) in &facts.most_started {
        let _ = writeln!(
            o,
            "- {}: {}",
            program(name, words),
            plural(*n as usize, "start", "starts")
        );
    }
}
