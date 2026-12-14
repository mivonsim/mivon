//! `MivonApp` — root view dan window utama gpui.
//!
//! Memproses GuiEvent dari worker thread dan me-render panel yang sesuai.

use gpui::prelude::*;
use gpui::{actions, div, px, Context, Render, Window};

use super::panels::{CommandPalette, StatusbarPanel};
use super::state::{BottomTab, GuiEvent, GuiState, MainTab};
use super::workspace::WorkspaceShell;
use super::{theme, ui};

actions!(
    MivonApp,
    [
        CompileAction,
        RunAction,
        PauseAction,
        StopAction,
        RestartAction
    ]
);

/// Root application entity.
pub struct MivonApp {
    state: GuiState,
    workspace: WorkspaceShell,
    command_palette: CommandPalette,
    event_poller_started: bool,
}

impl Default for MivonApp {
    fn default() -> Self {
        Self::new()
    }
}

impl MivonApp {
    pub fn new() -> Self {
        Self::new_with_args(Vec::new(), None, None)
    }

    pub fn tx(&self) -> std::sync::mpsc::Sender<super::state::GuiEvent> {
        self.state.tx.clone()
    }

    pub fn new_with_args(
        targets: Vec<std::path::PathBuf>,
        max_time: Option<u64>,
        top: Option<String>,
    ) -> Self {
        let mut state = GuiState::new();
        state.tool_environment = super::derive::tool_environment();
        let mut workspace = WorkspaceShell::new();
        if targets.is_empty() {
            if let Some(saved) = super::state::load_workspace() {
                state.max_time = saved.max_time;
                state.theme = match saved.theme.as_str() {
                    "Light" => super::state::ThemeVariant::Light,
                    "HighContrast" => super::state::ThemeVariant::HighContrast,
                    _ => super::state::ThemeVariant::Dark,
                };
                if let Some(root) = saved.project_root.map(std::path::PathBuf::from) {
                    if root.is_dir() {
                        state.project_name = saved.project_name;
                        state.files = super::backend::scan_tree(&root);
                        state.project_root = Some(root);
                        if let Some(path) = first_source_file(&state.files) {
                            if let Err(error) = workspace.open_source(path) {
                                state.log(error);
                            }
                        }
                    } else {
                        state.log(format!(
                            "Workspace tersimpan tidak ditemukan: {}",
                            root.display()
                        ));
                    }
                }
            }
        }
        if !targets.is_empty() {
            let dir = &targets[0];
            let project_root = if dir.is_dir() {
                Some(dir.clone())
            } else {
                dir.parent().map(|p| p.to_path_buf())
            };
            let files = super::backend::scan_tree(
                project_root.as_deref().unwrap_or(std::path::Path::new("")),
            );
            if let Some(root) = project_root {
                state.project_name = root
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Project".to_string());
                state.project_root = Some(root);
                state.files = files;
            }
            let source_target = if dir.is_file()
                && matches!(
                    dir.extension().and_then(|extension| extension.to_str()),
                    Some("sv" | "svh")
                ) {
                Some(dir.clone())
            } else {
                first_source_file(&state.files)
            };
            if let Some(path) = source_target {
                if let Err(error) = workspace.open_source(path) {
                    state.log(error);
                }
            }
        }
        if let Some(mt) = max_time {
            state.max_time = mt;
        }
        if let Some(t) = top {
            state.log(format!("Top module: {}", t));
        }
        if state.project_root.is_some() {
            super::state::save_workspace(&mut state);
        }
        Self {
            state,
            workspace,
            command_palette: CommandPalette::new(),
            event_poller_started: false,
        }
    }

    /// Poll event dari worker thread dan update state. Mengembalikan jumlah
    /// event yang diproses (0 = tidak ada perubahan → tidak perlu re-render).
    fn poll_events(&mut self) -> usize {
        use std::sync::mpsc::TryRecvError;
        let mut processed = 0;
        loop {
            match self.state.rx.try_recv() {
                Ok(event) => {
                    self.handle_event(event);
                    processed += 1;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        processed
    }

    fn handle_event(&mut self, event: super::state::GuiEvent) {
        use super::state::GuiEvent;
        match event {
            GuiEvent::CompileDone(result) => match result {
                Ok((info, design)) => {
                    // Derivasi nyata dari hasil compile (struktur, bukan runtime).
                    self.state.fsm_info = super::derive::fsm(Some(&design));
                    self.state.signal_infos = super::derive::signal_infos(Some(&info), &[], &[]);
                    self.state.design = Some(design);
                    self.state.compile_info = Some(info);
                    self.state.log("✅ Compile selesai");
                }
                Err(diags) => {
                    self.state.log("❌ Compile gagal");
                    for diag in diags.iter().take(20) {
                        self.state.log(format!(
                            "{}:{} — {:?}: {}",
                            diag.file, diag.line, diag.level, diag.message
                        ));
                    }
                    if diags.len() > 20 {
                        self.state
                            .log(format!("… {} diagnostik lainnya", diags.len() - 20));
                    }
                    self.state.diagnostics.extend(diags);
                    // Error compile harus langsung terlihat: buka footer dan
                    // tampilkan tab Problems (bukan menunggu user membuka manual).
                    self.state.bottom_open = true;
                    self.workspace.set_bottom_tab(BottomTab::Problems);
                }
            },
            GuiEvent::SimDone(result) => {
                self.state.is_running = false;
                self.state.is_paused = false;
                match result {
                    Ok(info) => {
                        // Derivasi data nyata SEBELUM field dipindah ke state.
                        self.state.events = super::backend::flatten_events(&info.waveform);
                        self.state.signal_infos = super::derive::signal_infos(
                            self.state.compile_info.as_ref(),
                            &info.signals,
                            &info.waveform,
                        );
                        self.state.coverage_bins = super::derive::coverage_bins(&info.coverage);
                        self.state.failures =
                            super::derive::failures(&info.assertions, &self.state.diagnostics);
                        self.state.profiler_result = super::derive::profiler(&info);
                        self.state.comparison_result =
                            super::derive::comparison(&self.state.prev_waveform, &info.waveform);
                        let (tests, matrix) =
                            super::derive::verification(&info.assertions, &info.coverage);
                        self.state.test_runs = tests;
                        self.state.verification_matrix = matrix;
                        self.state.clock_reset_info =
                            super::derive::clock_reset(&info.signals, &info.waveform);
                        self.state.trace_t_max = info
                            .waveform
                            .iter()
                            .filter_map(|w| w.trace.last().map(|(t, _)| *t))
                            .max()
                            .unwrap_or(0);
                        self.state.wave_cursor_b = self.state.trace_t_max;

                        self.state.signals = info.signals;
                        self.state.waveform = info.waveform.clone();
                        self.state.cycles = info.cycles;
                        self.state.sim_time_ms = info.sim_time_ms;
                        self.state.coverage = info.coverage;
                        self.state.assertions = info.assertions;
                        self.state.debug_events = info.debug_events.clone();
                        self.state.log(format!(
                            "✅ Simulasi selesai — {} signal, {} ms",
                            self.state.signals.len(),
                            info.sim_time_ms as u64
                        ));
                    }
                    Err(e) => {
                        self.state.log(format!("❌ Simulasi gagal: {}", e));
                    }
                }
            }
            GuiEvent::SimPaused(info) => {
                self.state.is_running = true;
                self.state.is_paused = true;
                self.state.events = super::backend::flatten_events(&info.waveform);
                self.state.profiler_result = super::derive::profiler(&info);
                self.state.coverage_bins = super::derive::coverage_bins(&info.coverage);
                self.state.clock_reset_info =
                    super::derive::clock_reset(&info.signals, &info.waveform);
                self.state.signal_infos = super::derive::signal_infos(
                    self.state.compile_info.as_ref(),
                    &info.signals,
                    &info.waveform,
                );
                self.state.signals = info.signals.clone();
                self.state.cycles = info.cycles;
                self.state.log("⏸ Simulasi dijeda");
            }
            GuiEvent::SynthDone(result) => {
                self.state.is_running = false;
                match result {
                    Ok(rep) => {
                        self.state.synth_report = Some(rep);
                        self.state.log("✅ Sintesis selesai");
                    }
                    Err(e) => self.state.log(format!("❌ Sintesis gagal: {}", e)),
                }
            }
            GuiEvent::FormalDone(result) => {
                self.state.is_running = false;
                match result {
                    Ok(rep) => {
                        let passed = rep.passed;
                        let total = rep.total;
                        self.state.formal_report = Some(rep);
                        self.state
                            .log(format!("✅ Formal selesai — {}/{} lulus", passed, total));
                    }
                    Err(e) => self.state.log(format!("❌ Formal gagal: {}", e)),
                }
            }
            GuiEvent::TermOutput(text, _is_err) => {
                self.state.log(format!("TERM: {}", text));
            }
            GuiEvent::TermExit(code) => {
                self.state.log(format!("TERM exit: {}", code));
            }
            GuiEvent::LspStarted(detail) => {
                self.state.lsp_connected = true;
                self.state.lsp_server_info = Some(detail.clone());
                self.state.log(format!("🔌 LSP siap: {}", detail));
            }
            GuiEvent::LspStopped(reason) => {
                self.state.lsp_connected = false;
                self.state.lsp_server_info = None;
                self.state.log(format!("⛔ LSP: {}", reason));
            }
            GuiEvent::LspDiagnostics(_file, diags) => {
                self.state.diagnostics.extend(diags);
            }
            GuiEvent::LspReply { .. } => {}
            GuiEvent::OpenProjectRequested => {
                super::app_cmds::trigger_open_project(&mut self.state);
                self.workspace.clear_source();
                if let Some(path) = first_source_file(&self.state.files) {
                    if let Err(error) = self.workspace.open_source(path) {
                        self.state.log(error);
                    }
                }
            }
            GuiEvent::CompileRequested => {
                super::app_cmds::trigger_compile(&mut self.state);
            }
            GuiEvent::RunRequested => {
                super::app_cmds::trigger_run(&mut self.state);
            }
            GuiEvent::PauseRequested => {
                super::app_cmds::trigger_pause(&mut self.state);
            }
            GuiEvent::StopRequested => {
                super::app_cmds::trigger_stop(&mut self.state);
            }
            GuiEvent::RestartRequested => {
                super::app_cmds::trigger_restart(&mut self.state);
            }
        }
    }

    pub fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.event_poller_started {
            self.event_poller_started = true;
            cx.spawn(async move |this, cx| loop {
                gpui::Timer::after(std::time::Duration::from_millis(100)).await;
                // Hanya minta re-render bila ada event nyata dari worker.
                // Notify buta tiap 100ms membuat render tree (yang mahal)
                // dieksekusi terus-menerus → CPU 100% walau idle.
                let result = this.update(cx, |app, cx| {
                    if app.poll_events() > 0 {
                        cx.notify();
                    }
                });
                if result.is_err() {
                    break;
                }
            })
            .detach();
        }

        // Poll event dari worker
        self.poll_events();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg())
            .child(self.render_header(cx))
            .child(self.render_body(window, cx))
            .child(self.render_statusbar())
            .child(self.command_palette.render(&self.state))
    }

    fn render_header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let design_ready = self.state.design.is_some();
        let project = if self.state.project_name.is_empty() {
            "-".to_string()
        } else {
            self.state.project_name.clone()
        };

        // Grup navigasi boleh menyusut & scroll; tombol aksi di kanan tidak
        // boleh menyusut agar tidak pernah terpotong seperti sebelumnya.
        let nav = div()
            .id("top-nav")
            .flex()
            .flex_row()
            .flex_1()
            .min_w(px(0.0))
            .gap(px(theme::SP1))
            .overflow_hidden()
            .child(event_button(
                "Open",
                "CWD",
                GuiEvent::OpenProjectRequested,
                cx,
            ))
            .child(
                top_nav_item("RTL", self.workspace_active(MainTab::Overview)).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.workspace.set_active_panel(MainTab::Overview);
                        cx.notify();
                    }),
                ),
            )
            .child(
                top_nav_item("Debug", self.workspace_active(MainTab::DebugInvestigation))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.workspace.set_active_panel(MainTab::DebugInvestigation);
                            cx.notify();
                        }),
                    ),
            )
            .child(
                top_nav_item("Analyze", self.workspace_active(MainTab::SignalExplorer))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.workspace.set_active_panel(MainTab::SignalExplorer);
                            cx.notify();
                        }),
                    ),
            )
            .child(
                top_nav_item("Trace", self.workspace_active(MainTab::TraceData)).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.workspace.set_active_panel(MainTab::TraceData);
                        cx.notify();
                    }),
                ),
            )
            .child(
                top_nav_item(
                    "Performance",
                    self.workspace_active(MainTab::ProfilerAnalysis),
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.workspace.set_active_panel(MainTab::ProfilerAnalysis);
                        cx.notify();
                    }),
                ),
            )
            .child(
                top_nav_item("Reports", self.workspace_active(MainTab::Reports)).on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.workspace.set_active_panel(MainTab::Reports);
                        cx.notify();
                    }),
                ),
            );

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .h(px(46.0))
            .px(px(theme::SP3))
            .bg(theme::surface())
            .border_b_1()
            .border_color(theme::border())
            .text_color(theme::text())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(26.0))
                    .h(px(26.0))
                    .rounded_lg()
                    .bg(theme::accent_soft())
                    .text_color(theme::accent())
                    .child("⬡"),
            )
            .child(div().text_size(px(theme::FONT_LG)).child("Mivon"))
            .child(ui::divider())
            .child(nav)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SP2))
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .rounded_lg()
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::border())
                    .flex_shrink_0()
                    .child(ui::status_dot(design_ready))
                    .child(
                        div()
                            .max_w(px(200.0))
                            .truncate()
                            .text_color(theme::text_muted())
                            .text_size(px(theme::FONT_XS))
                            .child(format!("Project: {}", project)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SP1))
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_color(if design_ready {
                                theme::success()
                            } else {
                                theme::text_dim()
                            })
                            .text_size(px(theme::FONT_XS))
                            .child(if design_ready {
                                "RTL ready"
                            } else {
                                "No design"
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SP1))
                    .flex_shrink_0()
                    .child(event_button(
                        "Compile",
                        "F7",
                        GuiEvent::CompileRequested,
                        cx,
                    ))
                    .child(event_button("Run", "F5", GuiEvent::RunRequested, cx))
                    .child(event_button("Pause", "F8", GuiEvent::PauseRequested, cx))
                    .child(event_button("Stop", "F9", GuiEvent::StopRequested, cx))
                    .child(event_button(
                        "Restart",
                        "F10",
                        GuiEvent::RestartRequested,
                        cx,
                    )),
            )
    }

    fn workspace_active(&self, tab: MainTab) -> bool {
        self.workspace.active_panel() == tab
    }

    fn render_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .bg(theme::bg())
            .child(self.workspace.render(window, cx, &mut self.state))
    }

    fn render_statusbar(&self) -> impl IntoElement {
        StatusbarPanel::render(&self.state)
    }

    pub fn set_bottom_tab(&mut self, tab: BottomTab) {
        self.workspace.set_bottom_tab(tab);
    }

    pub(crate) fn set_active_panel(&mut self, tab: MainTab) {
        self.workspace.set_active_panel(tab);
    }

    pub(crate) fn open_source(&mut self, path: std::path::PathBuf) -> Result<(), String> {
        self.workspace.open_source(path)
    }

    pub(crate) fn log(&mut self, message: String) {
        self.state.log(message);
    }

    /// Pilih baris tabel (signal, coverage bin, atau failure) untuk highlight.
    pub(crate) fn select_row(&mut self, row: super::state::SelectedRow) {
        self.state.selected_row = Some(row);
    }

    /// Buka/tutup footer (Problems/Console/Signals/...).
    pub(crate) fn toggle_bottom(&mut self) {
        self.state.bottom_open = !self.state.bottom_open;
    }
}

impl Render for MivonApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render(window, cx)
    }
}

fn top_nav_item(label: &'static str, selected: bool) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .px(px(theme::SP2))
        .py(px(6.0))
        .rounded_lg()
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
        .child(label)
}

fn event_button(
    label: &'static str,
    key: &'static str,
    event: GuiEvent,
    cx: &mut Context<MivonApp>,
) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP1))
        .px(px(theme::SP2))
        .py(px(4.0))
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(label),
        )
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(key),
        )
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                let _ = this.tx().send(event.clone());
                cx.notify();
            }),
        )
}

fn first_source_file(nodes: &[super::backend::FileNode]) -> Option<std::path::PathBuf> {
    for node in nodes {
        if node.is_dir {
            if let Some(path) = first_source_file(&node.children) {
                return Some(path);
            }
        } else if matches!(
            node.path
                .extension()
                .and_then(|extension| extension.to_str()),
            Some("sv" | "svh")
        ) {
            return Some(node.path.clone());
        }
    }
    None
}
