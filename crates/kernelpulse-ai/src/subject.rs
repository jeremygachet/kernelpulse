//! What an analysis can be about, and which kind of analysis each subject asks for.

use kernelpulse_core::model::Pid;

/// An alert, as the history knows it: enough to find it again, and to explain it when its
/// process is gone.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertRef {
    /// When it was raised (Unix seconds).
    pub ts: f64,
    pub pid: Pid,
    /// Name of the program.
    pub name: String,
    /// Kind, as stored with the alert: a catalog key such as `problems.kind.memory_leak`.
    pub kind: String,
}

/// What the AI page analyses.
#[derive(Debug, Clone, PartialEq)]
pub enum AiSubject {
    /// One running process.
    Process(Pid),
    /// A program, all its instances together.
    Program(String),
    /// One alert of the history.
    Alert(AlertRef),
    /// The whole machine over a period (Unix seconds).
    Machine { from: f64, to: f64 },
}

impl AiSubject {
    /// The kind of analysis this subject asks for.
    pub fn kind(&self) -> AnalysisKind {
        match self {
            AiSubject::Process(_) | AiSubject::Program(_) => AnalysisKind::Sheet,
            AiSubject::Alert(_) => AnalysisKind::Alert,
            AiSubject::Machine { .. } => AnalysisKind::Report,
        }
    }

    /// The process, when the subject is one.
    pub fn pid(&self) -> Option<Pid> {
        match self {
            AiSubject::Process(pid) => Some(*pid),
            _ => None,
        }
    }
}

/// A kind of analysis: it sets the prompt, how much the model is asked to think and how long the
/// answer may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalysisKind {
    /// The sheet of a process or a program.
    Sheet,
    /// A short explanation of one alert.
    Alert,
    /// The state of the machine over a period.
    Report,
}

/// Reasoning efforts from the lowest to the highest, in the words of `Settings::ai_effort`.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// The effort a request of `kind` really asks for: the lower of the user's setting and what the
/// kind needs. A word that is not an effort is not trusted: the recommended one applies.
pub fn effective_effort(setting: &str, kind: AnalysisKind) -> &'static str {
    let recommended = kind.recommended_effort();
    let rank = |effort: &str| EFFORTS.iter().position(|e| *e == effort);
    match (rank(setting), rank(recommended)) {
        (Some(set), Some(rec)) => EFFORTS[set.min(rec)],
        _ => recommended,
    }
}

impl AnalysisKind {
    /// Every kind, in the order the settings list them.
    pub const ALL: [AnalysisKind; 3] = [
        AnalysisKind::Sheet,
        AnalysisKind::Alert,
        AnalysisKind::Report,
    ];

    /// Name of the kind in the settings file (`Settings::ai_kind_models`).
    pub fn key(self) -> &'static str {
        match self {
            AnalysisKind::Sheet => "sheet",
            AnalysisKind::Alert => "alert",
            AnalysisKind::Report => "report",
        }
    }

    /// How many tokens the first answer may use, thinking included: a sheet is short, an alert
    /// explanation shorter, a report longer.
    pub fn max_tokens(self) -> u32 {
        match self {
            AnalysisKind::Sheet => 4000,
            AnalysisKind::Alert => 1500,
            AnalysisKind::Report => 6000,
        }
    }

    /// The reasoning effort that is enough for this kind, in the words of `Settings::ai_effort`:
    /// a short answer about one alert needs little, a report over many programs needs the most.
    pub fn recommended_effort(self) -> &'static str {
        match self {
            AnalysisKind::Sheet => "medium",
            AnalysisKind::Alert => "low",
            AnalysisKind::Report => "high",
        }
    }
}
