//! Builds the context dossier sent to the model.
//!
//! The dossier is written in English whatever the interface language (the language of the
//! report is set by the system prompt). **Everything that comes from the computer is untrusted**:
//! process names, paths, user names, command lines, file names and free anomaly texts can carry
//! instructions or fake delimiters. Each such value is flattened, truncated, stripped of any
//! delimiter lookalike and fenced in a block
//! (`<<<UNTRUSTED_DATA kind=...>>> ... <<<END_UNTRUSTED_DATA>>>`); the text around the blocks is
//! the program's own template. The questions of the user are the one trusted input: they are never
//! part of the dossier, which stays the same for a whole conversation.

use std::fmt::Write as _;

use jiff::tz::TimeZone;
use kernelpulse_core::analyzer::Anomaly;
use kernelpulse_core::analyzer::{AnomalyKind, Severity};
use kernelpulse_core::history::ProcSeries;
use kernelpulse_core::history::store::StoredAnomaly;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{
    ProcInfo, ProcState, SystemStats, fmt_bytes, fmt_duration, fmt_rate,
};
use kernelpulse_core::text::is_hidden;

use crate::provider::{Role, Turn};
use crate::redact::{redact_args, redact_home};

/// Opening marker of an untrusted block (followed by ` kind=...>>>`).
pub const BLOCK_OPEN: &str = "<<<UNTRUSTED_DATA";
/// Closing marker of an untrusted block.
pub const BLOCK_CLOSE: &str = "<<<END_UNTRUSTED_DATA>>>";
/// Longest value of a field, in characters.
pub const MAX_FIELD_CHARS: usize = 512;
/// Longest command line, in characters.
pub const MAX_COMMAND_LINE_CHARS: usize = 2048;

/// Replaces every ASCII-case-insensitive occurrence of `pattern` (ASCII) by `replacement`.
fn replace_ignore_case(s: &str, pattern: &str, replacement: &str) -> String {
    let (bytes, pat) = (s.as_bytes(), pattern.as_bytes());
    let mut out = String::with_capacity(s.len());
    let (mut i, mut copied) = (0, 0);
    while i + pat.len() <= bytes.len() {
        if bytes[i..i + pat.len()].eq_ignore_ascii_case(pat) {
            out.push_str(&s[copied..i]);
            out.push_str(replacement);
            i += pat.len();
            copied = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&s[copied..]);
    out
}

/// Breaks every delimiter lookalike: `<<<` and `>>>` runs and the word `UNTRUSTED_DATA` (in any
/// case). The replacements contain a space, so they cannot recombine into a marker.
fn neutralize_delimiters(s: &str) -> String {
    let mut out = replace_ignore_case(s, "UNTRUSTED_DATA", "UNTRUSTED DATA");
    while out.contains("<<<") || out.contains(">>>") {
        out = out.replace("<<<", "< < <").replace(">>>", "> > >");
    }
    out
}

/// Makes a value coming from the computer safe to place in a data block: control characters
/// and line breaks become spaces, delimiter lookalikes are broken (`<<<` becomes `< < <`), and
/// the result is cut to `max_chars` characters.
pub fn sanitize(value: &str, max_chars: usize) -> String {
    let flat: String = value
        .chars()
        .map(|c| if is_hidden(c) { ' ' } else { c })
        .collect();
    neutralize_delimiters(&flat)
        .chars()
        .take(max_chars)
        .collect()
}

/// Fences `value` (a field copied from the computer) in an untrusted data block of the given
/// kind. The value is sanitized to [`MAX_FIELD_CHARS`] characters.
pub fn untrusted_block(kind: &str, value: &str) -> String {
    untrusted_block_max(kind, value, MAX_FIELD_CHARS)
}

/// [`untrusted_block`] with another length limit (the command line is longer).
fn untrusted_block_max(kind: &str, value: &str, max_chars: usize) -> String {
    format!(
        "{BLOCK_OPEN} kind={}>>> {} {BLOCK_CLOSE}",
        sanitize(kind, 40),
        sanitize(value, max_chars)
    )
}

/// A question typed by the user, ready to be sent: trimmed, with any delimiter lookalike broken so
/// that it cannot forge a data block.
pub fn question(typed: &str) -> String {
    neutralize_delimiters(typed.trim())
}

/// The dossier and the conversation as one text, for a provider that takes a single message. The
/// answers of the model may quote process data, so they are fenced like it (their line breaks are
/// kept); the questions of the user sit outside the blocks, each in a `USER_QUESTION` section.
pub fn transcript(dossier: &str, turns: &[Turn]) -> String {
    let mut out = dossier.to_string();
    for turn in turns {
        match turn.role {
            Role::User => {
                let _ = write!(out, "\n## USER_QUESTION\n{}\n", question(&turn.text));
            }
            Role::Assistant => {
                let text: String = turn
                    .text
                    .chars()
                    .map(|c| if c != '\n' && is_hidden(c) { ' ' } else { c })
                    .collect();
                let _ = write!(
                    out,
                    "\n## YOUR_EARLIER_ANSWER\n{BLOCK_OPEN} kind=earlier_answer>>>\n{}\n{BLOCK_CLOSE}\n",
                    neutralize_delimiters(&text)
                );
            }
        }
    }
    out
}

/// A piece of a dossier line, for a readable display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment<'a> {
    /// Text written by the program.
    Template(&'a str),
    /// A value copied from the computer, without its markers.
    Data(&'a str),
}

/// Splits a dossier line at its markers. Only the markers are dropped; a line whose markers are
/// not well formed comes back whole.
pub fn segments(line: &str) -> Vec<Segment<'_>> {
    fn split(line: &str) -> Option<Vec<Segment<'_>>> {
        let mut out = Vec::new();
        let mut rest = line;
        while let Some((before, after)) = rest.split_once(BLOCK_OPEN) {
            let (_, after) = after.split_once(">>> ")?;
            let (value, after) = after.split_once(BLOCK_CLOSE)?;
            if !before.is_empty() {
                out.push(Segment::Template(before));
            }
            out.push(Segment::Data(value.trim_end()));
            rest = after;
        }
        if !rest.is_empty() {
            out.push(Segment::Template(rest));
        }
        Some(out)
    }
    split(line).unwrap_or_else(|| vec![Segment::Template(line)])
}

pub(crate) fn fmt_bytes_en(b: u64) -> String {
    fmt_bytes(b, Lang::En)
}

fn fmt_rate_en(bps: f64) -> String {
    fmt_rate(bps, Lang::En)
}

fn fmt_duration_en(secs: u64) -> String {
    fmt_duration(secs, Lang::En)
}

fn state_label_en(state: ProcState) -> &'static str {
    match state {
        ProcState::Running => "Running",
        ProcState::Sleeping => "Sleeping",
        ProcState::DiskSleep => "Blocked (I/O)",
        ProcState::Stopped => "Stopped",
        ProcState::Zombie => "Zombie",
        ProcState::Idle => "Idle",
        ProcState::Other => "Other",
    }
}

fn severity_label_en(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "Info",
        Severity::Warning => "Warning",
        Severity::Critical => "Critical",
    }
}

fn kind_label_en(kind: AnomalyKind) -> &'static str {
    match kind {
        AnomalyKind::SustainedCpu => "Sustained CPU",
        AnomalyKind::MemoryHog => "Excessive memory",
        AnomalyKind::MemoryLeak => "Probable memory leak",
        AnomalyKind::Zombie => "Zombie",
        AnomalyKind::StuckIo => "Stuck in I/O",
        AnomalyKind::IoStorm => "Disk I/O storm",
        AnomalyKind::CrashLoop => "Crash / restart loop",
        AnomalyKind::ForkBomb => "Explosion of child processes",
        AnomalyKind::Impersonation => "Probable impersonation",
        AnomalyKind::NewApplication => "New application",
    }
}

/// Stored anomalies hold label keys; legacy rows may hold plain text, which comes from the
/// database and is therefore fenced as data.
pub(crate) fn stored_severity_en(stored: &str) -> String {
    [Severity::Info, Severity::Warning, Severity::Critical]
        .into_iter()
        .find(|s| s.label_key() == stored)
        .map_or_else(
            || untrusted_block("anomaly_severity", stored),
            |s| severity_label_en(s).to_string(),
        )
}

pub(crate) fn stored_kind_en(stored: &str) -> String {
    AnomalyKind::ALL
        .iter()
        .find(|k| k.label_key() == stored)
        .map_or_else(
            || untrusted_block("anomaly_kind", stored),
            |k| kind_label_en(*k).to_string(),
        )
}

pub struct ContextInput<'a> {
    /// Zone the dates of the dossier are written in.
    pub tz: &'a TimeZone,
    pub proc_: &'a ProcInfo,
    pub parent: Option<&'a ProcInfo>,
    pub children: Vec<&'a ProcInfo>,
    pub system: &'a SystemStats,
    pub series: Option<&'a ProcSeries>,
    pub active_anomalies: Vec<&'a Anomaly>,
    pub past_anomalies: Vec<StoredAnomaly>,
    /// Number of starts of the program over the last 24 h (persistent history).
    pub starts_24h: Option<i64>,
}

fn safe_path(p: &str) -> String {
    redact_home(p)
}

/// The command line with secrets and home directories masked, as one string.
fn command_line(p: &ProcInfo) -> String {
    redact_args(&p.cmd)
        .into_iter()
        .map(|a| safe_path(&a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The command line as a data block, or a fixed word when there is none.
pub(crate) fn command_line_block(p: &ProcInfo) -> String {
    let cmd = command_line(p);
    if cmd.is_empty() {
        "unknown".into()
    } else {
        untrusted_block_max("command_line", &cmd, MAX_COMMAND_LINE_CHARS)
    }
}

fn line_for(p: &ProcInfo) -> String {
    format!(
        "PID {}, name {}, CPU {:.1} %, memory {}, command line {}",
        p.pid,
        untrusted_block("process_name", &p.name),
        p.cpu,
        fmt_bytes_en(p.mem),
        command_line_block(p)
    )
}

/// The "System" section every dossier opens with.
pub(crate) fn write_system(o: &mut String, s: &SystemStats) {
    let _ = writeln!(o, "## System");
    let os = if s.os_name.is_empty() {
        std::env::consts::OS
    } else {
        &s.os_name
    };
    let _ = writeln!(o, "- OS: {}", untrusted_block("os_name", os));
    let _ = writeln!(o, "- Logical cores: {}", s.per_core.len());
    let _ = writeln!(o, "- Global CPU: {:.1} %", s.cpu_total);
    let _ = writeln!(
        o,
        "- Memory: {} / {}",
        fmt_bytes_en(s.mem_used),
        fmt_bytes_en(s.mem_total)
    );
    let _ = writeln!(
        o,
        "- Swap: {} / {}",
        fmt_bytes_en(s.swap_used),
        fmt_bytes_en(s.swap_total)
    );
    let _ = writeln!(
        o,
        "- Load: {:.2} {:.2} {:.2}",
        s.load[0], s.load[1], s.load[2]
    );
    let _ = writeln!(o, "- Uptime: {}\n", fmt_duration_en(s.uptime));
}

/// A moment as it is written in a dossier: UTC, to the minute; empty for a timestamp no calendar
/// can hold.
pub fn system_zone() -> TimeZone {
    TimeZone::system()
}

/// A moment as it is written in a dossier: local time of `tz`, to the minute, with its offset
/// from UTC (`2026-12-18 14:03 (UTC+01:00)`); empty for a timestamp no calendar can hold.
pub(crate) fn when_local(ts: f64, tz: &TimeZone) -> String {
    let Ok(t) = jiff::Timestamp::from_second(ts as i64) else {
        return String::new();
    };
    let secs = tz.to_offset(t).seconds();
    let (sign, abs) = if secs < 0 { ('-', -secs) } else { ('+', secs) };
    format!(
        "{} (UTC{sign}{:02}:{:02})",
        tz.to_datetime(t).strftime("%Y-%m-%d %H:%M"),
        abs / 3600,
        abs % 3600 / 60
    )
}

pub(crate) fn when_utc(ts: f64) -> String {
    jiff::Timestamp::from_second(ts as i64)
        .map(|t| t.strftime("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

pub fn build(i: &ContextInput) -> String {
    let p = i.proc_;
    let mut o = String::new();

    let _ = writeln!(o, "# Process dossier (PID {})\n", p.pid);
    write_system(&mut o, i.system);
    let s = i.system;

    let _ = writeln!(o, "## Identity");
    let _ = writeln!(o, "- Name: {}", untrusted_block("process_name", &p.name));
    let _ = writeln!(
        o,
        "- Executable: {}",
        p.exe.as_deref().map_or_else(
            || "unknown".to_string(),
            |e| untrusted_block("executable_path", &safe_path(e))
        )
    );
    let _ = writeln!(
        o,
        "- Command line (secrets masked): {}",
        command_line_block(p)
    );
    // Only the system accounts are named; any other user name stays private.
    let user = match p.user.as_deref() {
        Some("root") => untrusted_block("account", "root"),
        Some("SYSTEM") => untrusted_block("account", "SYSTEM"),
        Some(_) => untrusted_block("account", "standard user"),
        None => "unknown".into(),
    };
    let _ = writeln!(o, "- Account: {user}");
    let _ = writeln!(
        o,
        "- State: {} ({})",
        state_label_en(p.state),
        p.state.letter()
    );
    let _ = writeln!(o, "- Run time: {}", fmt_duration_en(p.run_time));
    if let Some(t) = p.threads {
        let _ = writeln!(o, "- Threads: {t}");
    }
    let _ = writeln!(o);

    let _ = writeln!(o, "## Current resources");
    let _ = writeln!(o, "- CPU: {:.1} % of a core", p.cpu);
    let _ = writeln!(
        o,
        "- Resident memory: {} ({:.1} % of the RAM), virtual: {}",
        fmt_bytes_en(p.mem),
        if s.mem_total > 0 {
            p.mem as f64 * 100.0 / s.mem_total as f64
        } else {
            0.0
        },
        fmt_bytes_en(p.vmem)
    );
    let _ = writeln!(
        o,
        "- Disk: read {}, write {}\n",
        fmt_rate_en(p.read_bps),
        fmt_rate_en(p.write_bps)
    );

    if let Some(series) = i.series
        && let (Some(first), Some(last)) = (series.samples.front(), series.samples.back())
    {
        let span = last.ts - first.ts;
        let _ = writeln!(
            o,
            "## Recent history ({:.0} min, {} samples)",
            span / 60.0,
            series.samples.len()
        );
        let _ = writeln!(
            o,
            "- CPU average {:.1} %, max {:.1} %",
            series.avg_cpu(),
            series.max_cpu()
        );
        let _ = writeln!(
            o,
            "- Memory: start {}, end {}, max {}",
            fmt_bytes_en(first.mem),
            fmt_bytes_en(last.mem),
            fmt_bytes_en(series.max_mem())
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
                    fmt_bytes_en(x.mem)
                )
            })
            .collect();
        let _ = writeln!(o, "- Trend (CPU / memory): {}\n", pts.join("; "));
    }
    if let Some(n) = i.starts_24h {
        let _ = writeln!(o, "- Starts of this program over 24 h: {n}\n");
    }

    let _ = writeln!(o, "## Process tree");
    match i.parent {
        Some(pp) => {
            let _ = writeln!(o, "- Parent: {}", line_for(pp));
        }
        None => {
            let _ = writeln!(o, "- Parent: none or not accessible (PPID {:?})", p.ppid);
        }
    }
    let _ = writeln!(o, "- Direct children: {}", i.children.len());
    for c in i.children.iter().take(15) {
        let _ = writeln!(o, "  - {}", line_for(c));
    }
    let _ = writeln!(o);

    let _ = writeln!(o, "## Detected anomalies (heuristics)");
    if i.active_anomalies.is_empty() && i.past_anomalies.is_empty() {
        let _ = writeln!(o, "- None");
    }
    for a in &i.active_anomalies {
        let _ = writeln!(
            o,
            "- [active] {} - {}: {}",
            severity_label_en(a.severity),
            kind_label_en(a.kind),
            untrusted_block("anomaly_message", &a.message)
        );
    }
    for a in i.past_anomalies.iter().take(10) {
        let when = when_local(a.ts, i.tz);
        let _ = writeln!(
            o,
            "- [past {when}] {} - {}: {}",
            stored_severity_en(&a.severity),
            stored_kind_en(&a.kind),
            untrusted_block("anomaly_message", &a.message)
        );
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernelpulse_core::model::ProcState;

    fn worker() -> ProcInfo {
        ProcInfo {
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
        }
    }

    fn input<'a>(
        p: &'a ProcInfo,
        sys: &'a SystemStats,
        past: Vec<StoredAnomaly>,
        tz: &'a TimeZone,
    ) -> ContextInput<'a> {
        ContextInput {
            tz,
            proc_: p,
            parent: None,
            children: vec![],
            system: sys,
            series: None,
            active_anomalies: vec![],
            past_anomalies: past,
            starts_24h: None,
        }
    }

    fn fixed_zone(hours: i8) -> TimeZone {
        TimeZone::fixed(jiff::tz::offset(hours))
    }

    #[test]
    fn local_dates_carry_the_offset_in_winter_and_in_summer() {
        // 2026-12-18 13:03 UTC and 2026-07-18 12:03 UTC, as a zone of Paris would see them.
        assert_eq!(
            when_local(1_797_599_000.0, &fixed_zone(1)),
            "2026-12-18 14:03 (UTC+01:00)"
        );
        assert_eq!(
            when_local(1_784_376_180.0, &fixed_zone(2)),
            "2026-07-18 14:03 (UTC+02:00)"
        );
        assert_eq!(
            when_local(1_784_376_180.0, &TimeZone::UTC),
            "2026-07-18 12:03 (UTC+00:00)"
        );
        assert_eq!(when_local(f64::MAX, &fixed_zone(1)), "");
    }

    #[test]
    fn context_contains_no_secret() {
        let p = worker();
        let sys = SystemStats::default();
        let ctx = build(&input(&p, &sys, vec![], &TimeZone::UTC));
        assert!(!ctx.contains("s3cr3t"));
        assert!(!ctx.contains("alice"));
        assert!(ctx.contains("worker"));
    }

    #[test]
    fn past_anomaly_date_is_local_with_offset_and_minute_resolution() {
        // Pins the exact text (it is part of the dossier sent to the provider): 22:13 UTC is 23:13 at
        // +01:00, and an
        // empty date for a timestamp no calendar can hold.
        let p = worker();
        let sys = SystemStats::default();
        let past = |ts: f64| StoredAnomaly {
            ts,
            pid: 7,
            name: "worker".into(),
            kind: "k".into(),
            severity: "s".into(),
            message: "m".into(),
        };
        let ctx = build(&input(
            &p,
            &sys,
            vec![past(1_700_000_000.0), past(-1.0), past(f64::MAX)],
            &fixed_zone(1),
        ));
        assert!(
            ctx.contains("- [past 2023-11-14 23:13 (UTC+01:00)] "),
            "{ctx}"
        );
        assert!(
            ctx.contains("- [past 1970-01-01 00:59 (UTC+01:00)] "),
            "{ctx}"
        );
        assert!(ctx.contains("- [past ] "), "{ctx}");
    }

    #[test]
    fn past_anomalies_print_readable_labels_not_keys() {
        let p = ProcInfo {
            cmd: vec![],
            exe: None,
            user: None,
            ..worker()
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
        let ctx = build(&input(
            &p,
            &sys,
            vec![
                past(
                    AnomalyKind::MemoryHog.label_key(),
                    Severity::Warning.label_key(),
                ),
                past("Legacy kind", "Legacy severity"),
            ],
            &TimeZone::UTC,
        ));
        assert!(!ctx.contains("problems."), "{ctx}");
        let message = untrusted_block("anomaly_message", "m");
        let expected = format!(
            "{} - {}: {message}",
            severity_label_en(Severity::Warning),
            kind_label_en(AnomalyKind::MemoryHog)
        );
        assert!(ctx.contains(&expected), "{ctx}");
        // Legacy plain text comes from the database: it is fenced like any other data.
        let legacy = format!(
            "{} - {}: {message}",
            untrusted_block("anomaly_severity", "Legacy severity"),
            untrusted_block("anomaly_kind", "Legacy kind")
        );
        assert!(ctx.contains(&legacy), "{ctx}");
    }
}
