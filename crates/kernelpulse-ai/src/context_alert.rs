//! Dossier of one alert, made from the alert alone: its process may be gone.

use std::fmt::Write as _;

use kernelpulse_core::model::SystemStats;

use crate::context::{stored_kind_en, untrusted_block, when_utc, write_system};
use crate::subject::AlertRef;

/// What the dossier of an alert is made from.
pub struct AlertInput<'a> {
    pub alert: &'a AlertRef,
    pub system: &'a SystemStats,
}

/// The dossier: its title, the system, and what was raised, for which program and when.
pub fn build(i: &AlertInput) -> String {
    let a = i.alert;
    let mut o = String::new();
    let _ = writeln!(o, "# Alert dossier\n");
    write_system(&mut o, i.system);
    let _ = writeln!(o, "## Alert");
    let _ = writeln!(o, "- Kind: {}", stored_kind_en(&a.kind));
    let _ = writeln!(o, "- Program: {}", untrusted_block("process_name", &a.name));
    let _ = writeln!(o, "- Process: PID {}", a.pid);
    let _ = writeln!(o, "- Raised (UTC): {}", when_utc(a.ts));
    o
}
