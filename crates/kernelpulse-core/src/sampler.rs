//! Sampling of the system: reads processes and system metrics into a [`Snapshot`].
//!
//! Extracted from the former collector thread: no GUI, no thread, no persistence. Time is read
//! through a [`Clock`] so that tests can inject it. Owned by T01; T07 enriches it.

use std::time::Instant;

use anyhow::{Result, anyhow};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind, Users};

use crate::model::{ProcInfo, ProcState, Snapshot, SystemStats, now_ts};

/// Source of time of a [`Sampler`].
pub trait Clock: Send {
    /// Wall-clock time (Unix seconds, fractional): the timestamp of a sample.
    fn now_wall(&self) -> f64;
    /// Monotonic time (seconds from an arbitrary origin): the interval between two samples.
    fn now_mono(&self) -> f64;
}

/// The real clock.
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_wall(&self) -> f64 {
        now_ts()
    }

    fn now_mono(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }
}

/// The account list rarely changes: refreshed once a minute (monotonic seconds).
const USERS_REFRESH_SECS: f64 = 60.0;

pub struct Sampler {
    sys: System,
    users: Option<Users>,
    clock: Box<dyn Clock>,
    last_mono: f64,
    last_users_mono: f64,
}

fn map_state(s: ProcessStatus) -> ProcState {
    match s {
        ProcessStatus::Run => ProcState::Running,
        ProcessStatus::Sleep => ProcState::Sleeping,
        ProcessStatus::UninterruptibleDiskSleep => ProcState::DiskSleep,
        ProcessStatus::Stop | ProcessStatus::Tracing => ProcState::Stopped,
        ProcessStatus::Zombie | ProcessStatus::Dead => ProcState::Zombie,
        ProcessStatus::Idle => ProcState::Idle,
        _ => ProcState::Other,
    }
}

fn refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_tasks()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_cmd(UpdateKind::OnlyIfNotSet)
        .with_user(UpdateKind::OnlyIfNotSet)
}

impl Sampler {
    /// Sampler on the real clock. The first `sample` call should come at least a short while
    /// after construction: CPU usage is a delta between two refreshes.
    pub fn new() -> Result<Self> {
        Self::with_clock(Box::new(SystemClock::new()))
    }

    /// Sampler on an injected clock. Reads the monotonic clock once here and once per
    /// `sample`, and the wall clock once per `sample`.
    pub fn with_clock(clock: Box<dyn Clock>) -> Result<Self> {
        let mut sys = System::new().map_err(|e| anyhow!("system collection failed: {e}"))?;
        let users = Users::new_with_refreshed_list().ok();
        // Prime the CPU and process counters: the first real sample needs a previous refresh.
        sys.refresh_cpu_usage();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
        let now = clock.now_mono();
        Ok(Self {
            sys,
            users,
            clock,
            last_mono: now,
            last_users_mono: now,
        })
    }

    /// Refreshes the system and returns a snapshot of the system and of every process.
    ///
    /// The priority (`nice`) is not read: `ProcInfo.nice` is `None`, the table reads it for the
    /// rows it displays.
    pub fn sample(&mut self) -> Snapshot {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
        let mono = self.clock.now_mono();
        if mono - self.last_users_mono > USERS_REFRESH_SECS {
            if let Some(u) = self.users.as_mut() {
                u.refresh();
            }
            self.last_users_mono = mono;
        }
        let elapsed = (mono - self.last_mono).max(0.001);
        self.last_mono = mono;
        snapshot(
            &self.sys,
            self.users.as_ref(),
            elapsed,
            self.clock.now_wall(),
        )
    }
}

/// Collects a snapshot from an already refreshed `System`.
fn snapshot(sys: &System, users: Option<&Users>, elapsed: f64, ts: f64) -> Snapshot {
    let mut processes = Vec::with_capacity(sys.processes().len());
    let mut thread_count = 0usize;
    let mut running = 0usize;
    for (pid, p) in sys.processes() {
        // On Linux, sysinfo also lists threads: keep only processes.
        if p.thread_kind().is_some() {
            continue;
        }
        let threads = p.tasks().map(|t| t.len().max(1));
        thread_count += threads.unwrap_or(1);
        let state = map_state(p.status());
        if state == ProcState::Running {
            running += 1;
        }
        let du = p.disk_usage();
        processes.push(ProcInfo {
            pid: pid.as_u32(),
            ppid: p.parent().map(|pp| pp.as_u32()),
            name: p.name().to_string_lossy().into_owned(),
            exe: p.exe().map(|e| e.display().to_string()),
            cmd: p
                .cmd()
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect(),
            user: p
                .user_id()
                .and_then(|uid| users?.get_user_by_id(uid))
                .map(|u| u.name().to_string()),
            state,
            cpu: p.cpu_usage(),
            mem: p.memory(),
            vmem: p.virtual_memory(),
            threads,
            read_bps: du.read_bytes as f64 / elapsed,
            write_bps: du.written_bytes as f64 / elapsed,
            start_time: p.start_time(),
            run_time: p.run_time(),
            nice: None,
        });
    }

    let load = System::load_average().unwrap_or_default();
    let system = SystemStats {
        ts,
        cpu_total: sys.global_cpu_usage(),
        per_core: sys.cpus().iter().map(|c| c.usage()).collect(),
        mem_total: sys.total_memory(),
        mem_used: sys.used_memory(),
        swap_total: sys.total_swap(),
        swap_used: sys.used_swap(),
        load: [load.one, load.five, load.fifteen],
        uptime: System::uptime().unwrap_or(0),
        proc_count: processes.len(),
        thread_count,
        running_count: running,
        host_name: System::host_name().unwrap_or_default(),
        os_name: System::long_os_version().unwrap_or_default(),
    };
    Snapshot { system, processes }
}
