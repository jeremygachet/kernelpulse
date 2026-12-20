//! Dossier of one alert, made from the history alone: its process may be gone.
//!
//! It holds the alert, what the program did around it (starts and exits with lifetimes and
//! parent, command lines grouped by shape), the other alerts of the program nearby and, when
//! the local analysis knows it, what is usual for the program. About 2 000 tokens at most.
//!
//! Privacy is the point of this dossier: it carries no user name, no personal folder, no host
//! name and no environment. Every value copied from the computer goes through [`private_text`]
//! (personal folders, host names in URLs, UNC paths, `user@host`, host options and addresses,
//! `NAME=value` assignments, the words that name the user and this computer), command lines
//! first through the same masking of secrets as the history. Host names that appear as bare
//! words are the one thing this cannot find. Then the value is cut and fenced as data.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::net::{IpAddr, SocketAddr};

use jiff::tz::TimeZone;
use kernelpulse_core::history::store::{StoredAnomaly, StoredEventCmd};
use kernelpulse_core::insights::{MIN_RELIABLE_MINUTES, UsualRange};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{SystemStats, fmt_bytes};
use kernelpulse_core::redact::{redact_for_storage, redact_home};

use crate::context::{stored_kind_en, stored_severity_en, untrusted_block, write_system};
use crate::subject::AlertRef;

/// Most events read from the history for one dossier.
pub const EVENT_LIMIT: usize = 500;
/// Most alerts of the program read from the history for one dossier.
pub const NEIGHBOUR_LIMIT: usize = 100;
/// How far before the alert the starts and exits are looked at (seconds).
const BEFORE_SECS: f64 = 24.0 * 3_600.0;
/// How far after the alert the starts and exits are looked at (seconds).
const AFTER_SECS: f64 = 3_600.0;
/// How far from the alert another alert of the program counts as a neighbour (seconds).
const NEIGHBOUR_SECS: f64 = 30.0 * 60.0;

const MAX_SHAPES: usize = 5;
const MAX_LATEST: usize = 8;
const MAX_NEIGHBOURS: usize = 5;
const MAX_PARENTS: usize = 5;
const NAME_CHARS: usize = 60;
const MESSAGE_CHARS: usize = 160;
const SHAPE_CHARS: usize = 240;

/// The time span of the history the starts and exits are read from, around the alert.
pub fn event_window(alert_ts: f64) -> (f64, f64) {
    (alert_ts - BEFORE_SECS, alert_ts + AFTER_SECS)
}

/// The time span the neighbouring alerts are read from, around the alert.
pub fn neighbour_window(alert_ts: f64) -> (f64, f64) {
    (alert_ts - NEIGHBOUR_SECS, alert_ts + NEIGHBOUR_SECS)
}

/// Whether the program of the alert runs now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Presence {
    /// Instances of the program in the live list.
    Running { instances: usize },
    /// None is running; the last exit the history holds, when it holds one.
    Gone { last_exit: Option<f64> },
}

/// What the dossier of an alert is made from.
pub struct AlertInput<'a> {
    pub alert: &'a AlertRef,
    pub system: &'a SystemStats,
    /// Starts and exits of the program read from the history, in any order.
    pub events: Vec<StoredEventCmd>,
    /// Alerts of the program read from the history, in any order; the alert itself is among them
    /// when the history has it.
    pub neighbours: Vec<StoredAnomaly>,
    pub presence: Presence,
    /// What the local analysis knows as usual for the program, when it has been computed.
    pub usual: Option<UsualRange>,
    /// The local analysis is switched off: the dossier says that the range is not computed.
    pub analysis_off: bool,
    /// The zone the times are written in: the local one, with its offset.
    pub zone: TimeZone,
    /// Words that name the user and this computer: they are replaced wherever they appear.
    pub private_words: Vec<String>,
}

impl<'a> AlertInput<'a> {
    /// A dossier of the alert alone: no history, the local time zone, nothing private known.
    pub fn new(alert: &'a AlertRef, system: &'a SystemStats) -> Self {
        Self {
            alert,
            system,
            events: Vec::new(),
            neighbours: Vec::new(),
            presence: Presence::Gone { last_exit: None },
            usual: None,
            analysis_off: false,
            zone: TimeZone::system(),
            private_words: Vec::new(),
        }
    }
}

/// The words that name the user and this computer, read from the environment (injected) and the
/// system figures. The accounts every machine has (`root`, `SYSTEM`) are not private.
pub fn private_words(system: &SystemStats, env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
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
    .chain([system.host_name.clone()])
    .map(|w| w.trim().to_string())
    .filter(|w| !w.eq_ignore_ascii_case("root") && !w.eq_ignore_ascii_case("system"))
    .collect();
    words.sort();
    words.dedup();
    words
}

/// The dossier: the system, the alert, what the program did around it, its command lines, the
/// alerts near it and what is usual for it.
pub fn build(i: &AlertInput) -> String {
    let a = i.alert;
    let cx = Cx {
        zone: &i.zone,
        words: &i.private_words,
    };
    let mut o = String::new();
    let _ = writeln!(o, "# Alert dossier\n");
    write_system(&mut o, i.system);

    let stored = i
        .neighbours
        .iter()
        .find(|n| (n.ts - a.ts).abs() < 0.001 && n.pid == i64::from(a.pid) && n.kind == a.kind);
    let _ = writeln!(o, "## Alert");
    let _ = writeln!(o, "- Kind: {}", stored_kind_en(&a.kind));
    match stored {
        Some(s) => {
            let _ = writeln!(o, "- Severity: {}", stored_severity_en(&s.severity));
            let _ = writeln!(
                o,
                "- Message: {}",
                cx.data("anomaly_message", &s.message, MESSAGE_CHARS)
            );
        }
        None => {
            let _ = writeln!(
                o,
                "- Severity and message: not in the history yet (it is written a few minutes late)"
            );
        }
    }
    let _ = writeln!(
        o,
        "- Program: {}",
        cx.data("process_name", &a.name, NAME_CHARS)
    );
    if a.pid == 0 {
        let _ = writeln!(o, "- Process: no single process is tied to this alert");
    } else {
        let _ = writeln!(o, "- Process: PID {}", a.pid);
    }
    let _ = writeln!(o, "- Raised: {}", cx.when(a.ts));
    match i.presence {
        Presence::Running { instances } => {
            let _ = writeln!(
                o,
                "- Now: still running ({instances} {})",
                plural(instances, "instance", "instances")
            );
        }
        Presence::Gone {
            last_exit: Some(ts),
        } => {
            let _ = writeln!(
                o,
                "- Now: no longer running; last exit recorded {}",
                cx.when(ts)
            );
        }
        Presence::Gone { last_exit: None } => {
            let _ = writeln!(o, "- Now: no longer running; no exit recorded");
        }
    }
    let _ = writeln!(o);

    write_events(&mut o, i, &cx);
    write_neighbours(&mut o, i, &cx);
    if let Some(usual) = &i.usual {
        write_usual(&mut o, usual);
    } else if i.analysis_off {
        let _ = writeln!(o, "## Usual use of this program");
        let _ = writeln!(o, "- Not computed: the local analysis is switched off.");
    }
    o
}

/// What the writers share: the zone and the private words.
struct Cx<'a> {
    zone: &'a TimeZone,
    words: &'a [String],
}

impl Cx<'_> {
    /// A moment in the local zone, to the minute, with its offset.
    fn when(&self, ts: f64) -> String {
        jiff::Timestamp::from_second(ts as i64)
            .map(|t| {
                t.to_zoned_datetime(self.zone.clone())
                    .strftime("%Y-%m-%d %H:%M %:z")
                    .to_string()
            })
            .unwrap_or_default()
    }

    /// A value copied from the computer: private parts replaced, cut, fenced.
    fn data(&self, kind: &str, value: &str, max: usize) -> String {
        untrusted_block(kind, &clip(&private_text(value, self.words), max))
    }

    /// The command line of an event as its shape, fenced.
    fn shape(&self, cmd: &str) -> String {
        let masked = private_text(&redact_for_storage(cmd), self.words);
        clip(&shape_of(&masked), SHAPE_CHARS)
    }
}

fn write_events(o: &mut String, i: &AlertInput, cx: &Cx) {
    let a = i.alert;
    let (from, to) = event_window(a.ts);
    let mut events: Vec<&StoredEventCmd> = i
        .events
        .iter()
        .filter(|e| e.event.ts >= from && e.event.ts <= to)
        .filter(|e| matches!(e.event.kind.as_str(), "start" | "exit"))
        .collect();
    events.sort_by(|x, y| y.event.ts.total_cmp(&x.event.ts));
    let _ = writeln!(
        o,
        "## Starts and exits (24 h before to 1 h after the alert)"
    );
    if events.is_empty() {
        let _ = writeln!(o, "- None recorded for this program\n");
        return;
    }
    let starts = events.iter().filter(|e| e.event.kind == "start").count();
    let exits = events.len() - starts;
    let _ = writeln!(
        o,
        "- {starts} {}, {exits} {}{}",
        plural(starts, "start", "starts"),
        plural(exits, "exit", "exits"),
        if i.events.len() >= EVENT_LIMIT {
            " (only the newest were read)"
        } else {
            ""
        }
    );
    let mut lifetimes: Vec<f64> = events
        .iter()
        .filter(|e| {
            e.event.kind == "exit" && e.event.lifetime.is_finite() && e.event.lifetime >= 0.0
        })
        .map(|e| e.event.lifetime)
        .collect();
    lifetimes.sort_by(f64::total_cmp);
    if let (Some(first), Some(last)) = (lifetimes.first(), lifetimes.last()) {
        let _ = writeln!(
            o,
            "- Lifetime of the exits: shortest {}, median {}, longest {}",
            span(*first),
            span(lifetimes[lifetimes.len() / 2]),
            span(*last)
        );
    }

    // Parent programs, most frequent first.
    let mut parents: Vec<(String, usize)> = Vec::new();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for e in events.iter().filter(|e| !e.event.parent.is_empty()) {
        match seen.get(e.event.parent.as_str()) {
            Some(&at) => parents[at].1 += 1,
            None => {
                seen.insert(e.event.parent.as_str(), parents.len());
                parents.push((e.event.parent.clone(), 1));
            }
        }
    }
    parents.sort_by_key(|p| std::cmp::Reverse(p.1));
    if !parents.is_empty() {
        let shown: Vec<String> = parents
            .iter()
            .take(MAX_PARENTS)
            .map(|(p, n)| format!("{} x {n}", cx.data("parent_program", p, NAME_CHARS)))
            .collect();
        let more = parents.len().saturating_sub(MAX_PARENTS);
        let _ = writeln!(
            o,
            "- Parent program: {}{}",
            shown.join(", "),
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        );
    }

    // The events closest to the alert, in time order.
    let mut near = events.clone();
    near.sort_by(|x, y| {
        (x.event.ts - a.ts)
            .abs()
            .total_cmp(&(y.event.ts - a.ts).abs())
    });
    near.truncate(MAX_LATEST);
    near.sort_by(|x, y| x.event.ts.total_cmp(&y.event.ts));
    let _ = writeln!(o, "- Closest to the alert:");
    for e in near {
        let parent = if e.event.parent.is_empty() {
            "parent unknown".to_string()
        } else {
            format!(
                "parent {}",
                cx.data("parent_program", &e.event.parent, NAME_CHARS)
            )
        };
        let what = if e.event.kind == "exit" {
            format!("exit after {}", span(e.event.lifetime))
        } else {
            "start".to_string()
        };
        let _ = writeln!(o, "  - {} {what}, {parent}", cx.when(e.event.ts));
    }
    let _ = writeln!(o);

    write_shapes(o, &events, cx);
}

/// The command lines of the starts (of the exits when no start has one), grouped by shape.
fn write_shapes(o: &mut String, events: &[&StoredEventCmd], cx: &Cx) {
    let with_cmd = |kind: &str| -> Vec<&str> {
        events
            .iter()
            .filter(|e| e.event.kind == kind && !e.cmd.is_empty())
            .map(|e| e.cmd.as_str())
            .collect()
    };
    let mut cmds = with_cmd("start");
    if cmds.is_empty() {
        cmds = with_cmd("exit");
    }
    if cmds.is_empty() {
        return;
    }
    let mut shapes: Vec<(String, usize)> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for cmd in cmds {
        let shape = cx.shape(cmd);
        match seen.get(&shape) {
            Some(&at) => shapes[at].1 += 1,
            None => {
                seen.insert(shape.clone(), shapes.len());
                shapes.push((shape, 1));
            }
        }
    }
    // Stable: equal counts keep the order of first sight.
    shapes.sort_by_key(|s| std::cmp::Reverse(s.1));
    let _ = writeln!(
        o,
        "## Command lines (secrets, personal folders and host names masked; grouped by shape)"
    );
    for (shape, n) in shapes.iter().take(MAX_SHAPES) {
        let _ = writeln!(o, "- x{n} {}", untrusted_block("command_line", shape));
    }
    let more = shapes.len().saturating_sub(MAX_SHAPES);
    if more > 0 {
        let _ = writeln!(o, "- and {more} more {}", plural(more, "shape", "shapes"));
    }
    let _ = writeln!(o);
}

fn write_neighbours(o: &mut String, i: &AlertInput, cx: &Cx) {
    let a = i.alert;
    let (from, to) = neighbour_window(a.ts);
    let mut near: Vec<&StoredAnomaly> = i
        .neighbours
        .iter()
        .filter(|n| n.ts >= from && n.ts <= to)
        .filter(|n| !((n.ts - a.ts).abs() < 0.001 && n.pid == i64::from(a.pid) && n.kind == a.kind))
        .collect();
    if near.is_empty() {
        return;
    }
    near.sort_by(|x, y| y.ts.total_cmp(&x.ts));
    let _ = writeln!(
        o,
        "## Other alerts of this program (within 30 minutes of this one)"
    );
    for n in near.iter().take(MAX_NEIGHBOURS) {
        let _ = writeln!(
            o,
            "- {}, {}, {}: {}",
            cx.when(n.ts),
            stored_severity_en(&n.severity),
            stored_kind_en(&n.kind),
            cx.data("anomaly_message", &n.message, MESSAGE_CHARS)
        );
    }
    let more = near.len().saturating_sub(MAX_NEIGHBOURS);
    if more > 0 {
        let _ = writeln!(o, "- and {more} more");
    }
    let _ = writeln!(o);
}

fn write_usual(o: &mut String, u: &UsualRange) {
    let _ = writeln!(o, "## Usual use of this program");
    if u.minutes < MIN_RELIABLE_MINUTES {
        let _ = writeln!(
            o,
            "- There is not enough history to say what is usual for this program ({} minutes).",
            u.minutes
        );
        return;
    }
    let mem = |b: u64| fmt_bytes(b, Lang::En);
    let _ = writeln!(
        o,
        "- Over {} {} of history: CPU median {:.1} %, 95th percentile {:.1} % of one core; \
         memory median {}, 95th percentile {}, largest {}; usually {} {} (95th percentile {}).",
        u.days,
        plural(u.days as usize, "day", "days"),
        u.cpu_p50,
        u.cpu_p95,
        mem(u.mem_p50),
        mem(u.mem_p95),
        mem(u.mem_max),
        u.instances_p50,
        plural(u.instances_p50 as usize, "instance", "instances"),
        u.instances_p95
    );
}

fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}

/// A duration the way a person says it: `40 s`, `12 min`, `3 h 5 min`, `2 d 4 h`.
fn span(secs: f64) -> String {
    let s = if secs.is_finite() && secs > 0.0 {
        secs as u64
    } else {
        0
    };
    match s {
        0..60 => format!("{s} s"),
        60..3_600 => format!("{} min", s / 60),
        3_600..86_400 => match (s % 3_600) / 60 {
            0 => format!("{} h", s / 3_600),
            m => format!("{} h {m} min", s / 3_600),
        },
        _ => match (s % 86_400) / 3_600 {
            0 => format!("{} d", s / 86_400),
            h => format!("{} d {h} h", s / 86_400),
        },
    }
}

/// The first `max` characters of `text`, with an ellipsis when something was cut.
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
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
                && !is_version_like(host)
                && !user.contains("://") =>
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
    if bare.parse::<IpAddr>().is_ok() || bare.parse::<SocketAddr>().is_ok() {
        format!("{prefix}<host>")
    } else {
        s.to_string()
    }
}

/// The command line with its figures and identifiers replaced (`--id=1234` becomes `--id=N`,
/// a hexadecimal identifier becomes `<id>`), so that thirty renderer processes make one line.
fn shape_of(cmd: &str) -> String {
    let chars: Vec<char> = cmd.chars().collect();
    let mut out = String::with_capacity(cmd.len());
    let mut at = 0;
    while at < chars.len() {
        if !chars[at].is_ascii_alphanumeric() {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        let start = at;
        while at < chars.len() && (chars[at].is_ascii_alphanumeric() || chars[at] == '-') {
            at += 1;
        }
        let run = &chars[start..at];
        let hex = run.len() >= 12
            && run.iter().all(|c| c.is_ascii_hexdigit() || *c == '-')
            && run.iter().any(char::is_ascii_digit);
        if hex {
            out.push_str("<id>");
            continue;
        }
        let mut in_digits = false;
        for c in run {
            if c.is_ascii_digit() {
                if !in_digits {
                    out.push('N');
                }
                in_digits = true;
            } else {
                in_digits = false;
                out.push(*c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_read_like_a_person_says_them() {
        assert_eq!(span(0.0), "0 s");
        assert_eq!(span(40.0), "40 s");
        assert_eq!(span(125.0), "2 min");
        assert_eq!(span(3_600.0), "1 h");
        assert_eq!(span(3_900.0), "1 h 5 min");
        assert_eq!(span(2.0 * 86_400.0 + 4.0 * 3_600.0), "2 d 4 h");
        assert_eq!(span(f64::NAN), "0 s");
        assert_eq!(span(-3.0), "0 s");
    }

    #[test]
    fn shapes_fold_figures_and_identifiers() {
        assert_eq!(shape_of("w --id=1234 --x=5"), "w --id=N --x=N");
        assert_eq!(shape_of("w 6f9619ff-8b86-d011-b42d-00c04fc964ff"), "w <id>");
        assert_eq!(shape_of("python3.11 -m app"), "pythonN.N -m app");
        assert_eq!(shape_of("abcdefabcdef"), "abcdefabcdef");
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
    fn a_share_loses_its_server_but_a_device_path_is_kept() {
        assert_eq!(hide_unc(r"\\srv\share\x"), r"\\<host>\share\x");
        assert_eq!(hide_unc(r"--p=\\srv\share"), r"--p=\\<host>\share");
        assert_eq!(hide_unc(r"\\?\C:\x"), r"\\?\C:\x");
        assert_eq!(hide_unc(r"C:\\Program"), r"C:\\Program");
    }
}
