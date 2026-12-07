//! Workspace Shell — navigasi, layout, docking, dan session manager.
//!
//! Panel dapat dibuka, ditutup, di-resize, dan di-dock sesuai workspace.
//! Shared investigation context: active run, active time, selected instance,
//! selected signal di-kebab di seluruh panel.

use gpui::prelude::*;
use gpui::{div, px, rgb, Context, IntoElement, Window};

use super::app::MivonApp;
use super::panels::{
    BenchmarkPanel, CausalGraphPanel, CiPanel, ClockResetPanel, CoveragePanel,
    DataTraceManagementPanel, DebugInvestigationPanel, DesignExplorerPanel, DifferentialPanel,
    EnterpriseCollabPanel, EventTracePanel, FailureInvestigationPanel, FormalPanel, FsmPanel,
    InvestigationNotebook, PipelinePanel, ProfilerPanel, RegressionManagementPanel, ReportsPanel,
    SignalExplorerPanel, SimulationPanel, SynthesisPanel, ToolEnvironmentPanel, TracePanel,
    TransactionAnalysisPanel, VerificationPanel, WaveformPanel, WorkspacePresetsPanel,
};
use super::state::{BottomTab, GuiState, MainTab};
use std::path::{Path, PathBuf};

/// Workspace shell — root layout yang menampung semua panel.
#[allow(clippy::new_without_default)]
pub struct WorkspaceShell {
    active_panel: MainTab,
    bottom_tab: BottomTab,
    active_source: Option<PathBuf>,
    source_text: Option<String>,
    source_error: Option<String>,
}

#[allow(clippy::new_without_default)]
impl WorkspaceShell {
    pub fn new() -> Self {
        Self {
            active_panel: MainTab::Overview,
            bottom_tab: BottomTab::Console,
            active_source: None,
            source_text: None,
            source_error: None,
        }
    }

    pub fn set_active_panel(&mut self, tab: MainTab) {
        self.active_panel = tab;
    }

    pub fn active_panel(&self) -> MainTab {
        self.active_panel
    }

    pub fn active_source(&self) -> Option<&Path> {
        self.active_source.as_deref()
    }

    pub fn source_text(&self) -> Option<&str> {
        self.source_text.as_deref()
    }

    pub fn source_error(&self) -> Option<&str> {
        self.source_error.as_deref()
    }

    pub fn clear_source(&mut self) {
        self.active_source = None;
        self.source_text = None;
        self.source_error = None;
    }

    pub fn open_source(&mut self, path: PathBuf) -> Result<(), String> {
        self.active_source = Some(path.clone());
        self.source_text = None;
        self.source_error = None;
        self.active_panel = MainTab::Overview;

        match std::fs::read_to_string(&path) {
            Ok(source) => {
                self.source_text = Some(source);
                Ok(())
            }
            Err(error) => {
                let message = format!("Tidak dapat membaca {}: {}", path.display(), error);
                self.source_error = Some(message.clone());
                Err(message)
            }
        }
    }

    pub fn set_bottom_tab(&mut self, tab: BottomTab) {
        self.bottom_tab = tab;
    }

    pub fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<MivonApp>,
        state: &mut GuiState,
    ) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x171717))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.render_nav(window, cx, state))
                    .child(self.render_content(window, cx, state)),
            )
            .child(self.render_bottom(state, cx))
    }

    fn render_nav(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<MivonApp>,
        state: &GuiState,
    ) -> impl IntoElement {
        let active = self.active_panel;
        div()
            .id("gui-sidebar")
            .flex()
            .flex_col()
            .w(px(190.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .bg(rgb(0x262626))
            .child(sidebar_heading("PROJECT"))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .text_color(rgb(0xe2e8f0))
                    .child(state.project_name.as_str().to_string()),
            )
            .child(sidebar_heading("PROJECT FILES"))
            .children(source_file_rows(
                &state.files,
                state.project_root.as_deref(),
                self.active_source.as_deref(),
                cx,
            ))
            .child(sidebar_heading("WORKBENCH"))
            .child(nav_item("Overview", MainTab::Overview, active, cx))
            .child(nav_item(
                "Design Explorer",
                MainTab::DesignExplorer,
                active,
                cx,
            ))
            .child(nav_item("Simulation", MainTab::Simulation, active, cx))
            .child(nav_item("Waveform", MainTab::WaveformAnalysis, active, cx))
            .child(nav_item(
                "Debug & Inv.",
                MainTab::DebugInvestigation,
                active,
                cx,
            ))
            .child(nav_item(
                "Differential",
                MainTab::DifferentialAnalysis,
                active,
                cx,
            ))
            .child(nav_item("Verification", MainTab::Verification, active, cx))
            .child(nav_item("Coverage", MainTab::CoverageMetrics, active, cx))
            .child(nav_item("Trace", MainTab::TraceData, active, cx))
            .child(nav_item("Reports", MainTab::Reports, active, cx))
            .child(nav_item(
                "Notebook",
                MainTab::InvestigationNotebook,
                active,
                cx,
            ))
            .child(nav_item(
                "Signal Explorer",
                MainTab::SignalExplorer,
                active,
                cx,
            ))
            .child(nav_item("Event Trace", MainTab::EventTrace, active, cx))
            .child(nav_item("Causal Graph", MainTab::CausalGraph, active, cx))
            .child(nav_item(
                "Failure Inv.",
                MainTab::FailureInvestigation,
                active,
                cx,
            ))
            .child(nav_item("Profiler", MainTab::ProfilerAnalysis, active, cx))
            .child(nav_item(
                "Transaction",
                MainTab::TransactionAnalysis,
                active,
                cx,
            ))
            .child(nav_item("Clock & Reset", MainTab::ClockReset, active, cx))
            .child(nav_item("FSM Explorer", MainTab::FsmAnalysis, active, cx))
            .child(nav_item(
                "Regression",
                MainTab::RegressionAnalysis,
                active,
                cx,
            ))
            .child(nav_item("Tool & Env", MainTab::ToolEnvironment, active, cx))
            .child(nav_item(
                "Enterprise Collab",
                MainTab::EnterpriseCollab,
                active,
                cx,
            ))
            .child(nav_item(
                "Data & Trace",
                MainTab::DataTraceManagement,
                active,
                cx,
            ))
            .child(nav_item(
                "Workspace Presets",
                MainTab::WorkspacePresets,
                active,
                cx,
            ))
    }

    fn render_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<MivonApp>,
        state: &mut GuiState,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .size_full()
            .child(match self.active_panel {
                MainTab::Overview => div()
                    .flex()
                    .flex_row()
                    .size_full()
                    .child(super::panels::source_editor::SourceEditorPanel::render(
                        self.active_source.as_deref(),
                        self.source_text.as_deref(),
                        self.source_error.as_deref(),
                    ))
                    .child(super::panels::signal_monitor::SignalMonitorPanel::render(
                        state,
                    )),
                MainTab::DesignExplorer => div().child(DesignExplorerPanel::render(state)),
                MainTab::Simulation => div().child(SimulationPanel::render(window, cx, state)),
                MainTab::WaveformAnalysis => div().child(WaveformPanel::render(state)),
                MainTab::DebugInvestigation => div().child(DebugInvestigationPanel::render(state)),
                MainTab::DifferentialAnalysis => div().child(DifferentialPanel::render(state)),
                MainTab::Verification => div().child(VerificationPanel::render(state)),
                MainTab::CoverageMetrics => div().child(CoveragePanel::render(state)),
                MainTab::TraceData => div().child(TracePanel::render(state)),
                MainTab::Reports => div().child(ReportsPanel::render(state)),
                MainTab::InvestigationNotebook => div().child(InvestigationNotebook::render(state)),
                MainTab::SignalExplorer => div().child(SignalExplorerPanel::render(state)),
                MainTab::EventTrace => div().child(EventTracePanel::render(state)),
                MainTab::CausalGraph => div().child(CausalGraphPanel::render(state)),
                MainTab::FailureInvestigation => {
                    div().child(FailureInvestigationPanel::render(state))
                }
                MainTab::ProfilerAnalysis => div().child(ProfilerPanel::render(state)),
                MainTab::TransactionAnalysis => {
                    div().child(TransactionAnalysisPanel::render(state))
                }
                MainTab::ClockReset => div().child(ClockResetPanel::render(state)),
                MainTab::FsmAnalysis => div().child(FsmPanel::render(state)),
                MainTab::RegressionAnalysis => {
                    div().child(RegressionManagementPanel::render(state))
                }
                MainTab::ToolEnvironment => div().child(ToolEnvironmentPanel::render(state)),
                MainTab::EnterpriseCollab => div().child(EnterpriseCollabPanel::render(state)),
                MainTab::DataTraceManagement => {
                    div().child(DataTraceManagementPanel::render(state))
                }
                MainTab::WorkspacePresets => div().child(WorkspacePresetsPanel::render(state)),
            })
    }

    fn render_bottom(&self, state: &GuiState, cx: &mut Context<MivonApp>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .h(px(155.0))
            .bg(rgb(0x262626))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(8.0))
                    .py(px(4.0))
                    .bg(rgb(0x1a1a1a))
                    .child(nav_bottom_item(
                        "Problems",
                        BottomTab::Problems,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Console",
                        BottomTab::Console,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Signals",
                        BottomTab::Signals,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Waveform",
                        BottomTab::Waveform,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Trace",
                        BottomTab::Trace,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Benchmark",
                        BottomTab::Benchmark,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Coverage",
                        BottomTab::Coverage,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Assertions",
                        BottomTab::Assertions,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Terminal",
                        BottomTab::Terminal,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Pipeline",
                        BottomTab::Pipeline,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Debugger",
                        BottomTab::Debugger,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Regression",
                        BottomTab::Regression,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Synthesis",
                        BottomTab::Synthesis,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item(
                        "Formal",
                        BottomTab::Formal,
                        self.bottom_tab,
                        cx,
                    ))
                    .child(nav_bottom_item("CI", BottomTab::Ci, self.bottom_tab, cx)),
            )
            .child(self.render_bottom_content(state))
    }

    fn render_bottom_content(&self, state: &GuiState) -> impl IntoElement {
        match self.bottom_tab {
            BottomTab::Problems => data_panel(
                "Problems",
                state
                    .diagnostics
                    .iter()
                    .map(|diag| {
                        format!(
                            "{:?} {}:{} — {}",
                            diag.level, diag.file, diag.line, diag.message
                        )
                    })
                    .collect(),
            ),
            BottomTab::Console => data_panel(
                "Console",
                state.debug_events.iter().rev().take(8).cloned().collect(),
            ),
            BottomTab::Signals => data_panel(
                "Signals",
                state
                    .signals
                    .iter()
                    .take(8)
                    .map(|signal| {
                        format!(
                            "{} [{}] = {} ({})",
                            signal.name, signal.width, signal.value, signal.kind
                        )
                    })
                    .collect(),
            ),
            BottomTab::Waveform => data_panel(
                "Waveform",
                state
                    .waveform
                    .iter()
                    .take(8)
                    .map(|signal| {
                        format!(
                            "{} [{}] — {} transitions",
                            signal.name,
                            signal.width,
                            signal.trace.len()
                        )
                    })
                    .collect(),
            ),
            BottomTab::Trace => data_panel(
                "Trace",
                state.debug_events.iter().rev().take(8).cloned().collect(),
            ),
            BottomTab::Benchmark => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(BenchmarkPanel::render(state)),
            BottomTab::Coverage => data_panel(
                "Coverage",
                std::iter::once(format!(
                    "Lines: {}/{} · Branches: {}/{} ({:.1}%) · Toggles: {}",
                    state.coverage.line_hits,
                    state.coverage.line_items,
                    state.coverage.branch_covered,
                    state.coverage.branch_total,
                    state.coverage.branch_percent,
                    state.coverage.toggle_transitions
                ))
                .chain(
                    state
                        .coverage_bins
                        .iter()
                        .take(7)
                        .map(|bin| format!("{}: {}/{}", bin.name, bin.covered, bin.total)),
                )
                .collect(),
            ),
            BottomTab::Assertions => data_panel(
                "Assertions",
                state
                    .assertions
                    .iter()
                    .take(8)
                    .map(|assertion| {
                        format!(
                            "L{}:{} — pass {} / fail {}",
                            assertion.line, assertion.col, assertion.pass, assertion.fail
                        )
                    })
                    .collect(),
            ),
            BottomTab::Terminal => data_panel(
                "Terminal",
                state
                    .term_lines
                    .iter()
                    .rev()
                    .take(8)
                    .map(|line| format!("{}{}", if line.is_err { "ERR " } else { "" }, line.text))
                    .collect(),
            ),
            BottomTab::Pipeline => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(PipelinePanel::render(state)),
            BottomTab::Debugger => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(DebugInvestigationPanel::render(state)),
            BottomTab::Regression => data_panel(
                "Regression",
                std::iter::once(format!(
                    "Runs: {} · Passed: {} · Failed: {} · Incomplete: {}",
                    state.regression_result.total_runs,
                    state.regression_result.passed,
                    state.regression_result.failed,
                    state.regression_result.incomplete
                ))
                .chain(
                    state
                        .regression_result
                        .failure_clusters
                        .iter()
                        .take(7)
                        .cloned(),
                )
                .collect(),
            ),
            BottomTab::Synthesis => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(SynthesisPanel::render(state)),
            BottomTab::Formal => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(FormalPanel::render(state)),
            BottomTab::Ci => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(CiPanel::render(state)),
        }
    }
}

/// Item navigasi dengan highlight saat aktif.
fn nav_item(
    label: &'static str,
    tab: MainTab,
    active: MainTab,
    cx: &mut Context<MivonApp>,
) -> impl IntoElement {
    let is_active = active == tab;
    div()
        .flex()
        .flex_row()
        .px(px(12.0))
        .py(px(8.0))
        .bg(if is_active {
            rgb(0x3a3a3a)
        } else {
            rgb(0x262626)
        })
        .text_color(if is_active {
            rgb(0x0ea5e9)
        } else {
            rgb(0xa0a0a0)
        })
        .child(label)
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.set_active_panel(tab);
                cx.notify();
            }),
        )
}

/// Item navigasi bottom tab dengan highlight saat aktif.
fn nav_bottom_item(
    label: &'static str,
    tab: BottomTab,
    active: BottomTab,
    cx: &mut Context<MivonApp>,
) -> gpui::Div {
    let is_active = active == tab;
    div()
        .flex()
        .flex_row()
        .items_center()
        .px(px(8.0))
        .py(px(4.0))
        .bg(if is_active {
            rgb(0x3a3a3a)
        } else {
            rgb(0x1a1a1a)
        })
        .text_color(if is_active {
            rgb(0x0ea5e9)
        } else {
            rgb(0xa0a0a0)
        })
        .child(label)
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.set_bottom_tab(tab);
                cx.notify();
            }),
        )
}

fn sidebar_heading(label: &'static str) -> impl IntoElement {
    div()
        .px(px(12.0))
        .py(px(8.0))
        .text_color(rgb(0x64748b))
        .child(label)
}

fn source_file_rows(
    nodes: &[super::backend::FileNode],
    project_root: Option<&Path>,
    active_source: Option<&Path>,
    cx: &mut Context<MivonApp>,
) -> Vec<gpui::AnyElement> {
    let mut files = Vec::new();
    collect_source_files(nodes, &mut files);

    files
        .into_iter()
        .map(|path| {
            let selected = active_source == Some(path.as_path());
            let label = project_root
                .and_then(|root| path.strip_prefix(root).ok())
                .unwrap_or(&path)
                .display()
                .to_string();
            let selected_path = path.clone();
            div()
                .px(px(12.0))
                .py(px(5.0))
                .bg(if selected {
                    rgb(0x1e293b)
                } else {
                    rgb(0x262626)
                })
                .text_color(if selected {
                    rgb(0x60a5fa)
                } else {
                    rgb(0xcbd5e1)
                })
                .child(label)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if let Err(error) = this.open_source(selected_path.clone()) {
                            this.log(error);
                        }
                        cx.notify();
                    }),
                )
                .into_any_element()
        })
        .collect()
}

fn collect_source_files(nodes: &[super::backend::FileNode], files: &mut Vec<PathBuf>) {
    for node in nodes {
        if node.is_dir {
            collect_source_files(&node.children, files);
        } else if matches!(
            node.path
                .extension()
                .and_then(|extension| extension.to_str()),
            Some("sv" | "svh")
        ) {
            files.push(node.path.clone());
        }
    }
}

fn data_panel(title: &'static str, entries: Vec<String>) -> gpui::Div {
    let rows = if entries.is_empty() {
        vec![format!("No {} data yet", title.to_lowercase())]
    } else {
        entries
    };

    div().flex().flex_col().px(px(10.0)).py(px(6.0)).children(
        rows.into_iter()
            .map(|row| div().py(px(2.0)).text_color(rgb(0xcbd5e1)).child(row)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_source_loads_file_and_records_active_path() {
        let path = std::env::temp_dir().join(format!(
            "mivon-gui-source-{}-{}.sv",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, "module top; endmodule\n").unwrap();

        let mut workspace = WorkspaceShell::new();
        workspace.open_source(path.clone()).unwrap();

        assert_eq!(workspace.active_source(), Some(path.as_path()));
        assert_eq!(workspace.source_text(), Some("module top; endmodule\n"));
        assert_eq!(workspace.active_panel(), MainTab::Overview);

        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn open_source_surfaces_read_errors() {
        let path = std::env::temp_dir().join(format!(
            "mivon-gui-missing-{}-{}.sv",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut workspace = WorkspaceShell::new();

        assert!(workspace.open_source(path.clone()).is_err());
        assert_eq!(workspace.active_source(), Some(path.as_path()));
        assert!(workspace.source_error().is_some());
        assert!(workspace.source_text().is_none());
    }
}
