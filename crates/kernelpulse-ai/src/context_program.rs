//! Dossier of a program: all its instances together.

use std::fmt::Write as _;

use kernelpulse_core::model::SystemStats;

use crate::context::{untrusted_block, write_system};

/// What the dossier of a program is made from.
pub struct ProgramInput<'a> {
    /// Name of the program, as the system reports it.
    pub name: &'a str,
    pub system: &'a SystemStats,
}

/// The dossier: its title, the system, and the program as data.
pub fn build(i: &ProgramInput) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Program dossier\n");
    write_system(&mut o, i.system);
    let _ = writeln!(o, "## Program");
    let _ = writeln!(o, "- Name: {}", untrusted_block("program_name", i.name));
    o
}
