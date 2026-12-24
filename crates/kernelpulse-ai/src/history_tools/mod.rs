//! The reads of the history that the AI model may ask for (lot 3b): a closed catalogue of
//! parameterised queries, run read-only and bounded on the store, answered with a summary that
//! is masked and fenced as data. The model never sends SQL.

pub mod events;
pub mod parse;
pub mod series;

use std::fmt;
use std::path::Path;

use jiff::tz::TimeZone;
use kernelpulse_core::history::store::Store;

pub use kernelpulse_core::config::DEFAULT_HISTORY_ROUNDS as DEFAULT_ROUNDS;
pub use parse::parse_request;

/// Reads the model may ask for in one round.
pub const MAX_QUERIES_PER_ROUND: usize = 5;
/// Characters of one read's result, after masking.
pub const MAX_RESULT_CHARS: usize = 6_000;
/// Characters of one round's results sent back to the model.
pub const MAX_ROUND_CHARS: usize = 16_000;

/// Caps of the queries: a larger value is brought down to the cap, never refused.
pub const MAX_POINTS: u8 = 48;
pub const MAX_TOP_LIMIT: u8 = 10;
pub const MAX_EVENTS_LIMIT: u8 = 50;
pub const MAX_ALERTS_LIMIT: u8 = 30;
pub const MAX_DAYS: u8 = 60;
pub const MAX_WINDOW_SECS: u32 = 7_200;

/// The measure of a curve of one program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveMeasure {
    Memory,
    Cpu,
}

/// The kinds of process events a read can return.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Start,
    Exit,
}

/// The closed catalogue of reads. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoryQuery {
    /// Memory or processor of one program over time (`points` ≤ [`MAX_POINTS`]).
    Curve {
        program: String,
        measure: CurveMeasure,
        from: f64,
        to: f64,
        points: u8,
    },
    /// Memory, swap and processor of the whole machine.
    System { from: f64, to: f64, points: u8 },
    /// The programs that used the most (`limit` ≤ [`MAX_TOP_LIMIT`]).
    TopConsumers { from: f64, to: f64, limit: u8 },
    /// How many instances of a program ran over time.
    Instances {
        program: String,
        from: f64,
        to: f64,
        points: u8,
    },
    /// Process starts and exits (`limit` ≤ [`MAX_EVENTS_LIMIT`]).
    Events {
        program: Option<String>,
        from: f64,
        to: f64,
        kinds: Vec<EventKind>,
        limit: u8,
    },
    /// Alerts, one row per alert (`limit` ≤ [`MAX_ALERTS_LIMIT`]).
    Alerts {
        program: Option<String>,
        from: f64,
        to: f64,
        limit: u8,
    },
    /// Executable changes of a program since a time: first seen, digest changed, publisher.
    ExecutableChanges { program: String, since: f64 },
    /// Highest memory per day of a program (`days` ≤ [`MAX_DAYS`]).
    DailyMaxima { program: String, days: u8 },
    /// Starts, exits, alerts and executable changes around a time (`window_secs` ≤
    /// [`MAX_WINDOW_SECS`]).
    TimelineAround { at: f64, window_secs: u32 },
    /// The usual range of a program and its trend, from the local analysis.
    Usual { program: String },
}

impl HistoryQuery {
    /// The query with every cap applied: a value above its cap is brought down to it.
    pub fn clamped(self) -> Self {
        match self {
            Self::Curve {
                program,
                measure,
                from,
                to,
                points,
            } => Self::Curve {
                program,
                measure,
                from,
                to,
                points: points.min(MAX_POINTS),
            },
            Self::System { from, to, points } => Self::System {
                from,
                to,
                points: points.min(MAX_POINTS),
            },
            Self::TopConsumers { from, to, limit } => Self::TopConsumers {
                from,
                to,
                limit: limit.min(MAX_TOP_LIMIT),
            },
            Self::Instances {
                program,
                from,
                to,
                points,
            } => Self::Instances {
                program,
                from,
                to,
                points: points.min(MAX_POINTS),
            },
            Self::Events {
                program,
                from,
                to,
                kinds,
                limit,
            } => Self::Events {
                program,
                from,
                to,
                kinds,
                limit: limit.min(MAX_EVENTS_LIMIT),
            },
            Self::Alerts {
                program,
                from,
                to,
                limit,
            } => Self::Alerts {
                program,
                from,
                to,
                limit: limit.min(MAX_ALERTS_LIMIT),
            },
            Self::ExecutableChanges { program, since } => {
                Self::ExecutableChanges { program, since }
            }
            Self::DailyMaxima { program, days } => Self::DailyMaxima {
                program,
                days: days.min(MAX_DAYS),
            },
            Self::TimelineAround { at, window_secs } => Self::TimelineAround {
                at,
                window_secs: window_secs.min(MAX_WINDOW_SECS),
            },
            Self::Usual { program } => Self::Usual { program },
        }
    }
}

/// The reads the model asked for in one answer, with the line that says why, shown to the user.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRequest {
    pub queries: Vec<HistoryQuery>,
    /// One line, shown to the user before anything is read.
    pub why: String,
}

/// Why an answer's request was refused. Sent back to the model, in English.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestError {
    NotJson,
    UnknownTool(String),
    BadArgument { tool: String, field: String },
    TooMany,
    TimeOutOfRange,
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson => write!(f, "the kp-history block is not valid JSON"),
            Self::UnknownTool(tool) => write!(f, "unknown history read: {tool}"),
            Self::BadArgument { tool, field } => {
                write!(f, "bad argument {field} for the history read {tool}")
            }
            Self::TooMany => write!(
                f,
                "too many history reads in one round (at most {MAX_QUERIES_PER_ROUND})"
            ),
            Self::TimeOutOfRange => write!(f, "the time is outside the kept history"),
        }
    }
}

impl std::error::Error for RequestError {}

/// The result of one read: already masked and fenced, with its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryOutcome {
    /// Already masked and put in data blocks.
    pub text: String,
    pub rows: usize,
    pub truncated: bool,
    pub took_ms: u32,
}

/// What a read knows of the machine and the store, besides the query.
pub struct ReadCx<'a> {
    /// Local time zone, for the times shown in the results.
    pub zone: &'a TimeZone,
    /// Words of the user's own environment that must never appear in a result.
    pub private_words: &'a [String],
    /// The collector has written the history up to this time (Unix seconds), if known.
    pub written_until: Option<f64>,
    /// The time of the read (Unix seconds): nothing after it.
    pub now: f64,
    /// The oldest time kept in the history (Unix seconds), if known.
    pub oldest: Option<f64>,
}

/// Runs reads. Only `Send`: a store's connection is not `Sync`, so a reader is used by one
/// thread at a time.
pub trait HistoryReader: Send {
    fn run(&self, q: &HistoryQuery, cx: &ReadCx<'_>) -> QueryOutcome;
}

/// The reader of the app: a read-only store, dispatched to the series or the events reads.
pub struct StoreReader {
    store: Store,
}

impl StoreReader {
    /// Opens the history file read-only, outside the collector's lock.
    pub fn open(db_path: &Path) -> anyhow::Result<Self> {
        Ok(Self::from_store(Store::open_read_only(db_path)?))
    }

    pub fn from_store(store: Store) -> Self {
        Self { store }
    }
}

impl HistoryReader for StoreReader {
    fn run(&self, q: &HistoryQuery, cx: &ReadCx<'_>) -> QueryOutcome {
        let q = q.clone().clamped();
        if series::handles(&q) {
            series::run(&self.store, &q, cx)
        } else {
            events::run(&self.store, &q, cx)
        }
    }
}
