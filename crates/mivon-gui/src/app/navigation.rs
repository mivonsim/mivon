//! Navigasi Mivon GUI 2.0: 4 workspace dan 50 halaman (fitur) sesuai
//! `doc/design_gui/00-index.md`.
//!
//! Satu sumber kebenaran untuk nomor, label, dan pemilik workspace setiap
//! halaman. Shell (sidebar/navbar) dan dispatcher halaman membaca dari sini.

/// Empat workspace utama di global sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceId {
    Editor,
    Simulation,
    Synthesis,
    Vm,
}

impl WorkspaceId {
    pub const ALL: [WorkspaceId; 4] = [
        WorkspaceId::Editor,
        WorkspaceId::Simulation,
        WorkspaceId::Synthesis,
        WorkspaceId::Vm,
    ];

    /// Tag pendek untuk rail/sidebar.
    pub fn tag(self) -> &'static str {
        match self {
            WorkspaceId::Editor => "EDITOR",
            WorkspaceId::Simulation => "SIMULATION",
            WorkspaceId::Synthesis => "SYNTHESIS",
            WorkspaceId::Vm => "VM",
        }
    }

    /// Jumlah fitur navigasi.
    pub fn feature_count(self) -> usize {
        match self {
            WorkspaceId::Editor => 8,
            WorkspaceId::Simulation => 12,
            WorkspaceId::Synthesis => 14,
            WorkspaceId::Vm => 16,
        }
    }

    /// Halaman pertama workspace (default saat workspace dipilih).
    pub fn first_page(self) -> PageId {
        match self {
            WorkspaceId::Editor => PageId::EditorExplorer,
            WorkspaceId::Simulation => PageId::SimOverview,
            WorkspaceId::Synthesis => PageId::SynthOverview,
            WorkspaceId::Vm => PageId::VmOverview,
        }
    }
}

/// Semua workspace berurutan (rail sidebar).
pub const ALL_WORKSPACES: [WorkspaceId; 4] = WorkspaceId::ALL;

/// 50 tujuan navigasi (nomor 1..=50).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageId {
    // EDITOR (8)
    EditorExplorer,
    EditorEditor,
    EditorOutline,
    EditorSymbolSearch,
    EditorIntelligence,
    EditorLintDiagnostics,
    EditorDependencyGraph,
    EditorRefactoring,
    // SIMULATION (12)
    SimOverview,
    SimRunControl,
    SimTestbench,
    SimWaveform,
    SimSignalBrowser,
    SimTimeController,
    SimEventInspector,
    SimProcessMonitor,
    SimAssertionMonitor,
    SimCoverage,
    SimReplayStudio,
    SimReports,
    // SYNTHESIS (14)
    SynthOverview,
    SynthSourceAnalysis,
    SynthElaboration,
    SynthDesignHierarchy,
    SynthProcessLowering,
    SynthLogicOptimization,
    SynthBooleanAnalysis,
    SynthFsmExtraction,
    SynthTechnologyMapping,
    SynthNetlistViewer,
    SynthTimingAnalysis,
    SynthAreaAnalysis,
    SynthPowerAnalysis,
    SynthReports,
    // VM (16)
    VmOverview,
    VmManager,
    VmHardwareProfile,
    VmCpuConfiguration,
    VmMemoryManager,
    VmBusInterconnect,
    VmPeripheralManager,
    VmClockReset,
    VmDeviceTree,
    VmBootManager,
    VmStorageManager,
    VmNetworkManager,
    VmRuntimeMonitor,
    VmHardwareDebugger,
    VmSnapshots,
    VmReports,
}

/// Semua halaman berurutan nomor 01..50.
pub const ALL_PAGES: [PageId; 50] = [
    PageId::EditorExplorer,
    PageId::EditorEditor,
    PageId::EditorOutline,
    PageId::EditorSymbolSearch,
    PageId::EditorIntelligence,
    PageId::EditorLintDiagnostics,
    PageId::EditorDependencyGraph,
    PageId::EditorRefactoring,
    PageId::SimOverview,
    PageId::SimRunControl,
    PageId::SimTestbench,
    PageId::SimWaveform,
    PageId::SimSignalBrowser,
    PageId::SimTimeController,
    PageId::SimEventInspector,
    PageId::SimProcessMonitor,
    PageId::SimAssertionMonitor,
    PageId::SimCoverage,
    PageId::SimReplayStudio,
    PageId::SimReports,
    PageId::SynthOverview,
    PageId::SynthSourceAnalysis,
    PageId::SynthElaboration,
    PageId::SynthDesignHierarchy,
    PageId::SynthProcessLowering,
    PageId::SynthLogicOptimization,
    PageId::SynthBooleanAnalysis,
    PageId::SynthFsmExtraction,
    PageId::SynthTechnologyMapping,
    PageId::SynthNetlistViewer,
    PageId::SynthTimingAnalysis,
    PageId::SynthAreaAnalysis,
    PageId::SynthPowerAnalysis,
    PageId::SynthReports,
    PageId::VmOverview,
    PageId::VmManager,
    PageId::VmHardwareProfile,
    PageId::VmCpuConfiguration,
    PageId::VmMemoryManager,
    PageId::VmBusInterconnect,
    PageId::VmPeripheralManager,
    PageId::VmClockReset,
    PageId::VmDeviceTree,
    PageId::VmBootManager,
    PageId::VmStorageManager,
    PageId::VmNetworkManager,
    PageId::VmRuntimeMonitor,
    PageId::VmHardwareDebugger,
    PageId::VmSnapshots,
    PageId::VmReports,
];

impl PageId {
    pub fn workspace(self) -> WorkspaceId {
        use PageId::*;
        match self {
            EditorExplorer
            | EditorEditor
            | EditorOutline
            | EditorSymbolSearch
            | EditorIntelligence
            | EditorLintDiagnostics
            | EditorDependencyGraph
            | EditorRefactoring => WorkspaceId::Editor,
            SimOverview | SimRunControl | SimTestbench | SimWaveform | SimSignalBrowser
            | SimTimeController | SimEventInspector | SimProcessMonitor | SimAssertionMonitor
            | SimCoverage | SimReplayStudio | SimReports => WorkspaceId::Simulation,
            SynthOverview
            | SynthSourceAnalysis
            | SynthElaboration
            | SynthDesignHierarchy
            | SynthProcessLowering
            | SynthLogicOptimization
            | SynthBooleanAnalysis
            | SynthFsmExtraction
            | SynthTechnologyMapping
            | SynthNetlistViewer
            | SynthTimingAnalysis
            | SynthAreaAnalysis
            | SynthPowerAnalysis
            | SynthReports => WorkspaceId::Synthesis,
            VmOverview | VmManager | VmHardwareProfile | VmCpuConfiguration | VmMemoryManager
            | VmBusInterconnect | VmPeripheralManager | VmClockReset | VmDeviceTree
            | VmBootManager | VmStorageManager | VmNetworkManager | VmRuntimeMonitor
            | VmHardwareDebugger | VmSnapshots | VmReports => WorkspaceId::Vm,
        }
    }

    /// Nomor fitur 1..=50.
    pub fn number(self) -> usize {
        ALL_PAGES
            .iter()
            .position(|p| *p == self)
            .map(|i| i + 1)
            .unwrap_or(0)
    }

    /// Label tombol navbar.
    pub fn label(self) -> &'static str {
        use PageId::*;
        match self {
            EditorExplorer => "Explorer",
            EditorEditor => "Editor",
            EditorOutline => "Outline",
            EditorSymbolSearch => "Symbol Search",
            EditorIntelligence => "Code Intelligence",
            EditorLintDiagnostics => "Lint & Diagnostics",
            EditorDependencyGraph => "Dependency Graph",
            EditorRefactoring => "Refactoring",
            SimOverview => "Overview",
            SimRunControl => "Run Control",
            SimTestbench => "Testbench",
            SimWaveform => "Waveform",
            SimSignalBrowser => "Signals",
            SimTimeController => "Time",
            SimEventInspector => "Events",
            SimProcessMonitor => "Processes",
            SimAssertionMonitor => "Assertions",
            SimCoverage => "Coverage",
            SimReplayStudio => "Replay",
            SimReports => "Reports",
            SynthOverview => "Overview",
            SynthSourceAnalysis => "Source",
            SynthElaboration => "Elaboration",
            SynthDesignHierarchy => "Hierarchy",
            SynthProcessLowering => "Lowering",
            SynthLogicOptimization => "Optimization",
            SynthBooleanAnalysis => "Boolean",
            SynthFsmExtraction => "FSM",
            SynthTechnologyMapping => "Mapping",
            SynthNetlistViewer => "Netlist",
            SynthTimingAnalysis => "Timing",
            SynthAreaAnalysis => "Area",
            SynthPowerAnalysis => "Power",
            SynthReports => "Reports",
            VmOverview => "Overview",
            VmManager => "Manager",
            VmHardwareProfile => "HW Profile",
            VmCpuConfiguration => "CPU",
            VmMemoryManager => "Memory",
            VmBusInterconnect => "Bus",
            VmPeripheralManager => "Peripherals",
            VmClockReset => "Clock & Reset",
            VmDeviceTree => "Device Tree",
            VmBootManager => "Boot",
            VmStorageManager => "Storage",
            VmNetworkManager => "Network",
            VmRuntimeMonitor => "Runtime",
            VmHardwareDebugger => "Debugger",
            VmSnapshots => "Snapshots",
            VmReports => "Reports",
        }
    }
}

/// Daftar halaman milik satu workspace, urut nomor.
pub fn pages_of(ws: WorkspaceId) -> Vec<PageId> {
    ALL_PAGES
        .iter()
        .copied()
        .filter(|p| p.workspace() == ws)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifty_pages_unique_and_numbered() {
        assert_eq!(ALL_PAGES.len(), 50);
        for (i, page) in ALL_PAGES.iter().enumerate() {
            assert_eq!(page.number(), i + 1, "nomor halaman {:?}", page);
        }
        let mut seen = std::collections::HashSet::new();
        for page in ALL_PAGES {
            assert!(seen.insert(page), "halaman duplikat {:?}", page);
        }
    }

    #[test]
    fn workspace_counts_match_design() {
        assert_eq!(pages_of(WorkspaceId::Editor).len(), 8);
        assert_eq!(pages_of(WorkspaceId::Simulation).len(), 12);
        assert_eq!(pages_of(WorkspaceId::Synthesis).len(), 14);
        assert_eq!(pages_of(WorkspaceId::Vm).len(), 16);
    }

    #[test]
    fn numbering_ranges_per_workspace() {
        let editor: Vec<_> = pages_of(WorkspaceId::Editor)
            .iter()
            .map(|p| p.number())
            .collect();
        assert_eq!(editor, (1..=8).collect::<Vec<_>>());
        let sim: Vec<_> = pages_of(WorkspaceId::Simulation)
            .iter()
            .map(|p| p.number())
            .collect();
        assert_eq!(sim, (9..=20).collect::<Vec<_>>());
        let synth: Vec<_> = pages_of(WorkspaceId::Synthesis)
            .iter()
            .map(|p| p.number())
            .collect();
        assert_eq!(synth, (21..=34).collect::<Vec<_>>());
        let vm: Vec<_> = pages_of(WorkspaceId::Vm)
            .iter()
            .map(|p| p.number())
            .collect();
        assert_eq!(vm, (35..=50).collect::<Vec<_>>());
    }
}
