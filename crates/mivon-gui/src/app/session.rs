//! Shared Design Session — satu sumber kebenaran untuk revision artifact dan
//! status stale antar-workspace (lihat `doc/design_gui/15-integrasi-dan-roadmap.md`).
//!
//! Setiap artifact (elaborated design, simulasi, netlist/synthesis, VM) punya
//! revision ID. Perubahan RTL menaikkan `source_rev` dan menandai artifact
//! yang sudah ada sebagai `stale` — tidak menghapusnya diam-diam.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use super::navigation::WorkspaceId;

/// Jenis artifact yang dilacak provenance-nya.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactKind {
    Elaborated,
    Simulation,
    Netlist,
    Vm,
}

impl ArtifactKind {
    pub fn label(self) -> &'static str {
        match self {
            ArtifactKind::Elaborated => "elaborated",
            ArtifactKind::Simulation => "simulation",
            ArtifactKind::Netlist => "netlist",
            ArtifactKind::Vm => "vm",
        }
    }
}

/// Satu artifact dengan revision dan status stale.
#[derive(Debug, Clone)]
pub struct Artifact {
    pub kind: ArtifactKind,
    pub revision: u64,
    pub stale: bool,
    pub source: String,
}

/// Session desain bersama untuk keempat workspace.
#[derive(Debug, Clone, Default)]
pub struct DesignSession {
    /// ID project (nama folder/root saat dibuka).
    pub project_id: String,
    /// Revision source RTL. Naik saat compile ulang/source berubah.
    pub source_rev: u64,
    /// Build configuration ringkas (mis. `max_time=1000`).
    pub build_config: String,
    /// Fingerprint isi file source (`.sv`/`.svh`) terakhir yang diamati.
    pub source_fingerprint: String,
    pub elaborated: Option<Artifact>,
    pub simulation: Option<Artifact>,
    pub netlist: Option<Artifact>,
    pub vm: Option<Artifact>,
}

impl DesignSession {
    pub fn new(project_id: impl Into<String>) -> Self {
        Self {
            project_id: project_id.into(),
            source_rev: 1,
            build_config: String::new(),
            source_fingerprint: String::new(),
            elaborated: None,
            simulation: None,
            netlist: None,
            vm: None,
        }
    }

    /// Source RTL berubah: naikkan revision dan tandai artifact lama stale.
    pub fn mark_source_changed(&mut self) {
        self.source_rev += 1;
        for artifact in [
            &mut self.elaborated,
            &mut self.simulation,
            &mut self.netlist,
            &mut self.vm,
        ] {
            if artifact.is_some() {
                if let Some(a) = artifact {
                    a.stale = true;
                }
            }
        }
    }

    /// Amati fingerprint source. Bila berubah dari pengamatan sebelumnya,
    /// naikkan `source_rev` dan tandai artifact lama stale. Pengamatan pertama
    /// hanya menjadi baseline (tidak menaikkan revision). Mengembalikan `true`
    /// bila source benar-benar berubah.
    pub fn observe_source(&mut self, fingerprint: impl Into<String>) -> bool {
        let fp = fingerprint.into();
        if self.source_fingerprint.is_empty() {
            self.source_fingerprint = fp;
            return false;
        }
        if self.source_fingerprint == fp {
            return false;
        }
        self.source_fingerprint = fp;
        self.mark_source_changed();
        true
    }

    fn artifact_mut(&mut self, kind: ArtifactKind) -> &mut Option<Artifact> {
        match kind {
            ArtifactKind::Elaborated => &mut self.elaborated,
            ArtifactKind::Simulation => &mut self.simulation,
            ArtifactKind::Netlist => &mut self.netlist,
            ArtifactKind::Vm => &mut self.vm,
        }
    }

    fn artifact(&self, kind: ArtifactKind) -> Option<&Artifact> {
        match kind {
            ArtifactKind::Elaborated => self.elaborated.as_ref(),
            ArtifactKind::Simulation => self.simulation.as_ref(),
            ArtifactKind::Netlist => self.netlist.as_ref(),
            ArtifactKind::Vm => self.vm.as_ref(),
        }
    }

    /// Catat artifact baru dengan revision source saat ini (tidak stale).
    pub fn record(&mut self, kind: ArtifactKind, source: impl Into<String>) {
        let rev = self.source_rev;
        *self.artifact_mut(kind) = Some(Artifact {
            kind,
            revision: rev,
            stale: false,
            source: source.into(),
        });
    }

    pub fn revision_of(&self, kind: ArtifactKind) -> Option<u64> {
        self.artifact(kind).map(|a| a.revision)
    }

    pub fn is_stale(&self, kind: ArtifactKind) -> bool {
        self.artifact(kind).map(|a| a.stale).unwrap_or(false)
    }

    pub fn provenance_of(&self, kind: ArtifactKind) -> Option<&str> {
        self.artifact(kind).map(|a| a.source.as_str())
    }

    pub fn has(&self, kind: ArtifactKind) -> bool {
        self.artifact(kind).is_some()
    }

    /// Semua artifact yang saat ini berstatus stale.
    pub fn stale_artifacts(&self) -> Vec<ArtifactKind> {
        [
            ArtifactKind::Elaborated,
            ArtifactKind::Simulation,
            ArtifactKind::Netlist,
            ArtifactKind::Vm,
        ]
        .into_iter()
        .filter(|k| self.is_stale(*k))
        .collect()
    }

    pub fn any_stale(&self) -> bool {
        !self.stale_artifacts().is_empty()
    }

    /// Artifact stale yang relevan untuk workspace tertentu (termasuk
    /// dependency elaborated yang dikonsumsi workspace tersebut).
    pub fn stale_artifacts_for(&self, workspace: WorkspaceId) -> Vec<ArtifactKind> {
        let kinds: &[ArtifactKind] = match workspace {
            WorkspaceId::Editor => &[
                ArtifactKind::Elaborated,
                ArtifactKind::Simulation,
                ArtifactKind::Netlist,
                ArtifactKind::Vm,
            ],
            WorkspaceId::Simulation => &[ArtifactKind::Elaborated, ArtifactKind::Simulation],
            WorkspaceId::Synthesis => &[ArtifactKind::Elaborated, ArtifactKind::Netlist],
            WorkspaceId::Vm => &[ArtifactKind::Elaborated, ArtifactKind::Vm],
        };
        kinds
            .iter()
            .copied()
            .filter(|k| self.is_stale(*k))
            .collect()
    }

    pub fn workspace_stale(&self, workspace: WorkspaceId) -> bool {
        !self.stale_artifacts_for(workspace).is_empty()
    }
}

/// Fingerprint deterministik dari isi file source (path terurut + ukuran +
/// hash konten). Dipakai untuk mendeteksi perubahan RTL tanpa bergantung
/// pada timestamp filesystem.
pub fn fingerprint_paths(paths: &[PathBuf]) -> String {
    let mut sorted: Vec<&PathBuf> = paths.iter().collect();
    sorted.sort();
    let mut hasher = DefaultHasher::new();
    for path in sorted {
        path.to_string_lossy().hash(&mut hasher);
        match std::fs::read(path) {
            Ok(bytes) => {
                bytes.len().hash(&mut hasher);
                bytes.hash(&mut hasher);
            }
            Err(_) => "missing".hash(&mut hasher),
        }
    }
    format!("{:016x}", hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_artifact_is_not_stale() {
        let mut s = DesignSession::new("demo");
        s.record(ArtifactKind::Elaborated, "compile");
        assert_eq!(s.revision_of(ArtifactKind::Elaborated), Some(1));
        assert!(!s.is_stale(ArtifactKind::Elaborated));
    }

    #[test]
    fn source_change_marks_existing_artifacts_stale() {
        let mut s = DesignSession::new("demo");
        s.record(ArtifactKind::Elaborated, "compile");
        s.record(ArtifactKind::Simulation, "sim");
        s.mark_source_changed();
        assert_eq!(s.source_rev, 2);
        assert!(s.is_stale(ArtifactKind::Elaborated));
        assert!(s.is_stale(ArtifactKind::Simulation));
        assert_eq!(s.revision_of(ArtifactKind::Elaborated), Some(1));
    }

    #[test]
    fn rerecord_refreshes_revision_and_clears_stale() {
        let mut s = DesignSession::new("demo");
        s.record(ArtifactKind::Netlist, "synth");
        s.mark_source_changed();
        assert!(s.is_stale(ArtifactKind::Netlist));
        s.record(ArtifactKind::Netlist, "synth");
        assert!(!s.is_stale(ArtifactKind::Netlist));
        assert_eq!(s.revision_of(ArtifactKind::Netlist), Some(2));
    }

    #[test]
    fn missing_artifact_has_no_revision() {
        let s = DesignSession::new("demo");
        assert!(!s.has(ArtifactKind::Vm));
        assert_eq!(s.revision_of(ArtifactKind::Vm), None);
        assert!(!s.is_stale(ArtifactKind::Vm));
    }

    #[test]
    fn observe_source_baseline_then_change_marks_stale() {
        let mut s = DesignSession::new("demo");
        s.record(ArtifactKind::Elaborated, "compile");
        s.record(ArtifactKind::Netlist, "synth");
        assert!(!s.observe_source("fp-a"));
        assert_eq!(s.source_rev, 1);
        assert!(!s.is_stale(ArtifactKind::Elaborated));
        assert!(!s.observe_source("fp-a"));
        assert_eq!(s.source_rev, 1);
        assert!(s.observe_source("fp-b"));
        assert_eq!(s.source_rev, 2);
        assert!(s.is_stale(ArtifactKind::Elaborated));
        assert!(s.is_stale(ArtifactKind::Netlist));
        assert!(!s.observe_source("fp-b"));
        assert_eq!(s.source_rev, 2);
    }

    #[test]
    fn workspace_stale_includes_dependency() {
        let mut s = DesignSession::new("demo");
        s.record(ArtifactKind::Elaborated, "compile");
        s.record(ArtifactKind::Simulation, "sim");
        s.record(ArtifactKind::Netlist, "synth");
        s.record(ArtifactKind::Vm, "vm");
        s.mark_source_changed();
        assert!(s.workspace_stale(WorkspaceId::Editor));
        assert!(s.workspace_stale(WorkspaceId::Simulation));
        assert!(s.workspace_stale(WorkspaceId::Synthesis));
        assert!(s.workspace_stale(WorkspaceId::Vm));
        assert_eq!(s.stale_artifacts().len(), 4);
        assert_eq!(
            s.stale_artifacts_for(WorkspaceId::Vm),
            vec![ArtifactKind::Elaborated, ArtifactKind::Vm]
        );
        // Rerecord elaborated + netlist saja: simulation & vm tetap stale.
        s.record(ArtifactKind::Elaborated, "compile");
        s.record(ArtifactKind::Netlist, "synth");
        assert!(!s.workspace_stale(WorkspaceId::Synthesis));
        assert!(s.workspace_stale(WorkspaceId::Simulation));
        assert!(s.workspace_stale(WorkspaceId::Vm));
    }

    #[test]
    fn fingerprint_changes_with_content() {
        let dir = std::env::temp_dir().join(format!(
            "mivon_gui_fp_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.sv");
        let b = dir.join("b.sv");
        std::fs::write(&a, "module a; endmodule\n").unwrap();
        std::fs::write(&b, "module b; endmodule\n").unwrap();
        let fp1 = fingerprint_paths(&[a.clone(), b.clone()]);
        let fp2 = fingerprint_paths(&[b.clone(), a.clone()]);
        assert_eq!(fp1, fp2, "urutan path tidak boleh mempengaruhi fingerprint");
        std::fs::write(&a, "module a; wire x; endmodule\n").unwrap();
        let fp3 = fingerprint_paths(&[a.clone(), b.clone()]);
        assert_ne!(fp1, fp3);
        std::fs::remove_dir_all(&dir).ok();
    }
}
