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

use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};

use jiff::tz::TimeZone;
use kernelpulse_core::analyzer::Anomaly;
use kernelpulse_core::analyzer::{AnomalyKind, Severity};
use kernelpulse_core::history::ProcSeries;
use kernelpulse_core::history::store::StoredAnomaly;
use kernelpulse_core::insights::incidents::severity_of;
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
    /// Words that name the user and this computer ([`private_words`]): they are replaced
    /// wherever they appear in a value copied from the computer.
    pub private_words: Vec<String>,
}

/// A value copied from the computer as a data block: personal folders, host names and the
/// private words replaced ([`private_text`]) before the value is flattened, cut and fenced, so
/// that the cut cannot leave half a name.
pub(crate) fn private_block(kind: &str, value: &str, words: &[String]) -> String {
    untrusted_block(kind, &private_text(value, words))
}

/// The command line with secrets masked first, then everything private replaced, as one string.
fn command_line(p: &ProcInfo, words: &[String]) -> String {
    private_text(&redact_args(&p.cmd).join(" "), words)
}

/// The command line as a data block, or a fixed word when there is none.
pub(crate) fn command_line_block(p: &ProcInfo, words: &[String]) -> String {
    let cmd = command_line(p, words);
    if cmd.is_empty() {
        "unknown".into()
    } else {
        untrusted_block_max("command_line", &cmd, MAX_COMMAND_LINE_CHARS)
    }
}

fn line_for(p: &ProcInfo, words: &[String]) -> String {
    format!(
        "PID {}, name {}, CPU {:.1} %, memory {}, command line {}",
        p.pid,
        private_block("process_name", &p.name, words),
        p.cpu,
        fmt_bytes_en(p.mem),
        command_line_block(p, words)
    )
}

/// Whether the figures of `s` come from a live sample. Before the first one the system is
/// `SystemStats::default()`: no time and no memory, which is not a machine with none.
pub fn system_measured(s: &SystemStats) -> bool {
    s.ts > 0.0 && s.mem_total > 0
}

/// The "System" section every dossier opens with. Without a live sample it says so and prints no
/// figure: a zero nobody measured must not read as a measure.
pub(crate) fn write_system(o: &mut String, s: &SystemStats) {
    let _ = writeln!(o, "## System");
    let os = if s.os_name.is_empty() {
        std::env::consts::OS
    } else {
        &s.os_name
    };
    let _ = writeln!(o, "- OS: {}", untrusted_block("os_name", os));
    if !system_measured(s) {
        let _ = writeln!(o, "- System: not measured (no live sample yet)\n");
        return;
    }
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

pub fn build(i: &ContextInput) -> String {
    let p = i.proc_;
    let mut o = String::new();

    let _ = writeln!(o, "# Process dossier (PID {})\n", p.pid);
    write_system(&mut o, i.system);
    let s = i.system;

    let _ = writeln!(o, "## Identity");
    let words = &i.private_words;
    let _ = writeln!(
        o,
        "- Name: {}",
        private_block("process_name", &p.name, words)
    );
    let _ = writeln!(
        o,
        "- Executable: {}",
        p.exe.as_deref().map_or_else(
            || "unknown".to_string(),
            |e| private_block("executable_path", e, words)
        )
    );
    let _ = writeln!(
        o,
        "- Command line (secrets masked): {}",
        command_line_block(p, words)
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
            let _ = writeln!(o, "- Parent: {}", line_for(pp, words));
        }
        None => {
            let _ = writeln!(o, "- Parent: none or not accessible (PPID {:?})", p.ppid);
        }
    }
    let _ = writeln!(o, "- Direct children: {}", i.children.len());
    for c in i.children.iter().take(15) {
        let _ = writeln!(o, "  - {}", line_for(c, words));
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
            private_block("anomaly_message", &a.message, words)
        );
    }
    for a in one_row_per_alert(&i.past_anomalies).into_iter().take(10) {
        let when = when_local(a.ts, i.tz);
        let _ = writeln!(
            o,
            "- [past {when}] {} - {}: {}",
            stored_severity_en(&a.severity),
            stored_kind_en(&a.kind),
            private_block("anomaly_message", &a.message, words)
        );
    }
    o
}

/// The stored alerts with each alert once, in the order they came. The triage can lower an alert
/// and a later escalation write it again: two rows with the same time, process and kind, of which
/// the highest severity stands.
pub(crate) fn one_row_per_alert(rows: &[StoredAnomaly]) -> Vec<&StoredAnomaly> {
    let mut out: Vec<&StoredAnomaly> = Vec::with_capacity(rows.len());
    let mut at: HashMap<(u64, i64, &str), usize> = HashMap::new();
    for row in rows {
        match at.get(&(row.ts.to_bits(), row.pid, row.kind.as_str())) {
            Some(&i) => {
                if severity_of(&row.severity) > severity_of(&out[i].severity) {
                    out[i] = row;
                }
            }
            None => {
                at.insert((row.ts.to_bits(), row.pid, row.kind.as_str()), out.len());
                out.push(row);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Privacy

/// A value copied from the computer with everything private replaced (see the module comment).
pub fn private_text(text: &str, words: &[String]) -> String {
    // The private words go first: `redact_home` would cut a name with a space in two.
    hide_hosts(&redact_home(&scrub_words(text, words)))
}

/// Replaces every whole-word, letter-case-insensitive occurrence of each private word. A word
/// of fewer than three characters is ignored: it would eat other words.
fn scrub_words(text: &str, words: &[String]) -> String {
    // A name made of several words ("Jane Doe") is also private word by word.
    let mut words: Vec<&str> = words
        .iter()
        .flat_map(|w| std::iter::once(w.as_str()).chain(w.split_whitespace()))
        .map(str::trim)
        .filter(|w| w.chars().count() >= 3)
        .collect();
    // The longest first, so that "Jane Doe" goes before "Jane".
    words.sort_by_key(|w| std::cmp::Reverse(w.len()));
    let mut out = text.to_string();
    for word in words {
        out = replace_word(&out, word, "<private>");
    }
    out
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let (hay, needle) = (text.as_bytes(), word.as_bytes());
    let word_char = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut out = String::with_capacity(text.len());
    let (mut at, mut copied) = (0, 0);
    while at + needle.len() <= hay.len() {
        // The bytes of a non-ASCII letter only match themselves, so a match starts and ends on
        // a character boundary.
        if hay[at..at + needle.len()].eq_ignore_ascii_case(needle)
            && !word_char(text[..at].chars().next_back())
            && !word_char(text[at + needle.len()..].chars().next())
        {
            out.push_str(&text[copied..at]);
            out.push_str(with);
            at += needle.len();
            copied = at;
        } else {
            at += 1;
        }
    }
    out.push_str(&text[copied..]);
    out
}

/// Options whose value names a machine.
const HOST_OPTIONS: &[&str] = &[
    "host",
    "hostname",
    "server",
    "computer",
    "computername",
    "domain",
    "proxy",
    "proxy-server",
    "remote",
    "node",
    "endpoint",
    "address",
    "ip",
    "bind",
    "connect",
];

/// Versions and tags that follow an `@` in package names (`pkg@latest`, `pkg@1.2.3`).
fn is_version_like(after_at: &str) -> bool {
    let a = after_at.trim_start_matches(['^', '~', 'v']);
    a.starts_with(|c: char| c.is_ascii_digit())
        || matches!(a, "latest" | "next" | "beta" | "alpha" | "canary" | "lts")
}

/// Replaces the host names in a text, token by token: URLs, UNC paths, `user@host`, the value
/// of host options, network addresses, and the value of `NAME=value` environment assignments.
fn hide_hosts(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut mask_next = false;
    for token in text.split_whitespace() {
        if std::mem::take(&mut mask_next) {
            out.push("<host>".into());
            continue;
        }
        let (masked, wants_value) = hide_host_in_token(token);
        mask_next = wants_value;
        out.push(masked);
    }
    out.join(" ")
}

/// The token with its host masked, and whether the next token is the value of a host option.
fn hide_host_in_token(token: &str) -> (String, bool) {
    // An option: `--host=x`, `/computer:x`, or `--host` alone (its value is the next token).
    if token.starts_with(['-', '/']) {
        let (flag, value) = match token.find(['=', ':']) {
            Some(at) => (&token[..at], Some(&token[at..])),
            None => (token, None),
        };
        let name = flag
            .trim_start_matches(['-', '/'])
            .to_ascii_lowercase()
            .replace('_', "-");
        if HOST_OPTIONS.contains(&name.as_str()) {
            return match value {
                Some(sep) => (format!("{flag}{}<host>", &sep[..1]), false),
                None => (token.to_string(), true),
            };
        }
    }
    // `NAME=value`: the environment is not part of the dossier.
    if let Some((name, _)) = token.split_once('=')
        && name.len() >= 2
        && name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
        return (format!("{name}=<value>"), false);
    }
    let token = hide_urls(token);
    let token = hide_unc(&token);
    (hide_address(&hide_user_at_host(&token)), false)
}

/// `scheme://user@host:port/path` becomes `scheme://<user>@<host>/path`.
fn hide_urls(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail
            .find(['/', '?', '#', '"', '\'', '\\'])
            .unwrap_or(tail.len());
        let authority = &tail[..end];
        if authority.is_empty() {
            // `file:///path`: no host.
        } else {
            if authority.contains('@') {
                out.push_str("<user>@");
            }
            out.push_str("<host>");
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// `\\server\share` becomes `\\<host>\share`, also after an `=` or a quote.
fn hide_unc(s: &str) -> String {
    let (prefix, body) = s.split_at(s.rfind('=').map_or(0, |at| at + 1));
    let (quote, path) = body.split_at(body.len() - body.trim_start_matches(['"', '\'']).len());
    let Some(tail) = path.strip_prefix("\\\\") else {
        return s.to_string();
    };
    let end = tail.find(['\\', '/']).unwrap_or(tail.len());
    // `\\?\C:\...` and `\\.\pipe\...` name no server.
    if matches!(&tail[..end], "" | "?" | ".") {
        return s.to_string();
    }
    format!("{prefix}{quote}\\\\<host>{}", &tail[end..])
}

/// `alice@build.example.org` becomes `<user>@<host>` (not `pkg@1.2.3`).
fn hide_user_at_host(s: &str) -> String {
    let (prefix, body) = match s.rfind('=') {
        Some(at) => s.split_at(at + 1),
        None => ("", s),
    };
    match body.split_once('@') {
        Some((user, host))
            if !user.is_empty()
                && !host.is_empty()
                && !host.contains('@')
                && !user.contains("://")
                && {
                    // `host:/path` (scp): the host is what comes before the first `:` or `/`.
                    let name = host.split([':', '/']).next().unwrap_or(host);
                    !is_version_like(name) || is_address(name)
                } =>
        {
            format!("{prefix}<user>@<host>")
        }
        _ => s.to_string(),
    }
}

/// An IP address, with or without a port, alone or after an `=`.
fn hide_address(s: &str) -> String {
    let (prefix, body) = match s.rfind('=') {
        Some(at) => s.split_at(at + 1),
        None => ("", s),
    };
    let bare = body.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | '(' | ')'));
    if is_address(bare) {
        format!("{prefix}<host>")
    } else {
        s.to_string()
    }
}

/// A network address, with or without a port (`10.0.0.5` is one, `1.2.3` is a version).
fn is_address(s: &str) -> bool {
    s.parse::<IpAddr>().is_ok() || s.parse::<SocketAddr>().is_ok()
}

/// The words that name the user and this computer, read from the environment (injected) and the
/// system figures: the account, the domain, the host, and the name of the profile folder (which
/// can have a space, differ from the account and sit anywhere, not only under `Users`). The
/// accounts every machine has (`root`, `SYSTEM`) are not private.
pub fn private_words(system: &SystemStats, env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let folder = |var: &str| {
        env(var).and_then(|path| {
            path.rsplit(['/', '\\'])
                .find(|part| !part.is_empty())
                .map(str::to_string)
        })
    };
    let mut words: Vec<String> = [
        "USERNAME",
        "USER",
        "LOGNAME",
        "USERDOMAIN",
        "COMPUTERNAME",
        "HOSTNAME",
    ]
    .iter()
    .filter_map(|k| env(k))
    .chain(["USERPROFILE", "HOME"].iter().filter_map(|k| folder(k)))
    .chain([system.host_name.clone()])
    .map(|w| w.trim().to_string())
    .filter(|w| {
        !w.is_empty() && !w.eq_ignore_ascii_case("root") && !w.eq_ignore_ascii_case("system")
    })
    .collect();
    words.sort();
    words.dedup();
    words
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
            private_words: Vec::new(),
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

    #[test]
    fn a_word_is_replaced_whole_and_without_regard_to_case() {
        let w = |s: &str| vec![s.to_string()];
        assert_eq!(
            scrub_words("Alice alice-pc xalice alicex", &w("alice")),
            "<private> <private>-pc xalice alicex"
        );
        assert_eq!(
            scrub_words("Zo\u{eb} Durand's", &w("zo\u{eb} durand")),
            "<private>'s"
        );
    }

    #[test]
    fn a_profile_folder_with_a_space_leaks_no_part_of_the_name_on_forward_slash_paths() {
        let words = vec!["Zo\u{eb} Durand".to_string(), "ZOE-PC".to_string()];
        for text in [
            "node C:/Users/Zo\u{eb} Durand/work/app.js",
            "node \"C:/Users/Zo\u{eb} Durand/work/app.js\" --x",
            "--user-data-dir=C:/Users/Zo\u{eb} Durand/AppData/x",
            "/mnt/c/Users/Zo\u{eb} Durand/work",
            "C:\\Users\\Zo\u{eb} Durand\\work",
            "built by Durand on ZOE-PC",
        ] {
            let out = private_text(text, &words);
            assert!(
                !out.contains("Durand") && !out.contains("Zo\u{eb}") && !out.contains("ZOE"),
                "{text} -> {out}"
            );
        }
        // A user name that is not the folder name: the folder is still hidden whole.
        let out = private_text("C:/Users/Alice Martin/x", &["amartin".to_string()]);
        assert_eq!(out, "C:/Users/<user>/x");
    }

    #[test]
    fn a_remote_copy_loses_its_account_and_address_but_a_version_is_kept() {
        for text in [
            "scp f.txt deploy@192.168.1.5:/srv/x",
            "scp deploy@192.168.1.5:22 .",
            "rsync -a deploy@10.0.0.7/x .",
        ] {
            let out = private_text(text, &[]);
            assert!(
                !out.contains("deploy") && !out.contains("192.168") && !out.contains("10.0.0"),
                "{text} -> {out}"
            );
        }
        assert_eq!(private_text("npx pkg@1.2.3:x", &[]), "npx pkg@1.2.3:x");
        assert_eq!(private_text("npx pkg@latest", &[]), "npx pkg@latest");
    }

    #[test]
    fn a_share_loses_its_server_but_a_device_path_is_kept() {
        assert_eq!(hide_unc(r"\\srv\share\x"), r"\\<host>\share\x");
        assert_eq!(hide_unc(r"--p=\\srv\share"), r"--p=\\<host>\share");
        assert_eq!(hide_unc(r"\\?\C:\x"), r"\\?\C:\x");
        assert_eq!(hide_unc(r"C:\\Program"), r"C:\\Program");
    }
}
