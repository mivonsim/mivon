//! Workspace Shell — navigasi, layout, docking, dan session manager.
//!
//! Panel dapat dibuka, ditutup, di-resize, dan di-dock sesuai workspace.
//! Shared investigation context: active run, active time, selected instance,
//! selected signal di-kebab di seluruh panel.

use gpui::prelude::*;
use gpui::{div, px, Context, IntoElement, Window};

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
use crate::theme;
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
            .bg(theme::bg())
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
        let active_group = group_of(active);

        let rail = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(theme::SP1))
            .w(px(52.0))
            .min_h(px(0.0))
            .py(px(theme::SP2))
            .bg(theme::card_alt())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded_lg()
                    .bg(theme::accent_soft())
                    .text_color(theme::accent())
                    .child("⬡"),
            )
            .child(rail_item("RTL", MainTab::Overview, 0, active_group, cx))
            .child(rail_item(
                "ANL",
                MainTab::SignalExplorer,
                1,
                active_group,
                cx,
            ))
            .child(rail_item("VER", MainTab::Verification, 2, active_group, cx))
            .child(rail_item("DAT", MainTab::TraceData, 3, active_group, cx))
            .child(rail_item(
                "SYS",
                MainTab::ToolEnvironment,
                4,
                active_group,
                cx,
            ));

        // Sidebar menampilkan item milik grup aktif saja (dipilih lewat rail).
        // Membatasi jumlah baris menjaga layout stabil (gpui 0.2.2 tidak stabil
        // bila satu kolom berisi puluhan/ratusan baris + scroll).
        let group_items: [(u8, &'static str, MainTab); 24] = [
            (0, "Overview", MainTab::Overview),
            (0, "Design Explorer", MainTab::DesignExplorer),
            (0, "Simulation", MainTab::Simulation),
            (0, "Waveform", MainTab::WaveformAnalysis),
            (0, "Debug & Inv.", MainTab::DebugInvestigation),
            (1, "Signal Explorer", MainTab::SignalExplorer),
            (1, "Event Trace", MainTab::EventTrace),
            (1, "Causal Graph", MainTab::CausalGraph),
            (1, "Failure Inv.", MainTab::FailureInvestigation),
            (1, "Profiler", MainTab::ProfilerAnalysis),
            (1, "Transaction", MainTab::TransactionAnalysis),
            (1, "Clock & Reset", MainTab::ClockReset),
            (1, "FSM Explorer", MainTab::FsmAnalysis),
            (2, "Differential", MainTab::DifferentialAnalysis),
            (2, "Verification", MainTab::Verification),
            (2, "Coverage", MainTab::CoverageMetrics),
            (2, "Regression", MainTab::RegressionAnalysis),
            (3, "Trace", MainTab::TraceData),
            (3, "Notebook", MainTab::InvestigationNotebook),
            (3, "Reports", MainTab::Reports),
            (3, "Data & Trace", MainTab::DataTraceManagement),
            (3, "Workspace Presets", MainTab::WorkspacePresets),
            (4, "Tool & Env", MainTab::ToolEnvironment),
            (4, "Enterprise Collab", MainTab::EnterpriseCollab),
        ];
        let group_titles = [
            "WORKBENCH",
            "ANALYSIS",
            "VERIFICATION",
            "DATA & REPORT",
            "SYSTEM",
        ];

        let mut sidebar_content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .child(sidebar_heading("PROJECT"))
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP3))
                    .py(px(theme::SP1))
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_MD))
                    .child(if state.project_name.is_empty() {
                        "-".to_string()
                    } else {
                        state.project_name.clone()
                    }),
            )
            .child(sidebar_heading(group_titles[active_group as usize]));

        for (group, label, tab) in group_items.iter() {
            if *group == active_group {
                sidebar_content = sidebar_content.child(nav_item(label, *tab, active, cx));
            }
        }

        // Daftar file bisa berisi ratusan baris, jadi hanya bagian ini yang
        // di-scroll; heading + item navigasi grup tetap terlihat di atas.
        sidebar_content = sidebar_content
            .child(sidebar_heading("PROJECT FILES"))
            .child(
                div()
                    .id("gui-file-list")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .children(source_file_rows(
                        &state.files,
                        state.project_root.as_deref(),
                        self.active_source.as_deref(),
                        cx,
                    )),
            );

        let sidebar = div()
            .id("gui-sidebar")
            .flex()
            .flex_col()
            .w(px(210.0))
            .h_full()
            .min_h(px(0.0))
            .overflow_hidden()
            .bg(theme::surface())
            .child(sidebar_content);

        div()
            .flex()
            .flex_row()
            .min_h(px(0.0))
            .child(rail)
            .child(sidebar)
    }

    fn render_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<MivonApp>,
        state: &mut GuiState,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .bg(theme::bg())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::border())
                    .rounded_lg()
                    .overflow_hidden()
                    .p(px(theme::SP3))
                    .child(match self.active_panel {
                MainTab::Overview => div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .gap(px(theme::SP3))
                    .child(super::panels::OverviewPanel::render(state))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_h(px(0.0))
                            .gap(px(theme::SP3))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .child(
                                        super::panels::source_editor::SourceEditorPanel::render(
                                            self.active_source.as_deref(),
                                            self.source_text.as_deref(),
                                            self.source_error.as_deref(),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .w(px(320.0))
                                    .min_h(px(0.0))
                                    .child(
                                        super::panels::signal_monitor::SignalMonitorPanel::render(
                                            state,
                                        ),
                                    ),
                            ),
                    ),
                MainTab::DesignExplorer => div().child(DesignExplorerPanel::render(state)),
                MainTab::Simulation => div().child(SimulationPanel::render(window, cx, state)),
                MainTab::WaveformAnalysis => div().child(WaveformPanel::render(state)),
                MainTab::DebugInvestigation => div().child(DebugInvestigationPanel::render(state)),
                MainTab::DifferentialAnalysis => div().child(DifferentialPanel::render(state)),
                MainTab::Verification => div().child(VerificationPanel::render(state)),
                MainTab::CoverageMetrics => div().child(CoveragePanel::render(state, cx)),
                MainTab::TraceData => div().child(TracePanel::render(state)),
                MainTab::Reports => div().child(ReportsPanel::render(state)),
                MainTab::InvestigationNotebook => div().child(InvestigationNotebook::render(state)),
                MainTab::SignalExplorer => div().child(SignalExplorerPanel::render(state, cx)),
                MainTab::EventTrace => div().child(EventTracePanel::render(state)),
                MainTab::CausalGraph => div().child(CausalGraphPanel::render(state)),
                MainTab::FailureInvestigation => {
                    div().child(FailureInvestigationPanel::render(state, cx))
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
            )
    }

    fn render_bottom(&self, state: &GuiState, cx: &mut Context<MivonApp>) -> impl IntoElement {
        // Footer tertutup: sisakan strip tipis berisi tombol buka + ringkasan.
        if !state.bottom_open {
            return div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP2))
                .h(px(28.0))
                .flex_shrink_0()
                .px(px(theme::SP2))
                .bg(theme::surface())
                .border_t_1()
                .border_color(theme::border())
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_XS))
                .child(bottom_toggle(true, cx))
                .child(format!(
                    "{}  ·  {} diagnostics",
                    bottom_tab_label(self.bottom_tab),
                    state.diagnostics.len()
                ));
        }

        div()
            .flex()
            .flex_col()
            .h(px(155.0))
            .flex_shrink_0()
            .bg(theme::surface())
            .border_t_1()
            .border_color(theme::border())
            .text_color(theme::text())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SP1))
                    .px(px(theme::SP2))
                    .py(px(theme::SP1))
                    .bg(theme::surface())
                    .child(
                        div()
                            .id("bottom-tabs")
                            .flex()
                            .flex_row()
                            .gap(px(theme::SP1))
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_x_scroll()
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
                    .child(bottom_toggle(false, cx)),
            )
            .child(
                div()
                    .id("bottom-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(self.render_bottom_content(state)),
            )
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

/// Kelompok navigasi untuk rail kiri (0=Workbench, 1=Analysis,
/// 2=Verification, 3=Data, 4=System).
fn group_of(tab: MainTab) -> u8 {
    match tab {
        MainTab::Overview
        | MainTab::DesignExplorer
        | MainTab::Simulation
        | MainTab::WaveformAnalysis
        | MainTab::DebugInvestigation => 0,
        MainTab::SignalExplorer
        | MainTab::EventTrace
        | MainTab::CausalGraph
        | MainTab::FailureInvestigation
        | MainTab::ProfilerAnalysis
        | MainTab::TransactionAnalysis
        | MainTab::ClockReset
        | MainTab::FsmAnalysis => 1,
        MainTab::DifferentialAnalysis
        | MainTab::Verification
        | MainTab::CoverageMetrics
        | MainTab::RegressionAnalysis => 2,
        MainTab::TraceData
        | MainTab::InvestigationNotebook
        | MainTab::Reports
        | MainTab::DataTraceManagement
        | MainTab::WorkspacePresets => 3,
        MainTab::ToolEnvironment | MainTab::EnterpriseCollab => 4,
    }
}

/// Item rail ikon (label pendek) untuk lompat ke panel default grup.
fn rail_item(
    label: &'static str,
    tab: MainTab,
    group: u8,
    active_group: u8,
    cx: &mut Context<MivonApp>,
) -> gpui::Div {
    let is_active = group == active_group;
    let mut item = div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(40.0))
        .h(px(34.0))
        .rounded_lg()
        .bg(if is_active {
            theme::accent_soft()
        } else {
            theme::card_alt()
        })
        .text_color(if is_active {
            theme::accent()
        } else {
            theme::text_dim()
        })
        .text_size(px(theme::FONT_XS))
        .child(label);
    if !is_active {
        item = item.hover(|style| style.bg(theme::row_hover()));
    }
    item.on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(move |this, _, _, cx| {
            this.set_active_panel(tab);
            cx.notify();
        }),
    )
}

/// Item navigasi dengan highlight saat aktif.
fn nav_item(
    label: &'static str,
    tab: MainTab,
    active: MainTab,
    cx: &mut Context<MivonApp>,
) -> impl IntoElement {
    let is_active = active == tab;

    let mut item = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(theme::SP2))
        .px(px(theme::SP2))
        .py(px(6.0))
        .rounded_lg()
        .bg(if is_active {
            theme::accent_soft()
        } else {
            theme::surface()
        })
        .text_color(if is_active {
            theme::accent()
        } else {
            theme::text_muted()
        })
        .text_size(px(theme::FONT_SM))
        .child(div().w(px(2.0)).h(px(14.0)).bg(if is_active {
            theme::accent()
        } else {
            theme::surface()
        }))
        .child(label);
    if !is_active {
        item = item.hover(|style| style.bg(theme::row_hover()));
    }
    item.on_mouse_down(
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
    let mut item = div()
        .flex()
        .flex_row()
        .items_center()
        .px(px(theme::SP2))
        .py(px(3.0))
        .rounded_lg()
        .border_b_1()
        .border_color(if is_active {
            theme::accent()
        } else {
            theme::surface()
        })
        .bg(if is_active {
            theme::accent_soft()
        } else {
            theme::surface()
        })
        .text_color(if is_active {
            theme::accent()
        } else {
            theme::text_muted()
        })
        .text_size(px(theme::FONT_XS))
        .child(label);
    if !is_active {
        item = item.hover(|style| style.bg(theme::row_hover()));
    }
    item.on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(move |this, _, _, cx| {
            this.set_bottom_tab(tab);
            cx.notify();
        }),
    )
}

/// Tombol buka/tutup footer (Problems/Console/...).
fn bottom_toggle(collapsed: bool, cx: &mut Context<MivonApp>) -> gpui::Div {
    div()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(2.0))
        .rounded_lg()
        .bg(theme::card_alt())
        .text_color(theme::text_muted())
        .text_size(px(theme::FONT_XS))
        .hover(|style| style.bg(theme::row_hover()))
        .child(if collapsed { "▸ Panel" } else { "▾" })
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.toggle_bottom();
                cx.notify();
            }),
        )
}

/// Label tab footer aktif (dipakai strip saat footer tertutup).
fn bottom_tab_label(tab: BottomTab) -> &'static str {
    match tab {
        BottomTab::Problems => "Problems",
        BottomTab::Console => "Console",
        BottomTab::Signals => "Signals",
        BottomTab::Waveform => "Waveform",
        BottomTab::Trace => "Trace",
        BottomTab::Benchmark => "Benchmark",
        BottomTab::Coverage => "Coverage",
        BottomTab::Assertions => "Assertions",
        BottomTab::Terminal => "Terminal",
        BottomTab::Pipeline => "Pipeline",
        BottomTab::Debugger => "Debugger",
        BottomTab::Regression => "Regression",
        BottomTab::Synthesis => "Synthesis",
        BottomTab::Formal => "Formal",
        BottomTab::Ci => "CI",
    }
}

fn sidebar_heading(label: &'static str) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .px(px(theme::SP3))
        .pt(px(theme::SP3))
        .pb(px(theme::SP1))
        .text_color(theme::text_dim())
        .text_size(px(theme::FONT_XS))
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

    // Urutkan: file aktif paling atas, lalu yang paling dekat dengan root.
    // Repo ini berisi ribuan `.sv` (mayoritas di fuzz corpus), sehingga urutan
    // mentah hasil scan hanya menampilkan file corpus yang tidak relevan.
    files.sort_by(|a, b| {
        let a_active = active_source == Some(a.as_path());
        let b_active = active_source == Some(b.as_path());
        b_active
            .cmp(&a_active)
            .then_with(|| a.components().count().cmp(&b.components().count()))
            .then_with(|| a.cmp(b))
    });

    // Batasi jumlah baris yang dirender. Proyek besar (mis. seluruh repo) bisa
    // berisi ribuan file `.sv`; merender semuanya di sidebar 210px membuat
    // layout tak konvergen (CPU 100%, window hitam). Tampilkan subset + ringkasan.
    const MAX_ROWS: usize = 40;
    let total = files.len();
    let shown = total.min(MAX_ROWS);

    let mut rows: Vec<gpui::AnyElement> = files
        .into_iter()
        .take(MAX_ROWS)
        .map(|path| {
            let selected = active_source == Some(path.as_path());
            let label = project_root
                .and_then(|root| path.strip_prefix(root).ok())
                .unwrap_or(&path)
                .display()
                .to_string();
            let selected_path = path.clone();
            let mut row = div()
                .flex_shrink_0()
                .px(px(theme::SP3))
                .py(px(4.0))
                .truncate()
                .bg(if selected {
                    theme::accent_soft()
                } else {
                    theme::surface()
                })
                .text_color(if selected {
                    theme::accent()
                } else {
                    theme::text_muted()
                })
                .text_size(px(theme::FONT_SM))
                .child(label);
            if !selected {
                row = row.hover(|style| style.bg(theme::row_hover()));
            }
            row.on_mouse_down(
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
        .collect();

    if total > shown {
        rows.push(
            div()
                .flex_shrink_0()
                .px(px(theme::SP3))
                .py(px(4.0))
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(format!("… {} file lainnya", total - shown))
                .into_any_element(),
        );
    }

    rows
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

    div()
        .flex()
        .flex_col()
        .px(px(theme::SP2))
        .py(px(theme::SP1))
        .children(rows.into_iter().map(|row| {
            div()
                .py(px(1.0))
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_SM))
                .child(row)
        }))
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
