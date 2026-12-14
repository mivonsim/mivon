//! State persisten sebuah machine (`state.json`).
//!
//! Status lifecycle mengikuti `doc/emulator/09-cli.md`:
//! `created → stopped → running → stopped` (reset mengembalikan ke stopped).

use serde::{Deserialize, Serialize};

/// Status lifecycle machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MachineStatus {
    /// Baru dibuat, belum pernah dijalankan.
    Created,
    /// Pernah berjalan / siap dijalankan.
    Stopped,
    /// Sedang berjalan.
    Running,
}

impl MachineStatus {
    pub fn label(&self) -> &'static str {
        match self {
            MachineStatus::Created => "created",
            MachineStatus::Stopped => "stopped",
            MachineStatus::Running => "running",
        }
    }
}

/// Isi `state.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineState {
    pub name: String,
    pub status: MachineStatus,
    /// Nama file konfigurasi relatif terhadap direktori machine.
    #[serde(default = "default_config")]
    pub config: String,
    /// Unix timestamp (detik) saat dibuat.
    #[serde(default)]
    pub created_at: u64,
    /// Unix timestamp (detik) perubahan terakhir.
    #[serde(default)]
    pub updated_at: u64,
}

fn default_config() -> String {
    "machine.toml".to_string()
}

impl MachineState {
    pub fn new(name: impl Into<String>, status: MachineStatus, now: u64) -> Self {
        Self {
            name: name.into(),
            status,
            config: default_config(),
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&MachineStatus::Created).unwrap(),
            "\"created\""
        );
        assert_eq!(
            serde_json::to_string(&MachineStatus::Running).unwrap(),
            "\"running\""
        );
    }

    #[test]
    fn state_roundtrip() {
        let s = MachineState::new("vm1", MachineStatus::Stopped, 42);
        let json = serde_json::to_string(&s).unwrap();
        let back: MachineState = serde_json::from_str(&json).unwrap();
        assert_eq!(s, back);
        assert_eq!(back.config, "machine.toml");
    }
}
