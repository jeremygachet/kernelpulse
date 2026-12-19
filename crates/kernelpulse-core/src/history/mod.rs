//! History: in-memory ring buffer (graphs, detection) + persistent SQLite storage.

pub mod apps;
pub mod buffer;
pub mod curve;
pub mod known_exe;
pub mod meta;
pub mod purge;
pub mod rollup;
pub mod schema;
pub mod store;
pub mod summary;
pub mod usage;

use std::collections::{HashMap, VecDeque};

use crate::model::{Pid, ProcEvent, ProcEventKind, ProcState, Snapshot};

/// Sample of a process.
#[derive(Debug, Clone, Copy)]
pub struct ProcSample {
    pub ts: f64,
    pub cpu: f32,
    pub mem: u64,
    pub read_bps: f64,
    pub write_bps: f64,
    pub state: ProcState,
    pub children: usize,
}

/// Time series of a process (identified by PID + start time to avoid
/// confusion when a PID is reused).
#[derive(Debug, Clone)]
pub struct ProcSeries {
    pub pid: Pid,
    pub name: String,
    /// Path of the executable, when the system reports it (it can be unreadable for a process
    /// of another user). Refreshed on every collection.
    pub exe: Option<String>,
    /// Parent process, when the system reports one. Refreshed on every collection (a process
    /// can be reparented).
    pub ppid: Option<Pid>,
    /// Name of the parent program when the process was first seen; empty when unknown. Kept for
    /// the exit event: the parent may be gone by then.
    pub parent: String,
    pub start_time: u64,
    pub first_seen: f64,
    pub last_seen: f64,
    pub samples: VecDeque<ProcSample>,
    pub alive: bool,
}

impl ProcSeries {
    pub fn cpu_points(&self) -> Vec<[f64; 2]> {
        self.samples.iter().map(|s| [s.ts, s.cpu as f64]).collect()
    }
    pub fn mem_points(&self) -> Vec<[f64; 2]> {
        self.samples.iter().map(|s| [s.ts, s.mem as f64]).collect()
    }
    pub fn io_points(&self) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
        (
            self.samples.iter().map(|s| [s.ts, s.read_bps]).collect(),
            self.samples.iter().map(|s| [s.ts, s.write_bps]).collect(),
        )
    }
    pub fn avg_cpu(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        self.samples.iter().map(|s| s.cpu).sum::<f32>() / self.samples.len() as f32
    }
    pub fn max_cpu(&self) -> f32 {
        self.samples.iter().map(|s| s.cpu).fold(0.0, f32::max)
    }
    pub fn max_mem(&self) -> u64 {
        self.samples.iter().map(|s| s.mem).max().unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SystemSample {
    pub ts: f64,
    pub cpu: f32,
    pub mem_used: u64,
    /// GPU use in percent; `None` when the machine had no source for it at that time.
    pub gpu: Option<f32>,
}

/// Smallest time step (s) between two samples that is always treated as a continuous series.
pub const MIN_GAP_SECS: f64 = 30.0;

/// Longest step (s) between two consecutive samples that still belongs to the same series, for
/// a given expected sampling interval: `max(3 x interval, 30 s)`. A longer step means the
/// machine slept or the collector was stopped.
pub fn gap_threshold(expected_interval_secs: f64) -> f64 {
    (3.0 * expected_interval_secs.max(0.0)).max(MIN_GAP_SECS)
}

/// In-memory history over a sliding window.
pub struct History {
    pub window_secs: f64,
    pub system: VecDeque<SystemSample>,
    pub procs: HashMap<Pid, ProcSeries>,
    /// Recent events (starts / stops), kept over the window.
    pub events: VecDeque<ProcEvent>,
    initialized: bool,
    /// Expected time between two samples (s); 0 until [`History::set_expected_interval`].
    expected_interval_secs: f64,
}

impl History {
    pub fn new(window_secs: f64) -> Self {
        Self {
            window_secs,
            system: VecDeque::new(),
            procs: HashMap::new(),
            events: VecDeque::new(),
            initialized: false,
            expected_interval_secs: 0.0,
        }
    }

    /// Tells the history how often samples are expected, which sets the gap detection
    /// threshold (see [`gap_threshold`]).
    pub fn set_expected_interval(&mut self, secs: f64) {
        self.expected_interval_secs = secs;
    }

    /// Drops every series and the system buffer when `ts` does not continue the previous
    /// sample: after a suspend, a stop of the collector or a clock step backwards, joining the
    /// samples before and after would invent a long sustained condition and absurd rates.
    /// Processes stay known (their identity and first-seen time are kept), only their samples go.
    fn break_on_gap(&mut self, ts: f64) {
        let Some(prev) = self.system.back().map(|s| s.ts) else {
            return;
        };
        let step = ts - prev;
        if step >= 0.0 && step <= gap_threshold(self.expected_interval_secs) {
            return;
        }
        self.system.clear();
        for s in self.procs.values_mut() {
            s.samples.clear();
        }
    }

    /// Integrates a new collection and returns the detected lifecycle events.
    pub fn push(&mut self, snap: &Snapshot) -> Vec<ProcEvent> {
        let ts = snap.system.ts;
        let mut new_events = Vec::new();

        self.break_on_gap(ts);
        self.system.push_back(SystemSample {
            ts,
            cpu: snap.system.cpu_total,
            mem_used: snap.system.mem_used,
            gpu: snap.extras.gpu.as_ref().map(|g| g.total_pct),
        });

        // Number of direct children per PID.
        let mut children: HashMap<Pid, usize> = HashMap::new();
        for p in &snap.processes {
            if let Some(pp) = p.ppid {
                *children.entry(pp).or_default() += 1;
            }
        }

        for s in self.procs.values_mut() {
            s.alive = false;
        }

        // Name of a parent program, from this snapshot. Built on the first use only: most
        // collections start no process.
        let mut names: Option<HashMap<Pid, &str>> = None;
        let mut parent_name = |ppid: Option<Pid>| -> String {
            let names = names.get_or_insert_with(|| {
                snap.processes
                    .iter()
                    .map(|p| (p.pid, p.name.as_str()))
                    .collect()
            });
            ppid.and_then(|pp| names.get(&pp))
                .map(|name| (*name).to_string())
                .unwrap_or_default()
        };

        for p in &snap.processes {
            let sample = ProcSample {
                ts,
                cpu: p.cpu,
                mem: p.mem,
                read_bps: p.read_bps,
                write_bps: p.write_bps,
                state: p.state,
                children: children.get(&p.pid).copied().unwrap_or(0),
            };
            let reused = self
                .procs
                .get(&p.pid)
                .is_some_and(|s| s.start_time != p.start_time);
            if reused {
                // Reused PID: the old process has ended.
                if let Some(old) = self.procs.remove(&p.pid) {
                    new_events.push(exit_event(&old, ts));
                }
            }
            let series = self.procs.entry(p.pid).or_insert_with(|| {
                let parent = parent_name(p.ppid);
                if self.initialized {
                    new_events.push(ProcEvent {
                        ts,
                        pid: p.pid,
                        name: p.name.clone(),
                        kind: ProcEventKind::Started,
                        lifetime: 0.0,
                        cmd: p.redacted_command_line(),
                        parent: parent.clone(),
                    });
                }
                ProcSeries {
                    pid: p.pid,
                    name: p.name.clone(),
                    exe: None,
                    ppid: p.ppid,
                    parent,
                    start_time: p.start_time,
                    first_seen: ts,
                    last_seen: ts,
                    samples: VecDeque::new(),
                    alive: true,
                }
            });
            series.alive = true;
            if p.exe.is_some() {
                series.exe.clone_from(&p.exe);
            }
            series.ppid = p.ppid;
            series.last_seen = ts;
            series.samples.push_back(sample);
        }

        // Processes that disappeared: end event, then removal.
        let dead: Vec<Pid> = self
            .procs
            .iter()
            .filter(|(_, s)| !s.alive)
            .map(|(pid, _)| *pid)
            .collect();
        for pid in dead {
            if let Some(old) = self.procs.remove(&pid) {
                new_events.push(exit_event(&old, ts));
            }
        }

        self.events.extend(new_events.iter().cloned());
        self.initialized = true;
        self.trim(ts);
        new_events
    }

    fn trim(&mut self, now: f64) {
        let cutoff = now - self.window_secs;
        while self.system.front().is_some_and(|s| s.ts < cutoff) {
            self.system.pop_front();
        }
        while self.events.front().is_some_and(|e| e.ts < cutoff) {
            self.events.pop_front();
        }
        for s in self.procs.values_mut() {
            while s.samples.front().is_some_and(|x| x.ts < cutoff) {
                s.samples.pop_front();
            }
        }
    }

    /// The GPU curve over the window: `[time - origin, %]` for the samples that measured it.
    pub fn gpu_points(&self, origin: f64) -> Vec<[f64; 2]> {
        self.system
            .iter()
            .filter_map(|s| s.gpu.map(|g| [s.ts - origin, f64::from(g)]))
            .collect()
    }

    pub fn series(&self, pid: Pid) -> Option<&ProcSeries> {
        self.procs.get(&pid)
    }
}

fn exit_event(s: &ProcSeries, ts: f64) -> ProcEvent {
    ProcEvent {
        ts,
        pid: s.pid,
        name: s.name.clone(),
        kind: ProcEventKind::Exited,
        lifetime: s.last_seen - s.first_seen,
        cmd: String::new(),
        parent: s.parent.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ProcInfo, SystemStats};

    fn proc(pid: Pid, start: u64) -> ProcInfo {
        ProcInfo {
            pid,
            ppid: Some(1),
            name: format!("p{pid}"),
            exe: None,
            cmd: vec![],
            user: None,
            state: ProcState::Sleeping,
            cpu: 1.0,
            mem: 1000,
            vmem: 0,
            threads: None,
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: start,
            run_time: 0,
            nice: None,
        }
    }

    fn snap(ts: f64, procs: Vec<ProcInfo>) -> Snapshot {
        Snapshot {
            extras: Default::default(),
            system: SystemStats {
                ts,
                ..Default::default()
            },
            processes: procs,
        }
    }

    #[test]
    fn detects_start_and_exit_events() {
        let mut h = History::new(60.0);
        assert!(
            h.push(&snap(0.0, vec![proc(10, 1)])).is_empty(),
            "no event at initialization"
        );
        let ev = h.push(&snap(1.0, vec![proc(10, 1), proc(11, 2)]));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, ProcEventKind::Started);
        let ev = h.push(&snap(2.0, vec![proc(11, 2)]));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, ProcEventKind::Exited);
        assert_eq!(ev[0].pid, 10);
    }

    #[test]
    fn started_event_masks_secrets_even_after_an_apostrophe() {
        // CR09: an apostrophe inside a word must not fuse the following arguments into one
        // quoted blob that the masking rules never inspect.
        let mut h = History::new(60.0);
        h.push(&snap(0.0, vec![]));
        let mut p = proc(10, 1);
        p.cmd = [
            "prog",
            "--name=O'Brien",
            "--password",
            "hunter2",
            "--token",
            "abc123",
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        let ev = h.push(&snap(1.0, vec![p.clone()]));
        assert_eq!(ev.len(), 1);
        for secret in ["hunter2", "abc123"] {
            assert!(!ev[0].cmd.contains(secret), "{}", ev[0].cmd);
        }
        // The event is also what the store re-masks: the round trip must stay clean.
        let stored = crate::redact::redact_for_storage(&ev[0].cmd);
        for secret in ["hunter2", "abc123"] {
            assert!(!stored.contains(secret), "{stored}");
        }
        // Windows path with an apostrophe in the user name.
        p.cmd = vec![
            r"C:\Users\O'Neil\x.exe".to_string(),
            "--token".to_string(),
            "abc".to_string(),
        ];
        p.pid = 11;
        let ev = h.push(&snap(2.0, vec![p]));
        let started = ev.iter().find(|e| e.pid == 11).unwrap();
        assert!(!started.cmd.contains("abc"), "{}", started.cmd);
    }

    #[test]
    fn pid_reuse_is_an_exit_plus_start() {
        let mut h = History::new(60.0);
        h.push(&snap(0.0, vec![proc(10, 1)]));
        let ev = h.push(&snap(1.0, vec![proc(10, 99)]));
        let kinds: Vec<_> = ev.iter().map(|e| e.kind).collect();
        assert_eq!(kinds, vec![ProcEventKind::Exited, ProcEventKind::Started]);
    }

    /// A process with no known parent, to be the parent of others.
    fn root(pid: Pid) -> ProcInfo {
        ProcInfo {
            ppid: None,
            ..proc(pid, 0)
        }
    }

    #[test]
    fn a_started_event_names_the_parent_program() {
        let mut h = History::new(60.0);
        h.push(&snap(0.0, vec![root(1)]));
        let ev = h.push(&snap(1.0, vec![root(1), proc(10, 5)]));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, ProcEventKind::Started);
        assert_eq!(ev[0].parent, "p1");
    }

    #[test]
    fn a_parent_that_is_not_known_gives_an_empty_name() {
        let mut h = History::new(60.0);
        h.push(&snap(0.0, vec![]));
        let mut orphan = proc(10, 5);
        orphan.ppid = Some(999);
        let mut parentless = proc(11, 6);
        parentless.ppid = None;
        let ev = h.push(&snap(1.0, vec![orphan, parentless]));
        assert_eq!(ev.len(), 2);
        assert!(ev.iter().all(|e| e.parent.is_empty()), "{ev:?}");
    }

    #[test]
    fn the_exit_event_reuses_the_parent_recorded_at_the_start() {
        let mut h = History::new(60.0);
        h.push(&snap(0.0, vec![root(1)]));
        h.push(&snap(1.0, vec![root(1), proc(10, 5)]));
        // The parent stops first, then the child: its name must not be lost.
        let ev = h.push(&snap(2.0, vec![proc(10, 5)]));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].pid, 1);
        assert_eq!(ev[0].parent, "", "the parent of the parent is unknown");
        let ev = h.push(&snap(3.0, vec![]));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].kind, ProcEventKind::Exited);
        assert_eq!(ev[0].pid, 10);
        assert_eq!(ev[0].parent, "p1");
    }

    #[test]
    fn a_process_seen_at_the_first_collection_has_its_parent_at_its_exit() {
        let mut h = History::new(60.0);
        assert!(
            h.push(&snap(0.0, vec![root(1), proc(10, 5)])).is_empty(),
            "no event at initialization"
        );
        let ev = h.push(&snap(1.0, vec![root(1)]));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].parent, "p1");
    }

    #[test]
    fn a_reused_pid_ends_the_old_process_with_its_own_parent() {
        let mut h = History::new(60.0);
        h.push(&snap(0.0, vec![root(1), root(2), proc(10, 5)]));
        let mut again = proc(10, 99);
        again.ppid = Some(2);
        let ev = h.push(&snap(1.0, vec![root(1), root(2), again]));
        let exited = ev.iter().find(|e| e.kind == ProcEventKind::Exited).unwrap();
        let started = ev
            .iter()
            .find(|e| e.kind == ProcEventKind::Started)
            .unwrap();
        assert_eq!(exited.parent, "p1");
        assert_eq!(started.parent, "p2");
    }

    #[test]
    fn window_trims_old_samples() {
        let mut h = History::new(5.0);
        for t in 0..20 {
            h.push(&snap(t as f64, vec![proc(10, 1)]));
        }
        assert!(h.series(10).unwrap().samples.len() <= 6);
        assert!(h.system.len() <= 6);
    }

    #[test]
    fn series_tracks_the_parent_and_refreshes_it() {
        let mut h = History::new(60.0);
        h.push(&snap(0.0, vec![proc(10, 1)]));
        assert_eq!(h.series(10).unwrap().ppid, Some(1));
        // Reparented: the series follows.
        let mut moved = proc(10, 1);
        moved.ppid = Some(7);
        h.push(&snap(1.0, vec![moved]));
        assert_eq!(h.series(10).unwrap().ppid, Some(7));
        // A process with no known parent has none.
        let mut orphan = proc(11, 2);
        orphan.ppid = None;
        h.push(&snap(2.0, vec![orphan]));
        assert_eq!(h.series(11).unwrap().ppid, None);
    }

    #[test]
    fn gpu_total_is_kept_per_sample_and_none_stays_none() {
        use crate::model::GpuUsage;
        let mut h = History::new(60.0);
        let mut measured = snap(0.0, vec![]);
        measured.extras.gpu = Some(GpuUsage {
            total_pct: 37.5,
            per_process: Default::default(),
            partial: false,
        });
        h.push(&measured);
        h.push(&snap(1.0, vec![]));
        let samples: Vec<_> = h.system.iter().map(|s| s.gpu).collect();
        assert_eq!(samples, vec![Some(37.5), None]);
        // Only the measured samples make the curve, relative to the origin given.
        assert_eq!(h.gpu_points(1.0), vec![[-1.0, 37.5]]);
    }

    #[test]
    fn gpu_points_are_empty_without_any_measure() {
        let mut h = History::new(60.0);
        h.push(&snap(0.0, vec![]));
        assert!(h.gpu_points(0.0).is_empty());
    }
}
