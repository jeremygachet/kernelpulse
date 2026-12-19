//! Dossier of the whole machine over a period.

use std::fmt::Write as _;

use jiff::tz::TimeZone;
use kernelpulse_core::history::summary::PeriodFacts;
use kernelpulse_core::insights::{Deviation, Incident, Trend};
use kernelpulse_core::model::SystemStats;

use crate::context::{when_utc, write_system};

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
    pub incidents: Vec<Incident>,
    pub deviations: Vec<(String, Deviation)>,
    pub trends: Vec<(String, Trend)>,
    pub lowered_alerts: Option<usize>,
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
            incidents: Vec::new(),
            deviations: Vec::new(),
            trends: Vec::new(),
            lowered_alerts: None,
        }
    }
}

/// The dossier: its title, the period, and the system.
pub fn build(i: &MachineInput) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Machine report dossier\n");
    let _ = writeln!(o, "## Period");
    let _ = writeln!(o, "- From (UTC): {}", when_utc(i.from));
    let _ = writeln!(o, "- To (UTC): {}\n", when_utc(i.to));
    write_system(&mut o, i.system);
    o
}
