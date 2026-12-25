//! State GUI — data workspace untuk Mivon Hardware Investigation Workbench.
//!
//! State ini difokuskan pada perilaku hardware (state, event, signal,
//! hierarchy, timing, transaksi, dependensi, failure), bukan kumpulan file HDL.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use mivon_ir::IrDesign;

/// Node pohon hierarki desain (rekursif).
#[derive(Debug, Clone)]
pub struct DesignNode {
    pub name: String,
    pub path: String,
    pub is_module: bool,
    pub children: Vec<DesignNode>,
}

/// Jenis sinyal dalam Design Explorer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalKind {
    Wire,
    Reg,
    Logic,
    Input,
    Output,
    Inout,
}

/// Informasi sinyal untuk Signal Explorer.
#[derive(Debug, Clone)]
pub struct SignalInfo {
    pub name: String,
    pub width: usize,
    pub kind: SignalKind,
    pub hierarchy_path: String,
    pub driver: Option<String>,
    pub fanout: usize,
    pub activity_level: f32,
    pub event_count: u64,
    pub clock_domain: Option<String>,
    pub reset_dependency: bool,
}

/// Satu baris diagnostik (Problems / Findings).
#[derive(Debug, Clone)]
pub struct DiagEntry {
    pub file: String,
    pub line: usize,
    pub message: String,
    pub level: DiagLevel,
    pub fix: Option<QuickFix>,
}

/// Level diagnostik — konsisten dengan mivon-core::diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagLevel {
    Fatal,
    Bug,
    Error,
    Warning,
    Note,
    Info,
    Help,
    Trace,
    Debug,
}

/// Aksi perbaikan otomatis (Quick Fix).
#[derive(Debug, Clone)]
pub enum QuickFixKind {
    RemoveLine,
    BlockingToNonBlocking,
}

/// Aksi perbaikan otomatis yang ditawarkan pada satu diagnostic.
#[derive(Debug, Clone)]
pub struct QuickFix {
    pub action: String,
    pub kind: QuickFixKind,
}

/// Hasil simulasi (dikirim dari worker).
#[derive(Debug, Clone, Default)]
pub struct SimInfo {
    pub signals: Vec<SignalRow>,
    pub cycles: u64,
    pub sim_time_ms: f64,
    pub waveform: Vec<WaveformSignal>,
    pub delta_cycles: u64,
    pub events_processed: u64,
    pub processes_evaluated: u64,
    pub nba_commits: u64,
    pub sensitive_triggers: u64,
    pub events_per_delta: f64,
    pub coverage: CoverageInfo,
    pub coverage_line_hits: HashMap<usize, u64>,
    pub assertions: Vec<AssertionRow>,
    pub debug_events: Vec<String>,
}

/// Satu baris sinyal hasil simulasi.
#[derive(Debug, Clone)]
pub struct SignalRow {
    pub name: String,
    pub width: usize,
    pub value: String,
    pub kind: String,
}

/// Satu sinyal waveform dengan trace transisi nilai.
#[derive(Debug, Clone)]
pub struct WaveformSignal {
    pub name: String,
    pub width: usize,
    pub trace: Vec<(u64, String)>,
}

/// Ringkasan coverage hasil simulasi.
#[derive(Debug, Clone, Default)]
pub struct CoverageInfo {
    pub line_items: u64,
    pub line_hits: u64,
    pub toggle_signals: u64,
    pub toggle_transitions: u64,
    pub branch_total: u64,
    pub branch_covered: u64,
    pub branch_percent: f64,
    pub fsm_signals: u64,
    pub fsm_states: u64,
    pub covergroups: Vec<CovergroupRow>,
}

impl CoverageInfo {
    pub fn line_percent(&self) -> f64 {
        if self.line_items == 0 {
            0.0
        } else {
            self.line_hits as f64 / self.line_items as f64 * 100.0
        }
    }

    pub fn toggle_percent(&self) -> f64 {
        if self.toggle_signals == 0 {
            0.0
        } else {
            self.toggle_transitions as f64 / self.toggle_signals as f64 * 100.0
        }
    }
}

/// Satu baris hasil coverage covergroup.
#[derive(Debug, Clone)]
pub struct CovergroupRow {
    pub name: String,
    pub total: u64,
    pub hits: u64,
}

/// Satu bin coverage untuk detail.
#[derive(Debug, Clone)]
pub struct CoverageBin {
    pub name: String,
    pub cover_type: String, // "Line", "Toggle", "FSM", "Functional", "Assertion", "Cross"
    pub covered: u64,
    pub total: u64,
    pub hit_count: u64,
    pub last_hit: Option<u64>,
    pub is_covered: bool,
}

/// Satu assertion dievaluasi simulasi.
#[derive(Debug, Clone)]
pub struct AssertionRow {
    pub line: usize,
    pub col: usize,
    pub pass: u64,
    pub fail: u64,
}

/// Event timeline.
#[derive(Debug, Clone)]
pub struct TraceEvent {
    pub name: String,
    pub width: usize,
    pub t: u64,
    pub value: String,
}

/// Jenis profil pengukuran sinyal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignalRecordingProfile {
    #[default]
    Minimal,
    Debug,
    FullTrace,
    Custom,
}

/// Konfigurasi penyimpanan trace.
#[derive(Debug, Clone, Default)]
pub struct TraceStorageConfig {
    pub trace_size_gb: f64,
    pub disk_quota_gb: f64,
    pub retention_days: u32,
    pub trace_compression: bool,
    pub selective_signal_recording: bool,
    pub event_filtering: bool,
    pub current_usage_gb: f64,
}

/// Statistik penyimpanan trace.
#[derive(Debug, Clone, Default)]
pub struct TraceStorageStats {
    pub trace_size_gb: f64,
    pub disk_quota_gb: f64,
    pub current_usage_gb: f64,
    pub usage_percent: f64,
    pub retention_days: u32,
    pub signal_count: usize,
    pub event_count: u64,
    pub is_over_quota: bool,
}

/// Konfigurasi selektif rekaman sinyal.
#[derive(Debug, Clone, Default)]
pub struct SelectiveSignalRecording {
    pub enabled: bool,
    pub record_all_signals: bool,
    pub selected_signals: Vec<String>,
    pub record_clock_signals: bool,
    pub record_reset_signals: bool,
    pub record_bus_signals: bool,
    pub record_custom_signals: Vec<String>,
}

/// Konfigurasi Data & Trace Management lengkap.
#[derive(Debug, Clone, Default)]
pub struct DataTraceManagement {
    pub storage_config: TraceStorageConfig,
    pub storage_stats: TraceStorageStats,
    pub recording_profile: SignalRecordingProfile,
    pub selective_recording: SelectiveSignalRecording,
    pub cleanup_runs: bool,
    pub archive_enabled: bool,
    pub export_enabled: bool,
    pub database_integrity_check: bool,
}

/// Satu state dalam FSM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainTab {
    Overview,
    DesignExplorer,
    Simulation,
    WaveformAnalysis,
    DebugInvestigation,
    DifferentialAnalysis,
    Verification,
    CoverageMetrics,
    TraceData,
    Reports,
    InvestigationNotebook,
    SignalExplorer,
    EventTrace,
    CausalGraph,
    FailureInvestigation,
    ProfilerAnalysis,
    TransactionAnalysis,
    ClockReset,
    FsmAnalysis,
    RegressionAnalysis,
    ToolEnvironment,
    EnterpriseCollab,
    DataTraceManagement,
    WorkspacePresets,
}

/// Workspace presets untuk berbagai jenis pekerjaan engineer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspacePreset {
    Waveform,
    Debug,
    Performance,
    Verification,
    Comparison,
    Review,
}

/// Tab panel bawah.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Problems,
    Console,
    Signals,
    Waveform,
    Trace,
    Benchmark,
    Coverage,
    Assertions,
    Terminal,
    Pipeline,
    Debugger,
    Regression,
    Synthesis,
    Formal,
    Ci,
}

/// Mode editor (disimpan untuk kompatibilitas, tapi tidak difokuskan lagi).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorMode {
    Normal,
    Insert,
}

/// Arah split panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitDirection {
    #[default]
    Vertical,
    Horizontal,
}

/// Event yang dikirim dari worker thread ke UI thread.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum GuiEvent {
    CompileDone(Result<(CompileInfo, IrDesign), Vec<DiagEntry>>),
    SimDone(Result<SimInfo, String>),
    SimPaused(SimInfo),
    SynthDone(Result<SynthReport, String>),
    FormalDone(Result<FormalReport, String>),
    TermOutput(String, bool),
    TermExit(i32),
    LspStarted(String),
    LspStopped(String),
    LspDiagnostics(String, Vec<DiagEntry>),
    LspReply {
        id: u64,
        value: Option<serde_json::Value>,
    },

    /// Aksi yang dipicu oleh pengguna dari UI (tombol / key binding).
    OpenProjectRequested,
    CompileRequested,
    SynthRequested,
    RunRequested,
    PauseRequested,
    StopRequested,
    RestartRequested,
    TogglePaletteRequested,
    ExportDiagnosticsRequested,
    FormatRequested,
    GenerateRequested,
    SaveRequested,
    FormalRequested,
}

/// Hasil compile + elaborate.
#[derive(Debug, Clone, Default)]
pub struct CompileInfo {
    pub success: bool,
    pub modules: Vec<String>,
    pub packages: Vec<String>,
    pub interfaces: Vec<String>,
    pub total_time_ms: f64,
    pub module_files: HashMap<String, PathBuf>,
    pub deps: Vec<DepRow>,
    pub rev_deps: Vec<DepRow>,
    pub ref_counts: HashMap<String, usize>,
    pub signal_info: HashMap<String, (String, usize)>,
    pub symbol_files: HashMap<String, PathBuf>,
    pub param_index: Vec<ParamRow>,
    pub macro_index: Vec<MacroRow>,
    pub instance_index: Vec<InstanceRow>,
    pub lint: Vec<DiagEntry>,
    pub micd: Option<MicdInfo>,
    pub pipeline: Vec<PipelineStage>,
    pub cached_files: usize,
    pub processed_files: usize,
}

/// Satu dependency module → child module.
#[derive(Debug, Clone)]
pub struct DepRow {
    pub module: String,
    pub children: Vec<(String, usize)>,
}

/// Satu edge dalam causal dependency graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EdgeType {
    Combinational,
    Sequential,
    Clock,
    Reset,
}

/// Satu node dalam causal graph.
#[derive(Debug, Clone)]
pub struct CausalNode {
    pub id: String,
    pub label: String,
    pub node_type: String, // "signal", "process", "event"
    pub x: f32,
    pub y: f32,
}

/// Satu edge dalam causal graph.
#[derive(Debug, Clone)]
pub struct CausalEdge {
    pub from: String,
    pub to: String,
    pub edge_type: EdgeType,
    pub observed: bool, // true = observed, false = inferred
}

/// Causal dependency graph for failure analysis.
#[derive(Debug, Clone, Default)]
pub struct CausalGraph {
    pub nodes: Vec<CausalNode>,
    pub edges: Vec<CausalEdge>,
}

/// Jenis causality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CausalityType {
    Observed,
    Inferred,
}

/// Klasifikasi regresi untuk Differential Analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegressionType {
    Regression,
    NewFailure,
    Improvement,
    BehavioralChange,
    Unchanged,
}

/// Satu perbedaan sinyal antara dua run.
#[derive(Debug, Clone)]
pub struct SignalDiff {
    pub name: String,
    pub path: String,
    pub width: usize,
    pub value_a: String,
    pub value_b: String,
    pub changed: bool,
    pub regression_type: RegressionType,
}

/// Satu delta timing antara dua run.
#[derive(Debug, Clone)]
pub struct TimingDelta {
    pub event_name: String,
    pub time_a: u64,
    pub time_b: u64,
    pub delta_ns: f64,
}

/// Hasil perbandingan Run A vs Run B.
#[derive(Debug, Clone, Default)]
pub struct ComparisonResult {
    pub run_a_name: String,
    pub run_b_name: String,
    pub signal_diffs: Vec<SignalDiff>,
    pub timing_deltas: Vec<TimingDelta>,
    pub assertion_diffs: Vec<(String, u64, u64)>, // (name, pass_a, pass_b)
    pub coverage_delta: f64,
    pub regression_count: usize,
    pub improvement_count: usize,
    pub behavioral_change_count: usize,
    pub unchanged_count: usize,
}

/// Satu metrik CPU per module/proses.
#[derive(Debug, Clone)]
pub struct CpuMetric {
    pub name: String,
    pub cpu_percent: f64,
    pub execution_time_ms: f64,
    pub event_count: u64,
}

/// Satu metrik memori.
#[derive(Debug, Clone)]
pub struct MemoryMetric {
    pub name: String,
    pub current_rss_mb: f64,
    pub peak_rss_mb: f64,
    pub heap_alloc_mb: f64,
    pub allocation_count: u64,
}

/// Satu metrik scheduler.
#[derive(Debug, Clone)]
pub struct SchedulerMetric {
    pub name: String,
    pub event_count: u64,
    pub event_rate: f64,
    pub delta_cycle: u64,
    pub queue_depth: u64,
    pub wakeup_freq: u64,
}

/// Hasil profil runtime lengkap.
#[derive(Debug, Clone, Default)]
pub struct ProfilerResult {
    pub cpu_metrics: Vec<CpuMetric>,
    pub memory_metrics: Vec<MemoryMetric>,
    pub scheduler_metrics: Vec<SchedulerMetric>,
    pub total_runtime_ms: f64,
    pub total_rss_mb: f64,
    pub total_cpu_percent: f64,
    pub anomaly_flags: Vec<String>,
}

/// Analisis clock untuk satu clock domain.
#[derive(Debug, Clone)]
pub struct ClockInfo {
    pub name: String,
    pub path: String,
    pub frequency_mhz: f64,
    pub period_ns: f64,
    pub duty_cycle_percent: f64,
    pub activity_level: f32,
    pub is_stable: bool,
    pub missing_edges: u64,
    pub gating_active: bool,
}

/// Analisis reset untuk satu reset domain.
#[derive(Debug, Clone)]
pub struct ResetInfo {
    pub name: String,
    pub path: String,
    pub polarity: String, // "active_high", "active_low"
    pub source: String,
    pub is_asserted: bool,
    pub release_time_ns: Option<u64>,
    pub affected_signals: Vec<String>,
    pub reset_domain: String,
}

/// Clock domain crossing info.
#[derive(Debug, Clone)]
pub struct CdcInfo {
    pub source_domain: String,
    pub dest_domain: String,
    pub crossing_path: String,
    pub has_synchronizer: bool,
    pub risk_level: String, // "low", "medium", "high"
}

/// Hasil analisis Clock, Reset & Timing lengkap.
#[derive(Debug, Clone, Default)]
pub struct ClockResetInfo {
    pub clocks: Vec<ClockInfo>,
    pub resets: Vec<ResetInfo>,
    pub cdc_paths: Vec<CdcInfo>,
    pub total_clocks: usize,
    pub total_resets: usize,
    pub unstable_clocks: usize,
    pub asserted_resets: usize,
}

/// Jenis severity investigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvestigationSeverity {
    Critical,
    Major,
    Minor,
    Info,
}

/// Status investigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvestigationStatus {
    Open,
    Investigating,
    Resolved,
    Unresolved,
}

/// Kategori investigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvestigationCategory {
    Functional,
    Performance,
    Protocol,
    Timing,
    Memory,
    Scheduler,
    ProtocolViolation,
    StateAnomaly,
    UnknownPropagation,
}

/// Satu evidence dalam investigation.
#[derive(Debug, Clone)]
pub struct InvestigationEvidence {
    pub id: String,
    pub evidence_type: String, // "Transaction", "Waveform", "EventTrace", "PerformanceProfile", "Report"
    pub description: String,
    pub link: String,
    pub content_hash: Option<String>,
    pub timestamp: u64,
}

/// Satu experiment dalam investigation.
#[derive(Debug, Clone)]
pub struct InvestigationExperiment {
    pub name: String,
    pub seed: Option<u64>,
    pub configuration: String,
    pub result: String,
    pub conclusion: Option<String>,
}

/// Satu investigation record.
#[derive(Debug, Clone)]
pub struct InvestigationRecord {
    pub id: String,
    pub title: String,
    pub severity: InvestigationSeverity,
    pub category: InvestigationCategory,
    pub status: InvestigationStatus,
    pub subsystem: String,
    pub simulation_run: String,
    pub owner: Option<String>,
    pub description: String,
    pub observation: String,
    pub hypothesis: Option<String>,
    pub conclusion: Option<String>,
    pub resolution: Option<String>,
    pub evidence: Vec<InvestigationEvidence>,
    pub experiments: Vec<InvestigationExperiment>,
    pub change_reference: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

/// Daftar investigation records.
#[derive(Debug, Clone, Default)]
pub struct InvestigationRecords {
    pub records: Vec<InvestigationRecord>,
}

/// Kategori hasil pencarian global.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchResultCategory {
    Signal,
    Instance,
    Transaction,
    Assertion,
    Event,
    Finding,
    Run,
}

/// Satu hasil pencarian global.
#[derive(Debug, Clone)]
pub struct SearchResult {
    pub id: String,
    pub category: SearchResultCategory,
    pub name: String,
    pub location: Option<String>,
    pub action: String,
}

/// Jenis laporan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportType {
    Simulation,
    Verification,
    FailureInvestigation,
    Performance,
    Regression,
    DesignHealth,
}

/// Format laporan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFormat {
    HTML,
    PDF,
    JSON,
    CSV,
}

/// Satu laporan engineering.
#[derive(Debug, Clone)]
pub struct ReportRecord {
    pub id: String,
    pub report_type: ReportType,
    pub format: ReportFormat,
    pub title: String,
    pub project_identity: String,
    pub design_revision: String,
    pub build_identity: String,
    pub run_identity: String,
    pub timestamp: u64,
    pub tool_version: String,
    pub configuration: String,
    pub seed: Option<u64>,
    pub source_manifest_hash: Option<String>,
    pub result_summary: String,
    pub evidence_references: Vec<String>,
    pub limitations: String,
    pub reproducibility_metadata: String,
    pub report_integrity_hash: String,
    pub export_path: Option<String>,
    pub generated_at: u64,
}

/// Daftar laporan.
#[derive(Debug, Clone, Default)]
pub struct ReportRecords {
    pub reports: Vec<ReportRecord>,
}

/// Jenis regression suite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegressionSuiteType {
    Smoke,
    Functional,
    Stress,
    Randomized,
    Performance,
}

/// Status regression job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegressionJobStatus {
    Queued,
    Running,
    Passed,
    Failed,
    Incomplete,
    Crashed,
    Flaky,
}

/// Satu regression job.
#[derive(Debug, Clone)]
pub struct RegressionJob {
    pub id: String,
    pub suite: RegressionSuiteType,
    pub test_name: String,
    pub seed: u64,
    pub configuration: String,
    pub status: RegressionJobStatus,
    pub runtime_ms: u64,
    pub rss_mb: f64,
    pub coverage: f64,
    pub failures: Vec<String>,
}

/// Hasil regression management.
#[derive(Debug, Clone, Default)]
pub struct RegressionResult {
    pub jobs: Vec<RegressionJob>,
    pub total_runs: u64,
    pub passed: u64,
    pub failed: u64,
    pub incomplete: u64,
    pub crashed: u64,
    pub flaky: u64,
    pub unique_failures: u64,
    pub failure_clusters: Vec<String>,
}

/// Satu tool dalam environment.
#[derive(Debug, Clone, Default)]
pub struct ToolInfo {
    pub name: String,
    pub version: String,
    pub capabilities: Vec<String>,
    pub enabled: bool,
}

/// Satu environment info.
#[derive(Debug, Clone, Default)]
pub struct EnvironmentInfo {
    pub name: String,
    pub version: String,
    pub build_id: String,
}

/// Satu integrasi external tool.
#[derive(Debug, Clone, Default)]
pub struct IntegrationInfo {
    pub name: String,
    pub supported_formats: Vec<String>,
    pub enabled: bool,
}

/// Satu system info.
#[derive(Debug, Clone, Default)]
pub struct SystemInfo {
    pub cpu_cores: usize,
    pub memory_gb: f64,
    pub threads: usize,
    pub storage_gb: f64,
    pub os: String,
}

/// Satu konfigurasi.
#[derive(Debug, Clone, Default)]
pub struct ConfigInfo {
    pub profile: String,
    pub policy: String,
    pub preference: String,
    pub workspace: String,
}

/// Hasil Tool & Environment Manager lengkap.
#[derive(Debug, Clone, Default)]
pub struct ToolEnvironmentInfo {
    pub simulator: ToolInfo,
    pub analysis: Vec<ToolInfo>,
    pub integrations: Vec<IntegrationInfo>,
    pub system: SystemInfo,
    pub configuration: ConfigInfo,
    pub environment: Vec<EnvironmentInfo>,
}

/// Shared investigation features.
#[derive(Debug, Clone)]
pub struct SharedInvestigation {
    pub investigation_id: String,
    pub title: String,
    pub shared_with: Vec<String>,
    pub can_edit: bool,
    pub last_accessed: u64,
}

/// Run reference.
#[derive(Debug, Clone)]
pub struct RunReference {
    pub run_id: String,
    pub run_name: String,
    pub is_identical: bool,
    pub reference_count: u64,
}

/// Evidence link.
#[derive(Debug, Clone)]
pub struct EvidenceLink {
    pub evidence_id: String,
    pub evidence_type: String,
    pub linked_to: String,
    pub link_type: String,
}

/// Review comment.
#[derive(Debug, Clone)]
pub struct ReviewComment {
    pub comment_id: String,
    pub finding_id: String,
    pub author: String,
    pub comment: String,
    pub timestamp: u64,
}

/// Finding assignment.
#[derive(Debug, Clone)]
pub struct FindingAssignment {
    pub finding_id: String,
    pub assigned_to: String,
    pub assigned_by: String,
    pub due_date: u64,
    pub status: String,
}

/// Status workflow entry.
#[derive(Debug, Clone)]
pub struct StatusWorkflow {
    pub finding_id: String,
    pub current_status: String,
    pub history: Vec<String>,
}

/// Workspace profile.
#[derive(Debug, Clone)]
pub struct WorkspaceProfile {
    pub profile_id: String,
    pub profile_name: String,
    pub owner: String,
    pub is_shared: bool,
    pub last_modified: u64,
}

/// Baseline management entry.
#[derive(Debug, Clone)]
pub struct BaselineEntry {
    pub baseline_id: String,
    pub baseline_name: String,
    pub is_official: bool,
    pub run_count: u64,
}

/// History entry.
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub entry_id: String,
    pub action: String,
    pub actor: String,
    pub timestamp: u64,
    pub details: String,
}

/// Audit trail entry.
#[derive(Debug, Clone)]
pub struct AuditTrailEntry {
    pub entry_id: String,
    pub action: String,
    pub actor: String,
    pub resource: String,
    pub timestamp: u64,
    pub details: String,
}

/// Export package.
#[derive(Debug, Clone)]
pub struct ExportPackage {
    pub package_id: String,
    pub package_name: String,
    pub format: String,
    pub size_mb: f64,
    pub checksum: String,
    pub created_at: u64,
}

/// Reproducibility record.
#[derive(Debug, Clone)]
pub struct ReproducibilityRecord {
    pub record_id: String,
    pub run_id: String,
    pub is_reproducible: bool,
    pub config_hash: String,
    pub seed: u64,
    pub verified_at: u64,
}

/// Enterprise collaboration info.
#[derive(Debug, Clone, Default)]
pub struct EnterpriseCollabInfo {
    pub shared_investigation: Vec<SharedInvestigation>,
    pub run_references: Vec<RunReference>,
    pub evidence_linking: Vec<EvidenceLink>,
    pub review_comments: Vec<ReviewComment>,
    pub finding_assignment: Vec<FindingAssignment>,
    pub status_workflow: Vec<StatusWorkflow>,
    pub workspace_profiles: Vec<WorkspaceProfile>,
    pub baseline_management: Vec<BaselineEntry>,
    pub history: Vec<HistoryEntry>,
    pub audit_trail: Vec<AuditTrailEntry>,
    pub export_package: Vec<ExportPackage>,
    pub reproducibility: Vec<ReproducibilityRecord>,
}

/// Satu state dalam FSM.
#[derive(Debug, Clone)]
pub struct FsmState {
    pub name: String,
    pub is_initial: bool,
    pub is_final: bool,
    pub dwell_time_ns: f64,
    pub entry_count: u64,
    pub exit_count: u64,
}

/// Satu transition dalam FSM.
#[derive(Debug, Clone)]
pub struct FsmTransition {
    pub from_state: String,
    pub to_state: String,
    pub condition: String,
    pub transition_count: u64,
    pub last_transition_ns: Option<u64>,
}

/// Hasil analisis FSM lengkap.
#[derive(Debug, Clone, Default)]
pub struct FsmInfo {
    pub fsm_name: String,
    pub states: Vec<FsmState>,
    pub transitions: Vec<FsmTransition>,
    pub current_state: String,
    pub total_states: usize,
    pub total_transitions: usize,
    pub illegal_transitions: usize,
    pub unreachable_states: usize,
    pub oscillation_detected: bool,
}

/// Jenis analisis FSM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsmAnalysisType {
    StateGraph,
    TransitionCoverage,
    Reachability,
    Oscillation,
}

/// Jenis protokol bus untuk Transaction Analyzer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolType {
    AXI,
    AXILite,
    APB,
    AHB,
    Wishbone,
    Avalon,
    SPI,
    I2C,
    UART,
    Custom,
}

/// Satu transaksi protokol.
#[derive(Debug, Clone)]
pub struct Transaction {
    pub id: String,
    pub protocol: ProtocolType,
    pub start_time: u64,
    pub end_time: u64,
    pub duration_ns: f64,
    pub operation: String, // "Read", "Write", etc.
    pub address: String,
    pub status: String, // "Pass", "Error", etc.
    pub latency_ns: f64,
    pub wait_states: u64,
    pub outstanding: u64,
    pub related_signals: Vec<String>,
    pub error_condition: Option<String>,
}

/// Hasil transaksi untuk Transaction Analyzer.
#[derive(Debug, Clone, Default)]
pub struct TransactionResult {
    pub transactions: Vec<Transaction>,
    pub total_count: usize,
    pub pass_count: usize,
    pub error_count: usize,
    pub protocol_counts: Vec<(ProtocolType, usize)>,
}

/// Klasifikasi protokol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolStatus {
    Pass,
    Error,
    Warning,
}

/// Klasifikasi kegagalan untuk investigasi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureCategory {
    AssertionFailure,
    FunctionalFailure,
    UnknownPropagation,
    HighImpedance,
    Deadlock,
    Livelock,
    TimingAnomaly,
    ProtocolViolation,
    StateAnomaly,
    MemoryAnomaly,
    SchedulerAnomaly,
    SimulationCrash,
    PerformanceRegression,
    StructuralAnomaly,
}

/// Severity tingkat kegagalan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureSeverity {
    Critical,
    Major,
    Minor,
    Info,
}

/// Informasi lengkap satu kegagalan untuk investigasi.
#[derive(Debug, Clone)]
pub struct FailureInfo {
    pub id: String,
    pub category: FailureCategory,
    pub severity: FailureSeverity,
    pub timestamp: String,
    pub sim_time: u64,
    pub module: String,
    pub instance: String,
    pub related_signals: Vec<String>,
    pub previous_transitions: Vec<String>,
    pub next_transitions: Vec<String>,
    pub triggering_event: String,
    pub assertion: Option<String>,
    pub related_transactions: Vec<String>,
    pub state_before: String,
    pub state_after: String,
    pub dependency_chain: Vec<String>,
    pub run_metadata: String,
    pub seed: Option<u64>,
    pub build_version: String,
    pub diagnostics: Vec<String>,
    pub status: String, // "Open", "Investigating", "Resolved", "Unresolved"
}

/// Satu parameter terindeks.
#[derive(Debug, Clone)]
pub struct ParamRow {
    pub name: String,
    pub module: String,
    pub file: PathBuf,
}

/// Satu hasil tes dalam Verification Center.
#[derive(Debug, Clone)]
pub struct TestRun {
    pub id: String,
    pub name: String,
    pub seed: u64,
    pub configuration: String,
    pub result: TestResult,
}

/// Hasil tes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestResult {
    Pass,
    Fail,
    Incomplete,
    Crashed,
}

/// Satu hasil checker.
#[derive(Debug, Clone)]
pub struct CheckerResult {
    pub name: String,
    pub checker_type: String, // "Protocol", "Functional", "Timing", "Structural"
    pub passed: u64,
    pub failed: u64,
}

/// Baris verifikasi matrix per subsystem.
#[derive(Debug, Clone)]
pub struct VerificationMatrixRow {
    pub subsystem: String,
    pub tests: u64,
    pub pass: u64,
    pub fail: u64,
    pub coverage: f64,
    pub status: VerificationStatus,
}

/// Status verifikasi subsystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationStatus {
    Pass,
    Fail,
}

/// Satu macro `define terindeks.
#[derive(Debug, Clone)]
pub struct MacroRow {
    pub name: String,
    pub file: PathBuf,
    pub line: usize,
}

/// Satu instance terindeks.
#[derive(Debug, Clone)]
pub struct InstanceRow {
    pub name: String,
    pub module: String,
    pub file: PathBuf,
    pub line: usize,
}

/// Statistik MICD.
#[derive(Debug, Clone)]
pub struct MicdInfo {
    pub present: bool,
    pub files: usize,
    pub restored_ast: usize,
    pub changed_files: usize,
    pub verify_hits: usize,
    pub verify_misses: usize,
    pub snapshots: usize,
    pub db_bytes: u64,
}

/// Satu tahap Compile Pipeline.
#[derive(Debug, Clone)]
pub struct PipelineStage {
    pub name: String,
    pub ms: u64,
    pub status: String,
}

/// Laporan sintesis.
#[derive(Debug, Clone)]
pub struct SynthReport {
    pub ok: bool,
    pub syn_check: String,
    pub util: String,
    pub fsm: String,
    pub timing: String,
    pub area: String,
    /// Data terstruktur hasil pipeline synthesis (dipakai halaman 21–34).
    pub data: SynthData,
}

/// Satu temuan SYN check (sintesizability).
#[derive(Debug, Clone, Default)]
pub struct SynthIssueRow {
    pub code: String,
    pub severity: String,
    pub module: String,
    pub message: String,
}

/// Hasil satu pass optimizer SIR.
#[derive(Debug, Clone, Default)]
pub struct SynthOptRow {
    pub name: String,
    pub before: usize,
    pub after: usize,
    pub changed: usize,
}

/// Satu tipe sel hasil technology mapping (agregat).
#[derive(Debug, Clone, Default)]
pub struct SynthCellTypeRow {
    pub name: String,
    pub count: usize,
    pub area_units: f64,
    pub delay_ns: f64,
    pub sequential: bool,
}

/// Satu FSM hasil `extract_fsms`.
#[derive(Debug, Clone, Default)]
pub struct SynthFsmRow {
    pub process_name: String,
    pub state_signal: String,
    pub state_width: usize,
    pub states: Vec<u64>,
    /// (from label; "default" bila None, to state)
    pub transitions: Vec<(String, u64)>,
    /// (signal, "Mealy"/"Moore")
    pub outputs: Vec<(String, String)>,
}

/// Satu endpoint timing (FF-D atau output port).
#[derive(Debug, Clone, Default)]
pub struct SynthEndpointRow {
    pub name: String,
    pub from: String,
    pub arrival_ns: f64,
    pub required_ns: f64,
    pub slack_ns: f64,
    pub kind: String,
    pub false_path: bool,
}

/// Satu critical path hasil STA.
#[derive(Debug, Clone, Default)]
pub struct SynthCriticalPath {
    pub from: String,
    pub to: String,
    pub delay_ns: f64,
    pub cells: Vec<String>,
}

/// Ringkasan STA (EST — model delay deterministik).
#[derive(Debug, Clone, Default)]
pub struct SynthTimingData {
    pub wns_ns: f64,
    pub tns_ns: f64,
    pub period_ns: f64,
    pub max_fanout: usize,
    pub endpoints: Vec<SynthEndpointRow>,
    pub critical_paths: Vec<SynthCriticalPath>,
    pub constraint_name: String,
}

/// Ringkasan estimasi area (unit area, EST).
#[derive(Debug, Clone, Default)]
pub struct SynthAreaData {
    pub lut: usize,
    pub carry4: usize,
    pub ff: usize,
    pub buf: usize,
    pub other: usize,
    pub area_units: f64,
    pub logic_units: f64,
    pub seq_units: f64,
}

/// Satu sel pada netlist (baris tabel / inspector).
#[derive(Debug, Clone, Default)]
pub struct NetlistCellRow {
    pub name: String,
    pub kind: String,
    pub width: usize,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub fan_in: usize,
    pub fan_out: usize,
    pub depth: usize,
    pub delay_ns: f64,
    pub on_critical: bool,
}

/// Satu net pada netlist.
#[derive(Debug, Clone, Default)]
pub struct NetlistNetRow {
    pub name: String,
    pub width: usize,
    pub driver: String,
    pub loads: usize,
    pub const_value: Option<u64>,
    pub is_clock: bool,
    pub is_reset: bool,
    pub is_io: bool,
}

/// Satu net dengan ekspresi Boolean (dari netlist generik).
#[derive(Debug, Clone, Default)]
pub struct BooleanRow {
    pub net: String,
    pub expr: String,
    pub literals: usize,
    pub depth: usize,
}

/// Data terstruktur hasil pipeline synthesis (RTL → SIR → optimasi →
/// netlist generik → tech map → timing/area + FSM). Semua nyata dari
/// backend; tidak ada nilai dummy.
#[derive(Debug, Clone, Default)]
pub struct SynthData {
    pub check_score: f64,
    pub check_errors: usize,
    pub check_warnings: usize,
    pub issues: Vec<SynthIssueRow>,
    pub per_module: Vec<(String, usize, usize, f64)>,
    pub opt_passes: Vec<SynthOptRow>,
    pub sir_nodes_before: usize,
    pub sir_nodes_after: usize,
    pub skipped: Vec<String>,
    pub generic_cells: usize,
    pub generic_nets: usize,
    pub lut_count: usize,
    pub carry4_count: usize,
    pub ff_count: usize,
    pub tech_cells: Vec<SynthCellTypeRow>,
    pub area: Option<SynthAreaData>,
    pub timing: Option<SynthTimingData>,
    pub fsms: Vec<SynthFsmRow>,
    pub netlist_cells: Vec<NetlistCellRow>,
    pub netlist_nets: Vec<NetlistNetRow>,
    pub boolean_rows: Vec<BooleanRow>,
    pub port_count: usize,
    pub max_depth: usize,
    pub dag_ok: bool,
    pub dag_issues: Vec<String>,
    pub timing_text: String,
    pub area_text: String,
}

/// Laporan formal verification.
#[derive(Debug, Clone)]
pub struct FormalReport {
    pub ok: bool,
    pub total: usize,
    pub passed: usize,
    pub results: Vec<(String, String)>,
    pub connectivity: Vec<(String, String, String)>,
}

/// Tema tampilan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeVariant {
    Dark,
    Light,
    HighContrast,
}

impl ThemeVariant {
    pub fn next(self) -> Self {
        match self {
            ThemeVariant::Dark => ThemeVariant::Light,
            ThemeVariant::Light => ThemeVariant::HighContrast,
            ThemeVariant::HighContrast => ThemeVariant::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeVariant::Dark => "Dark",
            ThemeVariant::Light => "Light",
            ThemeVariant::HighContrast => "HighContrast",
        }
    }
}

/// Trigger mode untuk waveform trigger navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerMode {
    None,
    RisingEdge,
    FallingEdge,
    AnyChange,
}

/// Baris tabel yang sedang dipilih lewat klik.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectedRow {
    Signal(String),
    CoverageBin(String),
    Failure(String),
    Diagnostic(usize),
    Symbol(String),
    Outline(usize),
    File(String),
    Assertion(usize),
    Event(usize),
    Process(usize),
    SynthIssue(usize),
    SynthInstance(String),
    SynthProcess(usize),
    SynthOptPass(usize),
    BooleanNet(String),
    SynthFsm(usize),
    SynthCellType(String),
    NetlistCell(String),
    TimingPath(usize),
    VmMachine(String),
    VmDevice(String),
    VmMemory(String),
    VmClock(String),
    VmReset(String),
    VmRegister(String),
    VmBusSlave(String),
    VmBusTransaction(usize),
    VmTreeNode(String),
    VmBootImage(usize),
    VmSnapshot(String),
    VmStorage(String),
    VmNic(String),
}

/// State utama GUI.
#[allow(clippy::new_without_default)]
pub struct GuiState {
    // ── Project ──
    pub project_name: String,
    pub project_root: Option<PathBuf>,
    pub files: Vec<super::backend::FileNode>,

    // ── Design hierarchy (dari compile) ──
    pub design: Option<IrDesign>,
    pub compile_info: Option<CompileInfo>,
    pub design_nodes: Vec<DesignNode>,

    // ── Simulasi ──
    pub is_running: bool,
    pub is_paused: bool,
    pub max_time: u64,
    pub sim_time_ms: f64,
    pub cycles: u64,
    pub cancel_flag: Arc<AtomicBool>,
    pub pause_flag: Arc<AtomicBool>,

    // ── Waveform ──
    pub signals: Vec<SignalRow>,
    pub waveform: Vec<WaveformSignal>,
    pub trace_filter: String,
    pub trace_t_max: u64,
    pub prev_waveform: Vec<WaveformSignal>,
    pub wave_compare: bool,
    pub wave_zoom: f32,
    pub wave_cursor: u64,
    pub wave_cursor_a: u64,
    pub wave_cursor_b: u64,
    pub trigger_mode: TriggerMode,
    pub trigger_signal: Option<String>,
    pub trigger_match_time: Option<u64>,
    pub trigger_match_signal: Option<String>,
    pub wave_hidden: HashMap<String, bool>,

    // ── Data & Trace Management ──
    pub data_trace_management: DataTraceManagement,

    // ── Signal Explorer ──
    pub signal_infos: Vec<SignalInfo>,
    pub signal_filter: String,

    /// Baris tabel yang dipilih lewat klik (signal / coverage bin / failure).
    pub selected_row: Option<SelectedRow>,

    /// Footer (Problems/Console/Signals/...) sedang terbuka.
    pub bottom_open: bool,

    // ── Panels ──
    pub diagnostics: Vec<DiagEntry>,
    pub assertions: Vec<AssertionRow>,
    pub coverage: CoverageInfo,
    pub coverage_line_hits: HashMap<usize, u64>,
    pub coverage_bins: Vec<CoverageBin>,
    pub causal_graph: CausalGraph,
    pub comparison_result: ComparisonResult,
    pub profiler_result: ProfilerResult,
    pub transaction_result: TransactionResult,
    pub clock_reset_info: ClockResetInfo,
    pub fsm_info: FsmInfo,
    pub tool_environment: ToolEnvironmentInfo,
    pub enterprise_collab: EnterpriseCollabInfo,
    pub investigation_records: InvestigationRecords,
    pub report_records: ReportRecords,
    pub regression_result: RegressionResult,
    pub failures: Vec<FailureInfo>,
    pub debug_events: Vec<String>,
    pub events: Vec<TraceEvent>,
    pub breakpoints: Vec<String>,
    pub watchpoints: Vec<String>,
    pub debug_mode: bool,
    pub debug_input: String,

    // ── Navigasi ──
    pub main_tab: MainTab,
    pub bottom_tab: BottomTab,
    pub show_sidebar: bool,
    pub design_filter: String,

    // ── Editor (dipertahankan untuk kompatibilitas, tidak difokuskan) ──
    pub editor_mode: EditorMode,
    pub editor_cursor_line: usize,
    pub editor_cursor_col: usize,
    pub editor_scroll: usize,
    pub editor_filter: String,

    // ── Tema ──
    pub theme: ThemeVariant,

    // ── Regression / CI ──
    pub synth_report: Option<SynthReport>,
    pub synth_data: Option<SynthData>,
    pub synth_filter: String,
    /// Node hierarchy yang di-collapse (path instance).
    pub hierarchy_collapsed: std::collections::HashSet<String>,
    /// Netlist Viewer: true = schematic, false = tabel.
    pub netlist_schematic: bool,
    // ── Workspace VM ──
    pub vm_data: crate::derive::vm::VmData,
    pub vm_selected: Option<String>,
    pub vm_filter: String,
    pub vm_runtime: Option<Box<crate::derive::vm::VmRuntime>>,
    pub vm_debug_tab: crate::derive::vm::VmDebugTab,
    pub vm_mem_addr: Option<u64>,
    pub vm_pending_delete: Option<String>,
    pub vm_pending_snapshot_delete: Option<String>,
    pub vm_compare_snapshot: Option<String>,
    pub vm_tree_dts: bool,
    pub vm_tree_collapsed: std::collections::HashSet<String>,
    pub vm_boot_selected: usize,
    pub formal_report: Option<FormalReport>,

    // ── Verification ──
    pub test_runs: Vec<TestRun>,
    pub checker_results: Vec<CheckerResult>,
    pub verification_matrix: Vec<VerificationMatrixRow>,

    // ── LSP Client ──
    pub lsp_connected: bool,
    pub lsp_server_info: Option<String>,

    // ── Command Palette ──
    pub palette_open: bool,
    pub palette_filter: String,
    pub palette_selected: usize,

    // ── Terminal ──
    pub term_lines: Vec<TermLine>,
    pub term_input: String,
    pub term_history: Vec<String>,
    pub term_hist_idx: usize,
    pub term_running: bool,

    // ── Shared investigation context ──
    pub active_run: Option<String>,
    pub active_time: u64,
    pub selected_instance: Option<String>,
    pub selected_signal: Option<String>,

    // ── Global Search ──
    pub global_search_query: String,
    pub global_search_results: Vec<SearchResult>,
    pub global_search_open: bool,
    pub workspace_preset: WorkspacePreset,

    // ── Channel ──
    pub tx: Sender<GuiEvent>,
    pub rx: Receiver<GuiEvent>,
}

#[derive(Debug, Clone)]
pub struct TermLine {
    pub text: String,
    pub is_err: bool,
}

pub const MAX_TERM_LINES: usize = 2000;
/// Batas ring buffer log di memori (`debug_events`); event lebih lama dibuang.
pub const MAX_LOG_EVENTS: usize = 2000;

#[allow(clippy::new_without_default)]
impl GuiState {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self {
            project_name: String::new(),
            project_root: None,
            files: Vec::new(),
            design: None,
            compile_info: None,
            design_nodes: Vec::new(),
            is_running: false,
            is_paused: false,
            max_time: 1000,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            pause_flag: Arc::new(AtomicBool::new(false)),
            sim_time_ms: 0.0,
            cycles: 0,
            signals: Vec::new(),
            waveform: Vec::new(),
            trace_filter: String::new(),
            trace_t_max: 0,
            prev_waveform: Vec::new(),
            wave_compare: false,
            wave_zoom: 4.0,
            wave_cursor: 0,
            wave_cursor_a: 0,
            wave_cursor_b: 0,
            trigger_mode: TriggerMode::None,
            trigger_signal: None,
            trigger_match_time: None,
            trigger_match_signal: None,
            data_trace_management: DataTraceManagement::default(),
            wave_hidden: HashMap::new(),
            signal_infos: Vec::new(),
            signal_filter: String::new(),
            selected_row: None,
            bottom_open: true,
            diagnostics: Vec::new(),
            assertions: Vec::new(),
            coverage: CoverageInfo::default(),
            coverage_line_hits: HashMap::new(),
            coverage_bins: Vec::new(),
            causal_graph: CausalGraph::default(),
            comparison_result: ComparisonResult::default(),
            profiler_result: ProfilerResult::default(),
            transaction_result: TransactionResult::default(),
            clock_reset_info: ClockResetInfo::default(),
            fsm_info: FsmInfo::default(),
            tool_environment: ToolEnvironmentInfo::default(),
            enterprise_collab: EnterpriseCollabInfo::default(),
            investigation_records: InvestigationRecords::default(),
            report_records: ReportRecords::default(),
            regression_result: RegressionResult::default(),
            failures: Vec::new(),
            debug_events: Vec::new(),
            events: Vec::new(),
            breakpoints: Vec::new(),
            watchpoints: Vec::new(),
            debug_mode: false,
            debug_input: String::new(),
            main_tab: MainTab::Overview,
            bottom_tab: BottomTab::Console,
            show_sidebar: true,
            design_filter: String::new(),
            editor_mode: EditorMode::Normal,
            editor_cursor_line: 0,
            editor_cursor_col: 0,
            editor_scroll: 0,
            editor_filter: String::new(),
            theme: ThemeVariant::Dark,
            synth_report: None,
            synth_data: None,
            synth_filter: String::new(),
            hierarchy_collapsed: std::collections::HashSet::new(),
            netlist_schematic: true,
            vm_data: crate::derive::vm::VmData::default(),
            vm_selected: None,
            vm_filter: String::new(),
            vm_runtime: None,
            vm_debug_tab: crate::derive::vm::VmDebugTab::default(),
            vm_mem_addr: None,
            vm_pending_delete: None,
            vm_pending_snapshot_delete: None,
            vm_compare_snapshot: None,
            vm_tree_dts: false,
            vm_tree_collapsed: std::collections::HashSet::new(),
            vm_boot_selected: 0,
            formal_report: None,
            test_runs: Vec::new(),
            checker_results: Vec::new(),
            verification_matrix: Vec::new(),
            lsp_connected: false,
            lsp_server_info: None,
            palette_open: false,
            palette_filter: String::new(),
            palette_selected: 0,
            term_lines: Vec::new(),
            term_input: String::new(),
            term_history: Vec::new(),
            term_hist_idx: usize::MAX,
            term_running: false,
            active_run: None,
            active_time: 0,
            selected_instance: None,
            selected_signal: None,
            global_search_query: String::new(),
            global_search_results: Vec::new(),
            global_search_open: false,
            workspace_preset: WorkspacePreset::Waveform,
            tx,
            rx,
        }
    }

    pub fn log(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        crate::diagnostics::log_event(&msg);
        self.debug_events.push(msg);
        if self.debug_events.len() > MAX_LOG_EVENTS {
            let excess = self.debug_events.len() - MAX_LOG_EVENTS;
            self.debug_events.drain(0..excess);
        }
    }

    /// Runtime VM aktif hanya bila mesinnya sama dengan VM terpilih.
    pub fn vm_active_runtime(&self) -> Option<&crate::derive::vm::VmRuntime> {
        let selected = self.vm_selected.as_deref()?;
        self.vm_runtime
            .as_deref()
            .filter(|rt| rt.machine_name == selected)
    }

    /// Muat ulang data VM nyata (MHIR, daftar machine, snapshot, boot image,
    /// device tree) dari disk. Seleksi dipertahankan bila masih ada.
    pub fn refresh_vm(&mut self) {
        let data = crate::derive::vm::vm_data(self);
        let selection_valid = self
            .vm_selected
            .as_deref()
            .map(|name| data.machines.iter().any(|m| m.name == name))
            .unwrap_or(false);
        if !selection_valid {
            self.vm_selected = data.selected.as_ref().map(|m| m.name.clone());
        }
        self.vm_data = data;
    }

    pub fn add_breakpoint(&mut self, spec: &str) {
        let spec = spec.trim().to_string();
        if spec.is_empty() {
            return;
        }
        self.breakpoints.push(spec.clone());
        self.debug_mode = true;
    }

    pub fn add_watchpoint(&mut self, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        self.watchpoints.push(name.clone());
        self.debug_mode = true;
    }

    pub fn clear_debug(&mut self) {
        self.breakpoints.clear();
        self.watchpoints.clear();
        self.debug_events.clear();
    }

    /// Toggle command palette.
    pub fn toggle_command_palette(&mut self) {
        self.palette_open = !self.palette_open;
        if self.palette_open {
            self.palette_filter.clear();
            self.palette_selected = 0;
        }
    }

    /// Set filter text for command palette.
    pub fn set_palette_filter(&mut self, filter: String) {
        self.palette_filter = filter;
        self.palette_selected = 0;
    }

    /// Set selected index in command palette.
    pub fn set_palette_selected(&mut self, idx: usize) {
        self.palette_selected = idx;
    }

    /// Kumpulkan semua path file .sv/.svh dari pohon proyek.
    pub fn collect_sv_files(&self) -> Vec<PathBuf> {
        fn walk(nodes: &[super::backend::FileNode], out: &mut Vec<PathBuf>) {
            for n in nodes {
                if n.is_dir {
                    walk(&n.children, out);
                } else {
                    let ext = n.path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if ext == "sv" || ext == "svh" {
                        out.push(n.path.clone());
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.files, &mut out);
        out
    }

    /// F25: kumpulkan file `.mv`/`.mvh` dari tree.
    pub fn collect_mv_files(&self) -> Vec<PathBuf> {
        fn walk(nodes: &[super::backend::FileNode], out: &mut Vec<PathBuf>) {
            for n in nodes {
                if n.is_dir {
                    walk(&n.children, out);
                } else {
                    let ext = n.path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if ext == "mv" || ext == "mvh" {
                        out.push(n.path.clone());
                    }
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.files, &mut out);
        out
    }

    /// Trigger navigation: cari transisi pertama yang cocok dengan mode trigger
    /// pada signal yang ditentukan, mulai dari waktu saat ini.
    pub fn find_trigger(&mut self) {
        let signal_name = match &self.trigger_signal {
            Some(s) => s.clone(),
            None => return,
        };

        // Cari signal di waveform
        let signal = match self.waveform.iter().find(|s| s.name == signal_name) {
            Some(s) => s,
            None => return,
        };

        let start_time = self.wave_cursor_a;
        let mode = self.trigger_mode;

        for (t, v) in &signal.trace {
            if *t < start_time {
                continue;
            }

            let matched = match mode {
                TriggerMode::None => false,
                TriggerMode::RisingEdge => v == "1" || v.starts_with('1'),
                TriggerMode::FallingEdge => v == "0" || v.starts_with('0'),
                TriggerMode::AnyChange => true,
            };

            if matched {
                self.trigger_match_time = Some(*t);
                self.trigger_match_signal = Some(signal_name.clone());
                self.wave_cursor_a = *t;
                self.wave_cursor_b = *t;
                return;
            }
        }
    }

    /// Search transitions: cari semua rising/falling edge pada signal tertentu
    /// dalam rentang waktu yang diberikan.
    pub fn search_transitions(
        &self,
        signal_name: &str,
        start_time: u64,
        end_time: u64,
    ) -> Vec<(u64, String, String)> {
        let mut results = Vec::new();

        let signal = match self.waveform.iter().find(|s| s.name == signal_name) {
            Some(s) => s,
            None => return results,
        };

        let mut prev_value: Option<&str> = None;
        for (t, v) in &signal.trace {
            if *t < start_time || *t > end_time {
                continue;
            }

            if let Some(prev) = prev_value {
                if prev != v.as_str() {
                    let transition_type = if v == "1" || v.starts_with('1') {
                        "Rising".to_string()
                    } else if v == "0" || v.starts_with('0') {
                        "Falling".to_string()
                    } else {
                        "Change".to_string()
                    };
                    results.push((*t, v.clone(), transition_type));
                }
            }
            prev_value = Some(v.as_str());
        }

        results
    }

    /// Go to trigger match time jika ditemukan.
    pub fn jump_to_trigger(&mut self) {
        if let Some(t) = self.trigger_match_time {
            self.wave_cursor_a = t;
            self.wave_cursor_b = t;
        }
    }

    /// Set cursor A ke waktu tertentu.
    pub fn set_cursor_a(&mut self, t: u64) {
        self.wave_cursor_a = t;
        if self.wave_cursor_b < t {
            self.wave_cursor_b = t;
        }
    }

    /// Set cursor B ke waktu tertentu.
    pub fn set_cursor_b(&mut self, t: u64) {
        self.wave_cursor_b = t;
        if self.wave_cursor_a > t {
            self.wave_cursor_a = t;
        }
    }

    /// Zoom in (perbesar tampilan).
    pub fn zoom_in(&mut self) {
        self.wave_zoom = (self.wave_zoom * 1.5).min(100.0);
    }

    /// Zoom out (perkecil tampilan).
    pub fn zoom_out(&mut self) {
        self.wave_zoom = (self.wave_zoom / 1.5).max(1.0);
    }
}

/// Karakter pembentuk identifier SV (`[A-Za-z0-9_$]`).
fn is_word_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// Jumlah kemunculan `word` sebagai kata utuh di `text` (boundary aman).
/// Dipakai lint unused signal (backend) — dihitung per file.
pub fn word_count(text: &str, word: &str) -> usize {
    if word.is_empty() {
        return 0;
    }
    let b = text.as_bytes();
    let wb = word.as_bytes();
    let n = b.len();
    let mut count = 0usize;
    let mut i = 0usize;
    while i + wb.len() <= n {
        if b[i] == wb[0] {
            let prev_ok = i == 0 || !is_word_char(b[i - 1]);
            let end = i + wb.len();
            let next_ok = end >= n || !is_word_char(b[end]);
            if prev_ok && next_ok && &b[i..end] == wb {
                count += 1;
                i = end;
                continue;
            }
        }
        i += 1;
    }
    count
}

/// Cocokkan file diagnostic (dari compile/lint) dengan file yang sedang
/// dibuka. Nama file dibandingkan (bukan path penuh) — path bisa berbeda
/// format antara compiler dan tree project.
pub fn diag_matches_file(diag_file: &str, open_path: &str) -> bool {
    if diag_file.is_empty() {
        return false;
    }
    if diag_file == open_path {
        return true;
    }
    let a = std::path::Path::new(diag_file)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let b = std::path::Path::new(open_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    !a.is_empty() && a == b
}

/// Hapus baris `line` (1-based) dari konten. Mengembalikan true jika baris
/// ditemukan dan dihapus.
#[allow(dead_code)]
fn remove_line(content: &mut String, line: usize) -> bool {
    if line == 0 {
        return false;
    }
    let mut out = String::with_capacity(content.len());
    let mut removed = false;
    for (i, l) in content.split('\n').enumerate() {
        if i + 1 == line {
            removed = true;
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(l);
    }
    if !removed {
        return false;
    }
    *content = out;
    true
}

/// Ganti assignment blocking `=` pertama (bukan `==`/`<=`/`>=`/`!=`/`+=` dll)
/// pada baris `line` dengan `<=`. Mengembalikan true jika ada yang diganti.
#[allow(dead_code)]
fn fix_blocking_assign(content: &mut String, line: usize) -> bool {
    if line == 0 {
        return false;
    }
    let mut out = String::with_capacity(content.len());
    let mut changed = false;
    for (i, l) in content.split('\n').enumerate() {
        if i + 1 == line {
            if let Some(pos) = blocking_assign_pos(l) {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&l[..pos]);
                out.push_str("<=");
                out.push_str(&l[pos + 1..]);
                changed = true;
                continue;
            }
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(l);
    }
    if changed {
        *content = out;
    }
    changed
}

/// Byte offset `=` pertama di baris yang merupakan assignment blocking murni
/// (bukan `==`, `<=`, `>=`, `!=`, `+=`, `-=`, dll). Dipakai lint blocking
/// assignment di blok sequential & Quick Fix (ganti `=` → `<=`).
pub fn blocking_assign_pos(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    let n = b.len();
    let mut i = 0usize;
    while i < n {
        if b[i] == b'=' {
            let prev = if i > 0 { b[i - 1] } else { 0 };
            let next = if i + 1 < n { b[i + 1] } else { 0 };
            let is_compound_or_compare = matches!(
                prev,
                b'=' | b'<' | b'>' | b'!' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^'
            ) || next == b'=';
            if !is_compound_or_compare {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Apakah token adalah keyword SystemVerilog (bukan nama signal valid).
#[allow(dead_code)]
fn is_sv_keyword(w: &str) -> bool {
    matches!(
        w,
        "module"
            | "endmodule"
            | "interface"
            | "endinterface"
            | "package"
            | "endpackage"
            | "always"
            | "always_ff"
            | "always_comb"
            | "always_latch"
            | "initial"
            | "final"
            | "begin"
            | "end"
            | "if"
            | "else"
            | "for"
            | "while"
            | "repeat"
            | "case"
            | "casez"
            | "casex"
            | "default"
            | "input"
            | "output"
            | "inout"
            | "parameter"
            | "localparam"
            | "genvar"
            | "assign"
            | "function"
            | "endfunction"
            | "task"
            | "endtask"
            | "typedef"
            | "enum"
            | "struct"
            | "union"
            | "class"
            | "endclass"
            | "return"
            | "break"
            | "continue"
            | "logic"
            | "reg"
            | "wire"
            | "bit"
            | "int"
            | "integer"
            | "byte"
            | "shortint"
            | "longint"
            | "time"
            | "real"
            | "tri"
            | "signed"
            | "unsigned"
            | "var"
            | "void"
            | "import"
            | "export"
    )
}

fn default_true() -> bool {
    true
}

/// State workspace untuk persistence (simpan/restore). Field UI memakai
/// `#[serde(default)]` agar file workspace.json versi lama tetap terbaca.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceState {
    pub project_name: String,
    pub project_root: Option<String>,
    pub max_time: u64,
    pub theme: String,
    #[serde(default)]
    pub active_workspace: Option<String>,
    #[serde(default)]
    pub active_page: Option<usize>,
    #[serde(default = "default_true")]
    pub bottom_open: bool,
    #[serde(default)]
    pub bottom_tab: Option<String>,
    #[serde(default)]
    pub sidebar_expanded: bool,
    #[serde(default)]
    pub vm_selected: Option<String>,
}

impl WorkspaceState {
    pub fn config_dir() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("mivon"))
    }

    pub fn workspace_path() -> Option<PathBuf> {
        Self::config_dir().map(|d| d.join("workspace.json"))
    }

    /// Tulis atomik: tulis ke `workspace.json.tmp` lalu rename, sehingga file
    /// lama tidak korup bila proses berhenti di tengah penulisan.
    pub fn save_to(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn load_from(path: &std::path::Path) -> Option<Self> {
        let content = fs::read_to_string(path).ok()?;
        serde_json::from_str(&content).ok()
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(path) = Self::workspace_path() {
            self.save_to(&path)?;
        }
        Ok(())
    }

    pub fn load() -> Option<Self> {
        let path = Self::workspace_path()?;
        Self::load_from(&path)
    }
}

/// Simpan workspace state + layout UI (workspace/halaman aktif, bottom panel,
/// sidebar, VM terpilih) ke file konfigurasi.
pub fn save_workspace_with_shell(
    state: &mut GuiState,
    shell: &crate::app::workspace::WorkspaceShell,
) {
    let ws = WorkspaceState {
        project_name: state.project_name.clone(),
        project_root: state
            .project_root
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        max_time: state.max_time,
        theme: state.theme.label().to_string(),
        active_workspace: Some(shell.active_workspace.tag().to_string()),
        active_page: Some(shell.active_page.number()),
        bottom_open: shell.bottom_open,
        bottom_tab: Some(shell.bottom_tab.label().to_string()),
        sidebar_expanded: shell.sidebar_expanded,
        vm_selected: state.vm_selected.clone(),
    };
    if let Err(e) = ws.save() {
        state.log(format!("⚠ Gagal menyimpan workspace: {}", e));
    }
}

/// Simpan workspace state saat ini ke file konfigurasi (tanpa layout UI).
pub fn save_workspace(state: &mut GuiState) {
    let ws = WorkspaceState {
        project_name: state.project_name.clone(),
        project_root: state
            .project_root
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        max_time: state.max_time,
        theme: state.theme.label().to_string(),
        active_workspace: None,
        active_page: None,
        bottom_open: true,
        bottom_tab: None,
        sidebar_expanded: false,
        vm_selected: state.vm_selected.clone(),
    };
    if let Err(e) = ws.save() {
        state.log(format!("⚠ Gagal menyimpan workspace: {}", e));
    }
}

/// Muat workspace state dari file konfigurasi.
pub fn load_workspace() -> Option<WorkspaceState> {
    WorkspaceState::load()
}

#[cfg(test)]
mod persistence_tests {
    use super::*;

    #[test]
    fn workspace_state_roundtrip_and_legacy_json() {
        let dir = std::env::temp_dir().join(format!(
            "mivon_gui_ws_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("workspace.json");
        let ws = WorkspaceState {
            project_name: "demo".to_string(),
            project_root: Some("/tmp/demo".to_string()),
            max_time: 500,
            theme: "Dark".to_string(),
            active_workspace: Some("VM".to_string()),
            active_page: Some(35),
            bottom_open: false,
            bottom_tab: Some("Logs".to_string()),
            sidebar_expanded: true,
            vm_selected: Some("vm0".to_string()),
        };
        ws.save_to(&path).unwrap();
        let loaded = WorkspaceState::load_from(&path).unwrap();
        assert_eq!(loaded.project_name, "demo");
        assert_eq!(loaded.active_workspace.as_deref(), Some("VM"));
        assert_eq!(loaded.active_page, Some(35));
        assert!(!loaded.bottom_open);
        assert!(loaded.sidebar_expanded);
        assert_eq!(loaded.vm_selected.as_deref(), Some("vm0"));
        // File lama tanpa field UI tetap bisa dibaca dengan default.
        let legacy = r#"{"project_name":"old","project_root":null,"max_time":100,"theme":"Light"}"#;
        let old = WorkspaceState::load_from(&{
            let p = dir.join("legacy.json");
            std::fs::write(&p, legacy).unwrap();
            p
        })
        .unwrap();
        assert_eq!(old.project_name, "old");
        assert!(old.bottom_open);
        assert!(old.active_workspace.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
