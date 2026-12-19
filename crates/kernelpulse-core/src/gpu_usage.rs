//! GPU use of the machine and of each process. `None` when the machine offers no source.
//!
//! Windows publishes the "GPU Engine" performance counters; the Linux graphics drivers publish
//! the engine time of each of their clients in `/proc/<pid>/fdinfo`, some only a single figure
//! for the card. The computations take plain data, so they are tested on every system.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

use crate::model::{GpuUsage, Pid};

/// Where the figures of this machine come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuSource {
    /// Windows "GPU Engine" performance counters.
    EngineCounters,
    /// Engine times the Linux drivers publish for each DRM client.
    DrmClients,
    /// `gpu_busy_percent` of the Linux driver: a total, nothing per process.
    BusyPercent,
}

/// Finds the source of this machine, for the diagnostic. Can take a tenth of a second: call it
/// once, away from the interface thread.
pub fn detect_source() -> Option<GpuSource> {
    imp::detect_source()
}

/// One way of reading the GPU use.
pub trait GpuReader: Send {
    /// The use since the previous reading; `None` when there is nothing to read, or nothing to
    /// compare with yet. `now_mono` is a monotonic time (seconds).
    fn read(&mut self, now_mono: f64) -> Option<GpuUsage>;
}

/// The reader of this system.
pub fn system_reader() -> Box<dyn GpuReader> {
    imp::reader()
}

/// Reads the GPU counters, one reading per sampling cycle, or fewer when they are slow to read.
pub struct GpuSampler {
    reader: Box<dyn GpuReader>,
    /// The first reading was taken.
    opened: bool,
    pace: Pace,
    last: Option<GpuUsage>,
}

impl Default for GpuSampler {
    fn default() -> Self {
        Self::with_reader(system_reader())
    }
}

impl GpuSampler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_reader(reader: Box<dyn GpuReader>) -> Self {
        Self {
            reader,
            opened: false,
            pace: Pace::default(),
            last: None,
        }
    }

    /// The use since the previous call. `now_mono` is the monotonic time of the cycle (seconds).
    /// Between two spaced-out readings, the last one is given again.
    pub fn sample(&mut self, now_mono: f64) -> Option<GpuUsage> {
        if self.pace.due(now_mono) {
            let start = Instant::now();
            self.last = self.reader.read(now_mono);
            // The first one opens the source, which costs more and happens once: not counted. The
            // others count even without a figure: looking for a source in vain has a cost too.
            if self.opened {
                self.pace.record(now_mono, start.elapsed().as_secs_f64());
            }
            self.opened = true;
        }
        self.last.clone()
    }
}

/// Time before another try when no source answers (seconds): one can appear later, with a driver
/// update or the first program that uses the GPU.
const RETRY_SECS: f64 = 60.0;

/// Cost of a reading (seconds) up to which one is taken at every cycle.
const CHEAP_SECS: f64 = 0.005;
/// Above it, time left between two readings for each second spent reading: 0.2 % of one core.
const SPACING: f64 = 500.0;
/// Readings are never further apart than this (seconds).
const MAX_SPACING_SECS: f64 = 30.0;
/// Most the first reading counts for (seconds): it has no other to be compared with.
const MAX_FIRST_COST_SECS: f64 = 0.020;

/// Spaces the readings out when they are costly, to stay within the budget of the collector.
///
/// The cost is an elapsed time, which a busy machine stretches now and then: the smaller of the
/// last two counts, so that one slow reading leaves no gap while a lasting cost is respected.
#[derive(Debug, Default)]
pub struct Pace {
    /// Cost of the previous reading (seconds); `None` before the first one.
    previous: Option<f64>,
    next_due: f64,
}

impl Pace {
    pub fn due(&self, now_mono: f64) -> bool {
        now_mono >= self.next_due
    }

    /// Notes a reading taken at `now_mono` that lasted `cost_secs`.
    pub fn record(&mut self, now_mono: f64, cost_secs: f64) {
        let cost = cost_secs.min(self.previous.unwrap_or(MAX_FIRST_COST_SECS));
        self.previous = Some(cost_secs);
        self.next_due = if cost > CHEAP_SECS {
            now_mono + (cost * SPACING).min(MAX_SPACING_SECS)
        } else {
            now_mono
        };
    }
}

/// Share of one physical engine used by one process, in percent.
struct EngineUse<'a> {
    pid: Pid,
    /// Identifies the physical engine on the machine.
    engine: &'a str,
    /// What the engine does (3D, video decoding...).
    kind: &'a str,
    pct: f64,
}

/// Process: its busiest kind of engine, the engines of one kind added up. Total: the busiest
/// physical engine, all processes added up.
fn combine<'a>(uses: impl IntoIterator<Item = EngineUse<'a>>) -> GpuUsage {
    let mut kinds: BTreeMap<(Pid, &str), f64> = BTreeMap::new();
    let mut engines: BTreeMap<&str, f64> = BTreeMap::new();
    for u in uses {
        if u.pct.is_finite() && u.pct > 0.0 {
            *kinds.entry((u.pid, u.kind)).or_default() += u.pct;
            *engines.entry(u.engine).or_default() += u.pct;
        }
    }
    let mut per_process: BTreeMap<Pid, f32> = BTreeMap::new();
    for ((pid, _), pct) in kinds {
        let most = per_process.entry(pid).or_default();
        *most = most.max(pct.min(100.0) as f32);
    }
    GpuUsage {
        total_pct: engines.into_values().fold(0.0, f64::max).min(100.0) as f32,
        per_process: Some(per_process),
        partial: false,
    }
}

// ---------------------------------------------------------------------------------------------
// Windows: "GPU Engine" counters

/// One reading of the "GPU Engine" counters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EngineTimes {
    /// When it was taken (units of 100 ns, from an arbitrary origin).
    pub at: i64,
    /// Cumulative busy time of each instance (units of 100 ns).
    pub busy: BTreeMap<String, i64>,
}

impl EngineTimes {
    /// Forgets the instances of the adapters `left_out` designates.
    pub fn leave_out_adapters(&mut self, mut left_out: impl FnMut(&str) -> bool) {
        self.busy
            .retain(|name, _| !parse_engine_instance(name).is_some_and(|i| left_out(i.adapter)));
    }
}

/// Reads the block of data Windows returns for one counter and all its instances: a
/// `PERF_DATA_HEADER`, a `PERF_COUNTER_HEADER`, a `PERF_MULTI_INSTANCES`, then for each instance a
/// `PERF_INSTANCE_HEADER`, its name, a `PERF_COUNTER_DATA` and the value. `None` when there is no
/// instance, or when the block is not what is expected.
pub fn parse_engine_times(data: &[u8]) -> Option<EngineTimes> {
    const DATA_HEADER: usize = 48;
    const COUNTER_HEADER: usize = 16;
    const MULTI_INSTANCES: usize = 8;
    const INSTANCE_HEADER: usize = 8;
    const COUNTER_DATA: usize = 8;
    /// `PERF_MULTIPLE_INSTANCES`: the kind of block a counter with instances gives.
    const MULTIPLE_INSTANCES: u32 = 4;

    let int = |at: usize| -> Option<u32> {
        let bytes = data.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let long = |at: usize| -> Option<i64> {
        let bytes = data.get(at..at.checked_add(8)?)?;
        Some(i64::from_le_bytes(bytes.try_into().ok()?))
    };
    let (status, kind) = (int(DATA_HEADER)?, int(DATA_HEADER + 4)?);
    if status != 0 || kind != MULTIPLE_INSTANCES {
        return None;
    }
    // The performance counter, rather than the wall clock the block also has: setting the clock
    // must not change a figure.
    let (counter, frequency) = (long(8)?, long(24)?);
    if frequency <= 0 {
        return None;
    }
    let mut times = EngineTimes {
        at: i64::try_from(i128::from(counter) * 10_000_000 / i128::from(frequency)).ok()?,
        busy: BTreeMap::new(),
    };
    let instances = int(DATA_HEADER + COUNTER_HEADER + 4)?;
    let mut at = DATA_HEADER + COUNTER_HEADER + MULTI_INSTANCES;
    for _ in 0..instances {
        let value = at.checked_add(int(at)? as usize)?;
        let name: Vec<u16> = data
            .get(at + INSTANCE_HEADER..value)?
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        let size = int(value + 4)? as usize;
        if size < COUNTER_DATA {
            return None;
        }
        // A value of another size is an error code, for this instance only.
        if int(value)? == 8 {
            times
                .busy
                .insert(String::from_utf16_lossy(&name), long(value + COUNTER_DATA)?);
        }
        at = value.checked_add(size)?;
    }
    (!times.busy.is_empty()).then_some(times)
}

/// Share of the interval each instance was busy, in percent. An instance that was not there
/// before, or whose time went back (PID used again), counts from the next reading.
pub fn engine_shares(prev: &EngineTimes, cur: &EngineTimes) -> Vec<(String, f64)> {
    let elapsed = cur.at.saturating_sub(prev.at);
    if elapsed <= 0 {
        return Vec::new();
    }
    cur.busy
        .iter()
        .filter_map(|(name, now)| {
            let busy = now.checked_sub(*prev.busy.get(name)?).filter(|&b| b >= 0)?;
            Some((name.clone(), busy as f64 / elapsed as f64 * 100.0))
        })
        .collect()
}

/// The GPU use between two readings of the counters. An instance without a share (new, or whose
/// time went back) leaves its process unknown for this cycle: the reading is then partial, so
/// that `GpuUsage::of` does not call that process idle.
pub fn engine_reading(prev: &EngineTimes, cur: &EngineTimes) -> Option<GpuUsage> {
    let shares = engine_shares(prev, cur);
    let complete = shares.len() == cur.busy.len();
    engine_usage(&shares).map(|usage| GpuUsage {
        partial: !complete,
        ..usage
    })
}

/// What the name of a "GPU Engine" counter instance says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineInstance<'a> {
    pub pid: Pid,
    pub adapter: &'a str,
    /// The engine, adapter included.
    pub engine: &'a str,
    pub kind: &'a str,
}

/// Reads `pid_<pid>_luid_<high>_<low>_phys_<n>_eng_<n>_engtype_<kind>`. These names are not
/// translated by Windows.
pub fn parse_engine_instance(name: &str) -> Option<EngineInstance<'_>> {
    let (pid, rest) = name.strip_prefix("pid_")?.split_once('_')?;
    let (engine, kind) = rest.split_once("_engtype_")?;
    let (adapter, _) = engine.split_once("_eng_")?;
    Some(EngineInstance {
        pid: pid.parse().ok()?,
        adapter,
        engine,
        kind,
    })
}

/// The LUID (high and low parts) in the name of an adapter, `luid_<high>_<low>_phys_<n>`.
pub fn adapter_luid(adapter: &str) -> Option<(i32, u32)> {
    let mut parts = adapter.strip_prefix("luid_")?.split('_');
    let mut hex = || u32::from_str_radix(parts.next()?.strip_prefix("0x")?, 16).ok();
    Some((hex()?.cast_signed(), hex()?))
}

/// The GPU use from the counter instances (name, percent). `None` when none of them is a GPU.
///
/// A neural processor publishes the same counters: the adapters without any 3D engine are left
/// out.
pub fn engine_usage(instances: &[(String, f64)]) -> Option<GpuUsage> {
    let parsed: Vec<(EngineInstance, f64)> = instances
        .iter()
        .filter_map(|(name, pct)| Some((parse_engine_instance(name)?, *pct)))
        .collect();
    let gpus: BTreeSet<&str> = parsed
        .iter()
        .filter(|(i, _)| i.kind.eq_ignore_ascii_case("3D"))
        .map(|(i, _)| i.adapter)
        .collect();
    if gpus.is_empty() {
        return None;
    }
    Some(combine(
        parsed
            .iter()
            .filter(|(i, _)| gpus.contains(i.adapter))
            .map(|(i, pct)| EngineUse {
                pid: i.pid,
                engine: i.engine,
                kind: i.kind,
                pct: *pct,
            }),
    ))
}

// ---------------------------------------------------------------------------------------------
// Linux: DRM clients, or the busy percentage of the card

/// Cumulative busy time of the engines of one kind, for one client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineTime {
    pub busy_ns: u64,
    /// Number of identical engines behind this time.
    pub capacity: u32,
}

/// Device and client number: what names one DRM client, however many descriptors it has.
pub type DrmClientId = (String, String);

pub type DrmClients = BTreeMap<DrmClientId, DrmClient>;

/// The DRM clients at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrmReading {
    pub clients: DrmClients,
    /// Some processes refused to be read: theirs are missing.
    pub partial: bool,
}

/// One client of a graphics driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrmClient {
    pub pid: Pid,
    /// By kind of engine (`render`, `video`...).
    pub engines: BTreeMap<String, EngineTime>,
}

/// Reads one `/proc/<pid>/fdinfo/<fd>` file. `None` when it is not a DRM client that publishes
/// its engine times.
pub fn parse_fdinfo(text: &str) -> Option<(DrmClientId, BTreeMap<String, EngineTime>)> {
    let (mut driver, mut device, mut client) = (None, None, None);
    let mut times: BTreeMap<&str, u64> = BTreeMap::new();
    let mut capacities: BTreeMap<&str, u32> = BTreeMap::new();
    for (key, value) in text.lines().filter_map(|l| l.split_once(':')) {
        let value = value.trim();
        match key {
            "drm-driver" => driver = Some(value),
            "drm-pdev" => device = Some(value),
            "drm-client-id" => client = Some(value),
            _ => {
                if let Some(engine) = key.strip_prefix("drm-engine-capacity-") {
                    if let Ok(n) = value.parse() {
                        capacities.insert(engine, n);
                    }
                } else if let Some(engine) = key.strip_prefix("drm-engine-")
                    && let Some(ns) = value.strip_suffix("ns").and_then(|v| v.trim().parse().ok())
                {
                    times.insert(engine, ns);
                }
            }
        }
    }
    if times.is_empty() {
        return None;
    }
    let engines = times
        .into_iter()
        .map(|(engine, busy_ns)| {
            let capacity = capacities.get(engine).copied().unwrap_or(1).max(1);
            (engine.to_string(), EngineTime { busy_ns, capacity })
        })
        .collect();
    Some((
        (device.or(driver)?.to_string(), client?.to_string()),
        engines,
    ))
}

/// The GPU use between two readings of the DRM clients, `elapsed` seconds apart. A client that
/// was not there before, or whose time went back, counts from the next reading. `None` when no time
/// has passed.
pub fn drm_usage(prev: &DrmClients, cur: &DrmClients, elapsed: f64) -> Option<GpuUsage> {
    if elapsed <= 0.0 {
        return None;
    }
    let mut uses: Vec<(Pid, String, &str, f64)> = Vec::new();
    for (id, client) in cur {
        let Some(before) = prev.get(id).filter(|p| p.pid == client.pid) else {
            continue;
        };
        for (kind, now) in &client.engines {
            let busy = before
                .engines
                .get(kind)
                .and_then(|b| now.busy_ns.checked_sub(b.busy_ns));
            if let Some(ns) = busy {
                let pct = ns as f64 / (elapsed * 1e9 * f64::from(now.capacity)) * 100.0;
                uses.push((client.pid, format!("{} {kind}", id.0), kind, pct));
            }
        }
    }
    Some(combine(uses.iter().map(|(pid, engine, kind, pct)| {
        EngineUse {
            pid: *pid,
            engine,
            kind,
            pct: *pct,
        }
    })))
}

/// The busiest card according to `card<n>/device/gpu_busy_percent` under `drm_dir`
/// (`/sys/class/drm`). `None` when no driver publishes it.
pub fn busy_percent(drm_dir: &Path) -> Option<f32> {
    std::fs::read_dir(drm_dir)
        .ok()?
        .flatten()
        .filter(|e| {
            // `card0`, not its connectors (`card0-DP-1`).
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("card"))
                .is_some_and(|n| n.parse::<u32>().is_ok())
        })
        .filter_map(|e| std::fs::read_to_string(e.path().join("device/gpu_busy_percent")).ok())
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .max()
        .map(|pct| pct.min(100) as f32)
}

/// The Linux reader. Its two sources are given to it, so that it is tested on every system.
pub struct DrmReader {
    clients: Box<dyn FnMut() -> DrmReading + Send>,
    busy_percent: Box<dyn FnMut() -> Option<f32> + Send>,
    prev: Option<(f64, DrmClients)>,
    retry_at: f64,
}

impl DrmReader {
    /// `clients` lists the DRM clients, `busy_percent` gives the total to use when there is none.
    pub fn new(
        clients: impl FnMut() -> DrmReading + Send + 'static,
        busy_percent: impl FnMut() -> Option<f32> + Send + 'static,
    ) -> Self {
        Self {
            clients: Box::new(clients),
            busy_percent: Box::new(busy_percent),
            prev: None,
            retry_at: f64::NEG_INFINITY,
        }
    }
}

impl GpuReader for DrmReader {
    fn read(&mut self, now_mono: f64) -> Option<GpuUsage> {
        if now_mono < self.retry_at {
            return None;
        }
        let DrmReading {
            clients: cur,
            partial,
        } = (self.clients)();
        if cur.is_empty() {
            self.prev = None;
            let total_pct = (self.busy_percent)();
            if total_pct.is_none() {
                self.retry_at = now_mono + RETRY_SECS;
            }
            return total_pct.map(|total_pct| GpuUsage {
                total_pct,
                per_process: None,
                partial: false,
            });
        }
        let usage = self
            .prev
            .as_ref()
            .and_then(|(then, prev)| drm_usage(prev, &cur, now_mono - then))
            .map(|usage| GpuUsage { partial, ..usage });
        self.prev = Some((now_mono, cur));
        usage
    }
}

// ---------------------------------------------------------------------------------------------
// Readers

#[cfg(windows)]
mod imp {
    use std::collections::BTreeMap;

    use super::{
        EngineTimes, GpuReader, GpuSource, RETRY_SECS, adapter_luid, engine_reading, engine_usage,
        parse_engine_times,
    };
    use crate::model::GpuUsage;
    use crate::platform::gpu_engines::{EngineQuery, is_software_adapter};

    pub fn reader() -> Box<dyn GpuReader> {
        Box::new(Reader::default())
    }

    #[derive(Default)]
    struct Reader {
        query: Option<EngineQuery>,
        prev: Option<EngineTimes>,
        retry_at: f64,
        /// Whether each adapter met so far is a software one: it does not change.
        software: BTreeMap<String, bool>,
    }

    impl Reader {
        /// The current times of the real adapters. `None` when the counters do not answer.
        fn times(&mut self) -> Option<EngineTimes> {
            let mut times = parse_engine_times(self.query.as_mut()?.read()?)?;
            times.leave_out_adapters(|adapter| {
                if let Some(&known) = self.software.get(adapter) {
                    return known;
                }
                // An adapter Windows says nothing about is kept, and asked about again.
                let Some(software) = adapter_luid(adapter).and_then(is_software_adapter) else {
                    return false;
                };
                self.software.insert(adapter.to_string(), software);
                software
            });
            Some(times)
        }
    }

    impl GpuReader for Reader {
        fn read(&mut self, now_mono: f64) -> Option<GpuUsage> {
            if self.query.is_none() {
                if now_mono < self.retry_at {
                    return None;
                }
                self.query = EngineQuery::open();
            }
            let Some(cur) = self.times() else {
                self.query = None;
                self.prev = None;
                self.retry_at = now_mono + RETRY_SECS;
                return None;
            };
            let prev = self.prev.replace(cur)?;
            engine_reading(&prev, self.prev.as_ref()?)
        }
    }

    pub fn detect_source() -> Option<GpuSource> {
        let mut reader = Reader {
            query: EngineQuery::open(),
            ..Reader::default()
        };
        let busy = reader.times()?.busy;
        let names: Vec<(String, f64)> = busy.into_keys().map(|n| (n, 0.0)).collect();
        engine_usage(&names).map(|_| GpuSource::EngineCounters)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::io::ErrorKind;
    use std::path::Path;

    use super::{
        DrmClient, DrmReader, DrmReading, GpuReader, GpuSource, busy_percent, parse_fdinfo,
    };
    use crate::model::Pid;

    const DRM_DIR: &str = "/sys/class/drm";

    /// The DRM clients of the processes this user may look into.
    fn read_clients() -> DrmReading {
        let mut reading = DrmReading::default();
        let pids = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        for pid in pids.filter_map(|e| e.file_name().to_str()?.parse::<Pid>().ok()) {
            let fds = match std::fs::read_dir(format!("/proc/{pid}/fd")) {
                Ok(fds) => fds,
                Err(e) => {
                    // Any other error is a process that has just stopped.
                    reading.partial |= e.kind() == ErrorKind::PermissionDenied;
                    continue;
                }
            };
            for fd in fds.flatten() {
                // Most descriptors are not graphics ones: the link tells without opening a file.
                if !std::fs::read_link(fd.path()).is_ok_and(|l| l.starts_with("/dev/dri")) {
                    continue;
                }
                let info = Path::new("/proc")
                    .join(pid.to_string())
                    .join("fdinfo")
                    .join(fd.file_name());
                let Some((id, engines)) = std::fs::read_to_string(info)
                    .ok()
                    .and_then(|text| parse_fdinfo(&text))
                else {
                    continue;
                };
                // A client shared by several processes counts once, for the lowest PID: the order
                // of the directory must not move it from one process to another.
                let client = reading
                    .clients
                    .entry(id)
                    .or_insert(DrmClient { pid, engines });
                client.pid = client.pid.min(pid);
            }
        }
        reading
    }

    pub fn reader() -> Box<dyn GpuReader> {
        Box::new(DrmReader::new(read_clients, || {
            busy_percent(Path::new(DRM_DIR))
        }))
    }

    pub fn detect_source() -> Option<GpuSource> {
        if !read_clients().clients.is_empty() {
            return Some(GpuSource::DrmClients);
        }
        busy_percent(Path::new(DRM_DIR)).map(|_| GpuSource::BusyPercent)
    }
}

/// Other platforms are not targeted: nothing is measured.
#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::{GpuReader, GpuSource};
    use crate::model::GpuUsage;

    pub fn reader() -> Box<dyn GpuReader> {
        Box::new(NoReader)
    }

    struct NoReader;

    impl GpuReader for NoReader {
        fn read(&mut self, _now_mono: f64) -> Option<GpuUsage> {
            None
        }
    }

    pub fn detect_source() -> Option<GpuSource> {
        None
    }
}
