//! Panels — semua panel analisis untuk Hardware Investigation Workbench.

pub mod command_palette;
pub mod coverage;
pub mod debug_investigation;
pub mod design_explorer;
pub mod differential;
pub mod investigation_notebook;
pub mod overview;
pub mod reports;
pub mod simulation;
pub mod statusbar;
pub mod trace;
pub mod verification;
pub mod waveform;

pub use command_palette::CommandPalette;
pub use coverage::CoveragePanel;
pub use debug_investigation::DebugInvestigationPanel;
pub use design_explorer::DesignExplorerPanel;
pub use differential::DifferentialPanel;
pub use investigation_notebook::InvestigationNotebook;
pub use overview::OverviewPanel;
pub use reports::ReportsPanel;
pub use simulation::SimulationPanel;
pub use statusbar::StatusbarPanel;
pub use trace::TracePanel;
pub use verification::VerificationPanel;
pub use waveform::WaveformPanel;
