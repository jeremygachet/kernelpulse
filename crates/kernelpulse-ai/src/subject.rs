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

impl AnalysisKind {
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
