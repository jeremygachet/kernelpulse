//! Paramètres de l'application, persistés en JSON dans le répertoire de configuration.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    /// CPU (% d'un cœur) au-delà duquel un processus est « chaud ».
    pub cpu_sustained_pct: f32,
    /// Durée minimale (s) au-dessus du seuil CPU pour lever une alerte.
    pub cpu_sustained_secs: f64,
    /// Part de la RAM totale déclenchant un avertissement.
    pub mem_share_warn: f64,
    /// Part de la RAM totale déclenchant une alerte critique.
    pub mem_share_crit: f64,
    /// Fenêtre d'observation pour la détection de fuite mémoire (s).
    pub leak_window_secs: f64,
    /// Croissance minimale (octets/min) pour suspecter une fuite.
    pub leak_min_bytes_per_min: f64,
    /// Débit disque soutenu (octets/s) considéré comme une tempête d'I/O.
    pub io_bps: f64,
    pub io_sustained_secs: f64,
    /// Durée minimale en état `D` / zombie avant alerte (s).
    pub stuck_secs: f64,
    /// Nombre de terminaisons rapides du même programme pour une boucle de crash.
    pub crash_loop_count: usize,
    pub crash_loop_window_secs: f64,
    /// Nombre d'enfants directs déclenchant une alerte (fork bomb).
    pub max_children: usize,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            cpu_sustained_pct: 90.0,
            cpu_sustained_secs: 30.0,
            mem_share_warn: 0.25,
            mem_share_crit: 0.50,
            leak_window_secs: 300.0,
            leak_min_bytes_per_min: 2.0 * 1024.0 * 1024.0,
            io_bps: 50.0 * 1024.0 * 1024.0,
            io_sustained_secs: 30.0,
            stuck_secs: 15.0,
            crash_loop_count: 5,
            crash_loop_window_secs: 120.0,
            max_children: 200,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Intervalle de rafraîchissement (ms).
    pub refresh_ms: u64,
    /// Durée conservée en mémoire pour les graphes (s).
    pub memory_window_secs: f64,
    /// Intervalle d'écriture dans l'historique SQLite (s).
    pub persist_every_secs: f64,
    /// Rétention de l'historique persistant (jours).
    pub retention_days: u32,
    /// Nombre maximal de processus enregistrés par échantillon persistant.
    pub persist_top_n: usize,
    pub thresholds: Thresholds,
    /// Modèle Claude utilisé pour l'analyse IA.
    pub ai_model: String,
    /// Niveau d'effort de raisonnement (low | medium | high | xhigh | max).
    pub ai_effort: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            refresh_ms: 1000,
            memory_window_secs: 600.0,
            persist_every_secs: 10.0,
            retention_days: 7,
            persist_top_n: 30,
            thresholds: Thresholds::default(),
            ai_model: "claude-opus-5-5".into(),
            ai_effort: "high".into(),
        }
    }
}

pub fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("org", "process-manager", "process-manager")
}

pub fn config_path() -> Option<PathBuf> {
    project_dirs().map(|d| d.config_dir().join("settings.json"))
}

pub fn data_dir() -> PathBuf {
    project_dirs()
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Settings {
    pub fn load() -> Self {
        config_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = config_path()
            .ok_or_else(|| anyhow::anyhow!("répertoire de configuration introuvable"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}
