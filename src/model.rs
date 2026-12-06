//! Types de données partagés entre la collecte, l'historique, l'analyse et l'interface.

use serde::{Deserialize, Serialize};

pub type Pid = u32;

/// État simplifié d'un processus (indépendant de la plateforme).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProcState {
    Running,
    Sleeping,
    /// Sommeil non interruptible (état `D` sous Linux) : souvent bloqué sur une I/O.
    DiskSleep,
    Stopped,
    Zombie,
    Idle,
    Other,
}

impl ProcState {
    /// Lettre façon `ps` / htop.
    pub fn letter(self) -> &'static str {
        match self {
            ProcState::Running => "R",
            ProcState::Sleeping => "S",
            ProcState::DiskSleep => "D",
            ProcState::Stopped => "T",
            ProcState::Zombie => "Z",
            ProcState::Idle => "I",
            ProcState::Other => "?",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ProcState::Running => "En cours",
            ProcState::Sleeping => "En attente",
            ProcState::DiskSleep => "Bloqué (I/O)",
            ProcState::Stopped => "Arrêté",
            ProcState::Zombie => "Zombie",
            ProcState::Idle => "Inactif",
            ProcState::Other => "Autre",
        }
    }
}

/// Photo d'un processus à un instant donné.
#[derive(Debug, Clone)]
pub struct ProcInfo {
    pub pid: Pid,
    pub ppid: Option<Pid>,
    pub name: String,
    pub exe: Option<String>,
    pub cmd: Vec<String>,
    pub user: Option<String>,
    pub state: ProcState,
    /// CPU en % d'un cœur (comme htop : peut dépasser 100 %).
    pub cpu: f32,
    /// Mémoire résidente (octets).
    pub mem: u64,
    /// Mémoire virtuelle (octets).
    pub vmem: u64,
    pub threads: Option<usize>,
    /// Débit de lecture disque (octets/s).
    pub read_bps: f64,
    /// Débit d'écriture disque (octets/s).
    pub write_bps: f64,
    /// Date de démarrage (secondes Unix).
    pub start_time: u64,
    /// Durée d'exécution (secondes).
    pub run_time: u64,
    /// Priorité façon `nice` (-20..19 ; classe de priorité convertie sous Windows).
    pub nice: Option<i32>,
}

impl ProcInfo {
    pub fn command_line(&self) -> String {
        if self.cmd.is_empty() {
            self.exe.clone().unwrap_or_else(|| self.name.clone())
        } else {
            self.cmd.join(" ")
        }
    }
}

/// Métriques globales du système.
#[derive(Debug, Clone, Default)]
pub struct SystemStats {
    /// Horodatage (secondes Unix, fractionnaire).
    pub ts: f64,
    pub cpu_total: f32,
    pub per_core: Vec<f32>,
    pub mem_total: u64,
    pub mem_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub load: [f64; 3],
    pub uptime: u64,
    pub proc_count: usize,
    pub thread_count: usize,
    pub running_count: usize,
    pub host_name: String,
    pub os_name: String,
}

/// Une collecte complète : système + processus.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub system: SystemStats,
    pub processes: Vec<ProcInfo>,
}

/// Événement de cycle de vie d'un processus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcEventKind {
    Started,
    Exited,
}

impl ProcEventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProcEventKind::Started => "start",
            ProcEventKind::Exited => "exit",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProcEvent {
    pub ts: f64,
    pub pid: Pid,
    pub name: String,
    pub kind: ProcEventKind,
    /// Durée de vie connue au moment de l'événement (secondes).
    pub lifetime: f64,
    pub cmd: String,
}

pub fn now_ts() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Formatage lisible d'une taille en octets (Kio, Mio, Gio…).
pub fn fmt_bytes(b: u64) -> String {
    const UNITS: [&str; 6] = ["o", "Kio", "Mio", "Gio", "Tio", "Pio"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{b} o")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

pub fn fmt_rate(bps: f64) -> String {
    if bps < 1.0 {
        "0".into()
    } else {
        format!("{}/s", fmt_bytes(bps as u64))
    }
}

/// Durée au format htop : `1d 02:03:04` ou `02:03:04`.
pub fn fmt_duration(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if d > 0 {
        format!("{d}j {h:02}:{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_formatting() {
        assert_eq!(fmt_bytes(512), "512 o");
        assert_eq!(fmt_bytes(1536), "1.5 Kio");
        assert_eq!(fmt_bytes(3 * 1024 * 1024 * 1024), "3.0 Gio");
    }

    #[test]
    fn duration_formatting() {
        assert_eq!(fmt_duration(59), "00:00:59");
        assert_eq!(fmt_duration(3_723), "01:02:03");
        assert_eq!(fmt_duration(90_000), "1j 01:00:00");
    }
}
