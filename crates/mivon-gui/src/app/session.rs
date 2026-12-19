//! Shared Design Session — satu sumber kebenaran untuk revision artifact dan
//! status stale antar-workspace (lihat `doc/design_gui/15-integrasi-dan-roadmap.md`).
//!
//! Setiap artifact (elaborated design, simulasi, netlist/synthesis, VM) punya
//! revision ID. Perubahan RTL menaikkan `source_rev` dan menandai artifact
//! yang sudah ada sebagai `stale` — tidak menghapusnya diam-diam.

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
}
