//! Help topics of the advanced view: the columns of the process table, the fields of the details
//! panel, each kind of anomaly, the "ignore" rule and the blocks of the Diagnostic tab.
//!
//! The mapping topic -> catalog keys is an exhaustive `match`: a column, an anomaly kind or a
//! topic added later cannot compile without its keys. Whether the keys have a French and an
//! English text is checked by the tests of `tests/help_table.rs`.

use kernelpulse_core::analyzer::AnomalyKind;

use super::topics::TopicKeys;
use crate::ui::columns::ColumnId;

/// Topics explained next to the process table and the screens around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableTopic {
    /// A column of the process table (one topic per [`ColumnId`]).
    Column(ColumnId),
    /// The PID and parent PID of the details panel.
    DetailIds,
    /// Resident and virtual memory of the details panel.
    DetailMemory,
    /// Disk read and write of the details panel.
    DetailDisk,
    /// Start time of the details panel.
    DetailStarted,
    /// Running time of the details panel.
    DetailDuration,
    /// Executable path of the details panel.
    DetailExe,
    /// A kind of anomaly (one topic per [`AnomalyKind`]).
    Anomaly(AnomalyKind),
    /// What "Ignore…" does.
    Ignore,
    /// Hardware block of the Diagnostic tab.
    DiagInventory,
    /// Activity block of the Diagnostic tab.
    DiagActivity,
    /// Capabilities block of the Diagnostic tab.
    DiagCapabilities,
    /// Collector block of the Diagnostic tab.
    DiagCollector,
    /// History database block of the Diagnostic tab.
    DiagDatabase,
    /// Notifications block of the Diagnostic tab.
    DiagNotifications,
    /// AI provider block of the Diagnostic tab.
    DiagAi,
}

macro_rules! keys {
    ($name:literal) => {
        TopicKeys {
            title: concat!("help_table.", $name, ".title"),
            body: concat!("help_table.", $name, ".body"),
        }
    };
}

impl TableTopic {
    /// Every topic, in display order.
    pub const ALL: &'static [TableTopic] = &[
        TableTopic::Column(ColumnId::Pid),
        TableTopic::Column(ColumnId::User),
        TableTopic::Column(ColumnId::Nice),
        TableTopic::Column(ColumnId::State),
        TableTopic::Column(ColumnId::Cpu),
        TableTopic::Column(ColumnId::Gpu),
        TableTopic::Column(ColumnId::Mem),
        TableTopic::Column(ColumnId::Threads),
        TableTopic::Column(ColumnId::Read),
        TableTopic::Column(ColumnId::Write),
        TableTopic::Column(ColumnId::Time),
        TableTopic::Column(ColumnId::Name),
        TableTopic::Column(ColumnId::Command),
        TableTopic::DetailIds,
        TableTopic::DetailMemory,
        TableTopic::DetailDisk,
        TableTopic::DetailStarted,
        TableTopic::DetailDuration,
        TableTopic::DetailExe,
        TableTopic::Anomaly(AnomalyKind::SustainedCpu),
        TableTopic::Anomaly(AnomalyKind::MemoryHog),
        TableTopic::Anomaly(AnomalyKind::MemoryLeak),
        TableTopic::Anomaly(AnomalyKind::Zombie),
        TableTopic::Anomaly(AnomalyKind::StuckIo),
        TableTopic::Anomaly(AnomalyKind::IoStorm),
        TableTopic::Anomaly(AnomalyKind::CrashLoop),
        TableTopic::Anomaly(AnomalyKind::ForkBomb),
        TableTopic::Anomaly(AnomalyKind::Impersonation),
        TableTopic::Anomaly(AnomalyKind::NewApplication),
        TableTopic::Ignore,
        TableTopic::DiagInventory,
        TableTopic::DiagActivity,
        TableTopic::DiagCapabilities,
        TableTopic::DiagCollector,
        TableTopic::DiagDatabase,
        TableTopic::DiagNotifications,
        TableTopic::DiagAi,
    ];

    /// Catalog keys of the topic.
    pub const fn keys(self) -> TopicKeys {
        match self {
            TableTopic::Column(c) => match c {
                ColumnId::Pid => keys!("column.pid"),
                ColumnId::User => keys!("column.user"),
                ColumnId::Nice => keys!("column.nice"),
                ColumnId::State => keys!("column.state"),
                ColumnId::Cpu => keys!("column.cpu"),
                ColumnId::Gpu => keys!("column.gpu"),
                ColumnId::Mem => keys!("column.mem"),
                ColumnId::Threads => keys!("column.threads"),
                ColumnId::Read => keys!("column.read"),
                ColumnId::Write => keys!("column.write"),
                ColumnId::Time => keys!("column.time"),
                ColumnId::Name => keys!("column.name"),
                ColumnId::Command => keys!("column.command"),
            },
            TableTopic::DetailIds => keys!("detail.ids"),
            TableTopic::DetailMemory => keys!("detail.memory"),
            TableTopic::DetailDisk => keys!("detail.disk"),
            TableTopic::DetailStarted => keys!("detail.started"),
            TableTopic::DetailDuration => keys!("detail.duration"),
            TableTopic::DetailExe => keys!("detail.exe"),
            TableTopic::Anomaly(k) => match k {
                AnomalyKind::SustainedCpu => keys!("anomaly.sustained_cpu"),
                AnomalyKind::MemoryHog => keys!("anomaly.memory_hog"),
                AnomalyKind::MemoryLeak => keys!("anomaly.memory_leak"),
                AnomalyKind::Zombie => keys!("anomaly.zombie"),
                AnomalyKind::StuckIo => keys!("anomaly.stuck_io"),
                AnomalyKind::IoStorm => keys!("anomaly.io_storm"),
                AnomalyKind::CrashLoop => keys!("anomaly.crash_loop"),
                AnomalyKind::ForkBomb => keys!("anomaly.fork_bomb"),
                AnomalyKind::Impersonation => keys!("anomaly.impersonation"),
                AnomalyKind::NewApplication => keys!("anomaly.new_application"),
            },
            TableTopic::Ignore => keys!("ignore"),
            TableTopic::DiagInventory => keys!("diag.inventory"),
            TableTopic::DiagActivity => keys!("diag.activity"),
            TableTopic::DiagCapabilities => keys!("diag.capabilities"),
            TableTopic::DiagCollector => keys!("diag.collector"),
            TableTopic::DiagDatabase => keys!("diag.database"),
            TableTopic::DiagNotifications => keys!("diag.notifications"),
            TableTopic::DiagAi => keys!("diag.ai"),
        }
    }
}
