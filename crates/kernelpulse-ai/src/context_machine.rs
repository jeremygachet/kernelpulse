//! Dossier of the whole machine over a period.

use std::fmt::Write as _;

use kernelpulse_core::model::SystemStats;

use crate::context::{when_utc, write_system};

/// What the dossier of the machine is made from.
pub struct MachineInput<'a> {
    /// The period (Unix seconds).
    pub from: f64,
    pub to: f64,
    pub system: &'a SystemStats,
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
