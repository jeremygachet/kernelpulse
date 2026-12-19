//! Alerts that belong together: one incident groups the alerts of the same program (or of
//! programs started by the same parent) that follow each other closely.

use std::collections::{BTreeSet, HashMap};

use crate::analyzer::{AnomalyKind, Severity};
use crate::history::store::StoredAnomaly;

/// Programs listed by one incident at most (the alert count stays exact).
pub const MAX_PROGRAMS: usize = 10;

/// Two alerts at least this far apart (s) never belong to the same incident.
pub const DEFAULT_GAP_SECS: f64 = 600.0;

/// Start of the text of a cause found by [`group`].
const RESTARTED_BY: &str = "restarted by ";

/// A group of alerts close in time, with what they have in common.
#[derive(Debug, Clone, PartialEq)]
pub struct Incident {
    /// First and last alert (Unix seconds).
    pub from: f64,
    pub to: f64,
    /// Programs concerned, without duplicates, sorted, at most [`MAX_PROGRAMS`].
    pub programs: Vec<String>,
    /// Kinds of alert met, without duplicates, in the display order of the kinds.
    pub kinds: Vec<AnomalyKind>,
    pub max_severity: Severity,
    /// Number of alerts grouped.
    pub alerts: usize,
    /// Probable cause when the history gives one ("restarted by X"), never a verdict.
    pub cause: Option<String>,
}

impl Incident {
    /// The parent named by the cause, to show it in the language of the interface.
    pub fn restarting_parent(&self) -> Option<&str> {
        self.cause.as_deref()?.strip_prefix(RESTARTED_BY)
    }
}

/// An incident while it is built: the sets the match is made on.
struct Open {
    from: f64,
    last: f64,
    programs: BTreeSet<String>,
    parents: BTreeSet<String>,
    kinds: BTreeSet<usize>,
    max_severity: Severity,
    alerts: usize,
    /// Parents of the programs, without the program itself, for the cause.
    outer_parents: BTreeSet<String>,
}

/// The kind a stored alert carries (its catalog key), `None` for a key this version does not know.
pub fn kind_of(key: &str) -> Option<AnomalyKind> {
    AnomalyKind::ALL
        .iter()
        .copied()
        .find(|k| k.label_key() == key)
}

/// The severity a stored alert carries; an unknown key counts as information.
pub fn severity_of(key: &str) -> Severity {
    [Severity::Critical, Severity::Warning]
        .into_iter()
        .find(|s| s.label_key() == key)
        .unwrap_or(Severity::Info)
}

impl Open {
    fn matches(&self, program: &str, parent: Option<&str>) -> bool {
        self.programs.contains(program) || parent.is_some_and(|p| self.parents.contains(p))
    }

    fn add(&mut self, a: &StoredAnomaly, parent: Option<&str>) {
        self.last = a.ts;
        self.alerts += 1;
        self.programs.insert(a.name.clone());
        if let Some(p) = parent {
            self.parents.insert(p.to_string());
            if p != a.name {
                self.outer_parents.insert(p.to_string());
            }
        }
        if let Some(i) =
            kind_of(&a.kind).and_then(|k| AnomalyKind::ALL.iter().position(|x| *x == k))
        {
            self.kinds.insert(i);
        }
        self.max_severity = self.max_severity.max(severity_of(&a.severity));
    }

    fn merge(&mut self, other: Open) {
        self.from = self.from.min(other.from);
        self.last = self.last.max(other.last);
        self.alerts += other.alerts;
        self.max_severity = self.max_severity.max(other.max_severity);
        self.programs.extend(other.programs);
        self.parents.extend(other.parents);
        self.outer_parents.extend(other.outer_parents);
        self.kinds.extend(other.kinds);
    }

    fn finish(self) -> Incident {
        let kinds: Vec<_> = self.kinds.iter().map(|&i| AnomalyKind::ALL[i]).collect();
        // Restarts are what a parent explains; a leak or a busy loop is not "restarted by".
        let cause = match (
            kinds.contains(&AnomalyKind::CrashLoop),
            self.outer_parents.len(),
        ) {
            (true, 1) => self
                .outer_parents
                .iter()
                .next()
                .map(|p| format!("{RESTARTED_BY}{p}")),
            _ => None,
        };
        Incident {
            from: self.from,
            to: self.last,
            programs: self.programs.into_iter().take(MAX_PROGRAMS).collect(),
            kinds,
            max_severity: self.max_severity,
            alerts: self.alerts,
            cause,
        }
    }
}

/// Groups `anoms` into incidents, oldest first. An alert joins the incidents whose last alert is
/// less than `gap_secs` before it and that share its program or its parent (`parents` answers
/// with the parent program, `None` when unknown: old rows, then only proximity and the program
/// count). An alert that ties two incidents merges them. Pure and deterministic: the order of
/// `anoms` does not matter.
pub fn group(
    anoms: &[StoredAnomaly],
    parents: &dyn Fn(&str) -> Option<String>,
    gap_secs: f64,
) -> Vec<Incident> {
    let mut sorted: Vec<&StoredAnomaly> = anoms.iter().collect();
    sorted.sort_by(|a, b| {
        a.ts.total_cmp(&b.ts)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    // Looked up once per program, not once per alert.
    let mut known: HashMap<&str, Option<String>> = HashMap::new();
    let mut open: Vec<Open> = Vec::new();
    let mut done: Vec<Incident> = Vec::new();
    for a in sorted {
        let parent = known
            .entry(a.name.as_str())
            .or_insert_with(|| parents(&a.name).filter(|p| !p.is_empty()))
            .as_deref();
        let (still, closed): (Vec<_>, Vec<_>) =
            open.drain(..).partition(|o| a.ts - o.last < gap_secs);
        done.extend(closed.into_iter().map(Open::finish));
        open = still;
        let mut hits = (0..open.len()).filter(|&i| open[i].matches(&a.name, parent));
        match hits.next() {
            None => {
                let mut o = Open {
                    from: a.ts,
                    last: a.ts,
                    programs: BTreeSet::new(),
                    parents: BTreeSet::new(),
                    kinds: BTreeSet::new(),
                    max_severity: Severity::Info,
                    alerts: 0,
                    outer_parents: BTreeSet::new(),
                };
                o.add(a, parent);
                open.push(o);
            }
            Some(first) => {
                let others: Vec<usize> = hits.collect();
                for &i in others.iter().rev() {
                    let o = open.remove(i);
                    open[first].merge(o);
                }
                open[first].add(a, parent);
            }
        }
    }
    done.extend(open.into_iter().map(Open::finish));
    done.sort_by(|a, b| {
        a.from
            .total_cmp(&b.from)
            .then_with(|| a.programs.cmp(&b.programs))
    });
    done
}
