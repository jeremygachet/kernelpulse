//! Results of the local analysis: what is usual for each program on this machine, how a
//! measure compares with it, how memory drifts over the days, and which alerts belong to one
//! incident. Everything is computed here, from the history, with plain statistics (quantiles,
//! least-squares slope, proximity grouping): nothing is sent anywhere, and the AI dossiers only
//! carry what these results sorted out.
//!
//! The types are the contract of lot 3; the computations that fill them live next to them
//! (`baseline`, `drift`, `incidents`, `triage`).

pub mod baseline;
pub mod drift;
pub mod incidents;
pub mod refresh;
pub mod triage;

pub use baseline::{
    BaselineBuilder, BaselineSet, Deviation, MIN_RELIABLE_MINUTES, SharedBaseline, StepOutcome,
    UsualRange, compare,
};
pub use drift::{Trend, compute_trend};
pub use incidents::Incident;
pub use refresh::{BaselineWork, baseline_schedule, baseline_work_factory};
