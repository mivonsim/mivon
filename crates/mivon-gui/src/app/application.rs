//! Root application `MivonApp` — window utama gpui.
//!
//! Menyatukan `GuiState` (data), `WorkspaceShell` (layout/navigasi),
//! `DesignSession` (shared revision artifact), shell (sidebar/navbar/
//! inspector/bottom/statusbar), dan dispatcher 50 halaman workspace.

use gpui::prelude::*;
use gpui::{actions, div, px, Context, Render, Window};

use super::navigation::{PageId, WorkspaceId};
use super::session::{fingerprint_paths, ArtifactKind, DesignSession};
use super::workspace::WorkspaceShell;
use crate::shell;
use crate::shell::palette::CommandPalette;
use crate::state::{GuiEvent, GuiState, ThemeVariant};
use crate::theme;
use crate::workspaces;

actions!(
    MivonApp,
    [
        CompileAction,
        SynthAction,
        RunAction,
        PauseAction,
        StopAction,
        RestartAction,
        TogglePaletteAction,
        FormatAction,
        GenerateAction,
        SaveAction,
        ThemeAction,
        FormalAction
    ]
);

pub struct MivonAppImpl {
    pub(crate) state: GuiState,
    pub(crate) workspace: WorkspaceShell,
    pub(crate) session: DesignSession,
    pub(crate) command_palette: CommandPalette,
    event_poller_started: bool,
}

/// Root application entity.
pub struct MivonApp {
    pub(crate) inner: Box<MivonAppImpl>,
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

    pub fn tx(&self) -> std::sync::mpsc::Sender<GuiEvent> {
        self.inner.state.tx.clone()
    }

    pub fn new_with_args(
        targets: Vec<std::path::PathBuf>,
        max_time: Option<u64>,
        top: Option<String>,
    ) -> Self {
        let mut state = GuiState::new();
        state.tool_environment = crate::derive::tool_environment();
        let mut workspace = WorkspaceShell::new();
        let mut session = DesignSession::new("");

        if targets.is_empty() {
            if let Some(saved) = crate::state::load_workspace() {
                state.max_time = saved.max_time;
                state.theme = match saved.theme.as_str() {
                    "Light" => ThemeVariant::Light,
                    "HighContrast" => ThemeVariant::HighContrast,
                    _ => ThemeVariant::Dark,
                };
                if let Some(root) = saved.project_root.clone().map(std::path::PathBuf::from) {
                    if root.is_dir() {
                        state.project_name = saved.project_name.clone();
                        state.files = crate::backend::scan_tree(&root);
                        state.project_root = Some(root);
                        if let Some(path) = first_source_file(&state.files) {
                            if let Err(error) = workspace.open_source(path) {
                                state.log(error);
                            } else {
                                workspace.set_page(PageId::EditorEditor);
                            }
                        }
                    } else {
                        state.log(format!(
                            "Workspace tersimpan tidak ditemukan: {}",
                            root.display()
                        ));
                    }
                }
                // Restore layout UI: workspace/halaman aktif, bottom panel,
                // sidebar, dan VM terpilih.
                if let Some(tag) = saved.active_workspace.as_deref() {
                    let ws = match tag {
                        "EDITOR" => Some(WorkspaceId::Editor),
                        "SIMULATION" => Some(WorkspaceId::Simulation),
                        "SYNTHESIS" => Some(WorkspaceId::Synthesis),
                        "VM" => Some(WorkspaceId::Vm),
                        _ => None,
                    };
                    if let Some(ws) = ws {
                        workspace.set_workspace(ws);
                        if let Some(num) = saved.active_page {
                            if let Some(page) = crate::app::navigation::pages_of(ws)
                                .into_iter()
                                .find(|p| p.number() == num)
                            {
                                workspace.set_page(page);
                            }
                        }
                    }
                }
                workspace.bottom_open = saved.bottom_open;
                if let Some(tab) = saved.bottom_tab.as_deref() {
                    workspace.bottom_tab = match tab {
                        "Terminal" => crate::app::workspace::BottomTab::Terminal,
                        "Logs" => crate::app::workspace::BottomTab::Logs,
                        "Task Queue" => crate::app::workspace::BottomTab::Tasks,
                        _ => crate::app::workspace::BottomTab::Diagnostics,
                    };
                }
                workspace.sidebar_expanded = saved.sidebar_expanded;
                if saved.vm_selected.is_some() {
                    state.vm_selected = saved.vm_selected.clone();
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
            let files = crate::backend::scan_tree(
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
                } else {
                    workspace.set_page(PageId::EditorEditor);
                }
            }
        }
        if let Some(mt) = max_time {
            state.max_time = mt;
        }
        if let Some(t) = top {
            state.log(format!("Top module: {}", t));
        }
        apply_theme(&state);
        session.project_id = if state.project_name.is_empty() {
            "untitled".to_string()
        } else {
            state.project_name.clone()
        };
        session.build_config = format!("max_time={}", state.max_time);
        session.observe_source(source_fingerprint(&state));
        if state.project_root.is_some() {
            crate::state::save_workspace_with_shell(&mut state, &workspace);
        }
        state.refresh_vm();
        Self {
            inner: Box::new(MivonAppImpl {
                state,
                workspace,
                session,
                command_palette: CommandPalette::new(),
                event_poller_started: false,
            }),
        }
    }

    /// Poll event dari worker thread dan update state. Mengembalikan jumlah
    /// event yang diproses (0 = tidak ada perubahan → tidak perlu re-render).
    fn poll_events(&mut self) -> usize {
        use std::sync::mpsc::TryRecvError;
        let mut processed = 0;
        loop {
            match self.inner.state.rx.try_recv() {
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

    fn handle_event(&mut self, event: GuiEvent) {
        let inner = &mut *self.inner;
        match event {
            GuiEvent::CompileDone(result) => match result {
                Ok((info, design)) => {
                    inner.state.fsm_info = crate::derive::fsm(Some(&design));
                    inner.state.signal_infos = crate::derive::signal_infos(Some(&info), &[], &[]);
                    inner.state.design = Some(design);
                    inner.state.compile_info = Some(info);
                    inner.session.record(ArtifactKind::Elaborated, "compile");
                    inner.state.refresh_vm();
                    inner.state.log("✅ Compile selesai");
                }
                Err(diags) => {
                    inner.state.log("❌ Compile gagal");
                    for diag in diags.iter().take(20) {
                        inner.state.log(format!(
                            "{}:{} — {:?}: {}",
                            diag.file, diag.line, diag.level, diag.message
                        ));
                    }
                    if diags.len() > 20 {
                        inner
                            .state
                            .log(format!("… {} diagnostik lainnya", diags.len() - 20));
                    }
                    inner.state.diagnostics.extend(diags);
                    inner.workspace.bottom_open = true;
                    inner.workspace.bottom_tab = crate::app::workspace::BottomTab::Diagnostics;
                }
            },
            GuiEvent::SimDone(result) => {
                inner.state.is_running = false;
                inner.state.is_paused = false;
                match result {
                    Ok(info) => {
                        inner.state.events = crate::backend::flatten_events(&info.waveform);
                        inner.state.signal_infos = crate::derive::signal_infos(
                            inner.state.compile_info.as_ref(),
                            &info.signals,
                            &info.waveform,
                        );
                        inner.state.coverage_bins = crate::derive::coverage_bins(&info.coverage);
                        inner.state.failures =
                            crate::derive::failures(&info.assertions, &inner.state.diagnostics);
                        inner.state.profiler_result = crate::derive::profiler(&info);
                        inner.state.comparison_result =
                            crate::derive::comparison(&inner.state.prev_waveform, &info.waveform);
                        let (tests, matrix) =
                            crate::derive::verification(&info.assertions, &info.coverage);
                        inner.state.test_runs = tests;
                        inner.state.verification_matrix = matrix;
                        inner.state.clock_reset_info =
                            crate::derive::clock_reset(&info.signals, &info.waveform);
                        inner.state.trace_t_max = info
                            .waveform
                            .iter()
                            .filter_map(|w| w.trace.last().map(|(t, _)| *t))
                            .max()
                            .unwrap_or(0);
                        inner.state.wave_cursor_b = inner.state.trace_t_max;

                        inner.state.signals = info.signals;
                        inner.state.waveform = info.waveform.clone();
                        inner.state.cycles = info.cycles;
                        inner.state.sim_time_ms = info.sim_time_ms;
                        inner.state.coverage = info.coverage;
                        inner.state.assertions = info.assertions;
                        inner.state.debug_events = info.debug_events.clone();
                        inner.session.record(ArtifactKind::Simulation, "simulation");
                        inner.state.log(format!(
                            "✅ Simulasi selesai — {} signal, {} ms",
                            inner.state.signals.len(),
                            info.sim_time_ms as u64
                        ));
                    }
                    Err(e) => {
                        inner.state.log(format!("❌ Simulasi gagal: {}", e));
                    }
                }
            }
            GuiEvent::SimPaused(info) => {
                inner.state.is_running = true;
                inner.state.is_paused = true;
                inner.state.events = crate::backend::flatten_events(&info.waveform);
                inner.state.profiler_result = crate::derive::profiler(&info);
                inner.state.coverage_bins = crate::derive::coverage_bins(&info.coverage);
                inner.state.clock_reset_info =
                    crate::derive::clock_reset(&info.signals, &info.waveform);
                inner.state.signal_infos = crate::derive::signal_infos(
                    inner.state.compile_info.as_ref(),
                    &info.signals,
                    &info.waveform,
                );
                inner.state.signals = info.signals.clone();
                inner.state.cycles = info.cycles;
                inner.state.log("⏸ Simulasi dijeda");
            }
            GuiEvent::SynthDone(result) => {
                inner.state.is_running = false;
                match result {
                    Ok(mut rep) => {
                        inner.state.synth_data = Some(std::mem::take(&mut rep.data));
                        inner.state.synth_report = Some(rep);
                        inner.session.record(ArtifactKind::Netlist, "synthesis");
                        inner.state.log("✅ Sintesis selesai");
                    }
                    Err(e) => inner.state.log(format!("❌ Sintesis gagal: {}", e)),
                }
            }
            GuiEvent::FormalDone(result) => {
                inner.state.is_running = false;
                match result {
                    Ok(rep) => {
                        let passed = rep.passed;
                        let total = rep.total;
                        for (name, status) in &rep.results {
                            inner.state.log(format!("  formal: {} — {}", name, status));
                        }
                        inner.state.formal_report = Some(rep);
                        inner
                            .state
                            .log(format!("✅ Formal selesai — {}/{} lulus", passed, total));
                    }
                    Err(e) => inner.state.log(format!("❌ Formal gagal: {}", e)),
                }
            }
            GuiEvent::TermOutput(text, is_err) => {
                inner
                    .state
                    .term_lines
                    .push(crate::state::TermLine { text, is_err });
                if inner.state.term_lines.len() > 500 {
                    let excess = inner.state.term_lines.len() - 500;
                    inner.state.term_lines.drain(0..excess);
                }
            }
            GuiEvent::TermExit(code) => {
                inner.state.term_running = false;
                inner.state.log(format!("TERM exit: {}", code));
            }
            GuiEvent::LspStarted(detail) => {
                inner.state.lsp_connected = true;
                inner.state.lsp_server_info = Some(detail.clone());
                inner.state.log(format!("🔌 LSP siap: {}", detail));
            }
            GuiEvent::LspStopped(reason) => {
                inner.state.lsp_connected = false;
                inner.state.lsp_server_info = None;
                inner.state.log(format!("⛔ LSP: {}", reason));
            }
            GuiEvent::LspDiagnostics(_file, diags) => {
                inner.state.diagnostics.extend(diags);
            }
            GuiEvent::LspReply { .. } => {}
            GuiEvent::OpenProjectRequested => {
                crate::app_cmds::trigger_open_project(&mut inner.state);
                inner.workspace.clear_source();
                inner.session = DesignSession::new(inner.state.project_name.clone());
                inner.session.build_config = format!("max_time={}", inner.state.max_time);
                inner
                    .session
                    .observe_source(source_fingerprint(&inner.state));
                if let Some(path) = first_source_file(&inner.state.files) {
                    if let Err(error) = inner.workspace.open_source(path) {
                        inner.state.log(error);
                    } else {
                        inner.workspace.set_page(PageId::EditorEditor);
                    }
                }
                crate::state::save_workspace_with_shell(&mut inner.state, &inner.workspace);
            }
            GuiEvent::CompileRequested => {
                if inner.state.project_root.is_some() {
                    sync_source_rev(&inner.state, &mut inner.session);
                }
                crate::app_cmds::trigger_compile(&mut inner.state);
            }
            GuiEvent::SynthRequested => {
                crate::app_cmds::trigger_synth(&mut inner.state);
            }
            GuiEvent::RunRequested => {
                crate::app_cmds::trigger_run(&mut inner.state);
            }
            GuiEvent::PauseRequested => {
                crate::app_cmds::trigger_pause(&mut inner.state);
            }
            GuiEvent::StopRequested => {
                crate::app_cmds::trigger_stop(&mut inner.state);
            }
            GuiEvent::RestartRequested => {
                crate::app_cmds::trigger_restart(&mut inner.state);
            }
            GuiEvent::TogglePaletteRequested => {
                inner.command_palette.toggle();
            }
            GuiEvent::ExportDiagnosticsRequested => {
                match export_diagnostics_report(&inner.state, &inner.workspace, &inner.session) {
                    Ok(path) => inner
                        .state
                        .log(format!("🧾 Diagnostics diekspor: {}", path.display())),
                    Err(e) => inner
                        .state
                        .log(format!("❌ Export diagnostics gagal: {}", e)),
                }
            }
            GuiEvent::FormatRequested => {
                crate::app_cmds::trigger_format(&mut inner.state, &mut inner.workspace);
            }
            GuiEvent::GenerateRequested => {
                crate::app_cmds::trigger_generate(&mut inner.state, &mut inner.workspace);
            }
            GuiEvent::SaveRequested => {
                crate::app_cmds::trigger_save(&mut inner.state, &mut inner.workspace);
            }
            GuiEvent::FormalRequested => {
                crate::app_cmds::trigger_formal(&mut inner.state);
            }
        }
    }

    pub fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.inner.event_poller_started {
            self.inner.event_poller_started = true;
            cx.spawn(async move |this, cx| loop {
                gpui::Timer::after(std::time::Duration::from_millis(100)).await;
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

        self.poll_events();

        let page = self.inner.workspace.active_page;

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg())
            .text_color(theme::text())
            .child(shell::navbar::render(
                &self.inner.state,
                &self.inner.workspace,
                &self.inner.session,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(shell::sidebar::render(&self.inner.workspace, cx))
                    .child(
                        if self.inner.workspace.active_workspace == WorkspaceId::Vm {
                            workspaces::vm::sidebar(&self.inner.state, cx).into_any_element()
                        } else {
                            div().into_any_element()
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .min_h(px(0.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .min_h(px(0.0))
                                            .p(px(theme::SP3))
                                            .overflow_hidden()
                                            .child(shell::navbar::stale_banner(
                                                &self.inner.session,
                                                self.inner.workspace.active_workspace,
                                                cx,
                                            ))
                                            .child(workspaces::render(
                                                page,
                                                &mut self.inner.state,
                                                &self.inner.workspace,
                                                &self.inner.session,
                                                cx,
                                            )),
                                    )
                                    .child(shell::inspector::render(
                                        page,
                                        &self.inner.state,
                                        &self.inner.workspace,
                                        &self.inner.session,
                                    )),
                            )
                            .child(shell::bottom_panel::render(
                                &self.inner.state,
                                &self.inner.workspace,
                                &self.inner.session,
                                cx,
                            )),
                    ),
            )
            .child(shell::statusbar::render(
                &self.inner.state,
                &self.inner.workspace,
                &self.inner.session,
            ))
            .child(self.inner.command_palette.render(cx))
    }

    // ── Aksi navigasi/shell untuk shell & halaman ──

    pub(crate) fn navigate(&mut self, page: PageId) {
        self.inner.workspace.set_page(page);
        if page.workspace() == WorkspaceId::Vm {
            self.inner.state.refresh_vm();
        }
        crate::state::save_workspace_with_shell(&mut self.inner.state, &self.inner.workspace);
    }

    pub(crate) fn set_workspace(&mut self, ws: WorkspaceId) {
        self.inner.workspace.set_workspace(ws);
        if sync_source_rev(&self.inner.state, &mut self.inner.session) {
            self.inner.state.log(format!(
                "⚠ Source berubah — artifact lama ditandai STALE (rev r{})",
                self.inner.session.source_rev
            ));
        }
        if ws == WorkspaceId::Vm {
            self.inner.state.refresh_vm();
        }
        crate::state::save_workspace_with_shell(&mut self.inner.state, &self.inner.workspace);
    }

    /// Rebuild artifact yang stale pada workspace aktif. Memilih aksi sesuai
    /// workspace dan status dependency: elaborated stale → compile, simulation
    /// saja stale → run ulang, synthesis stale → synth.
    pub(crate) fn rebuild_workspace(&mut self) {
        let ws = self.inner.workspace.active_workspace;
        let elab_ready = self.inner.session.has(ArtifactKind::Elaborated)
            && !self.inner.session.is_stale(ArtifactKind::Elaborated);
        let event = match ws {
            WorkspaceId::Simulation if elab_ready => GuiEvent::RunRequested,
            WorkspaceId::Synthesis if elab_ready => GuiEvent::SynthRequested,
            _ => GuiEvent::CompileRequested,
        };
        let label = match event {
            GuiEvent::RunRequested => "run",
            GuiEvent::SynthRequested => "synthesis",
            _ => "compile",
        };
        self.inner.state.log(format!(
            "↻ Rebuild {} ({}) — rev r{}",
            ws.tag(),
            label,
            self.inner.session.source_rev
        ));
        let _ = self.inner.state.tx.send(event);
    }

    pub(crate) fn set_bottom_tab(&mut self, tab: crate::app::workspace::BottomTab) {
        self.inner.workspace.bottom_tab = tab;
        self.inner.workspace.bottom_open = true;
        crate::state::save_workspace_with_shell(&mut self.inner.state, &self.inner.workspace);
    }

    pub(crate) fn toggle_bottom(&mut self) {
        self.inner.workspace.bottom_open = !self.inner.workspace.bottom_open;
        crate::state::save_workspace_with_shell(&mut self.inner.state, &self.inner.workspace);
    }

    pub(crate) fn toggle_sidebar(&mut self) {
        self.inner.workspace.sidebar_expanded = !self.inner.workspace.sidebar_expanded;
        crate::state::save_workspace_with_shell(&mut self.inner.state, &self.inner.workspace);
    }

    pub(crate) fn toggle_theme(&mut self) {
        self.inner.state.theme = match self.inner.state.theme {
            ThemeVariant::Dark => ThemeVariant::Light,
            ThemeVariant::Light => ThemeVariant::HighContrast,
            ThemeVariant::HighContrast => ThemeVariant::Dark,
        };
        apply_theme(&self.inner.state);
        crate::state::save_workspace_with_shell(&mut self.inner.state, &self.inner.workspace);
    }

    pub(crate) fn close_palette(&mut self) {
        self.inner.command_palette.toggle();
    }

    pub(crate) fn open_source(&mut self, path: std::path::PathBuf) -> Result<(), String> {
        let result = self.inner.workspace.open_source(path);
        if result.is_ok() {
            self.inner.workspace.set_page(PageId::EditorEditor);
        }
        result
    }

    pub(crate) fn close_tab(&mut self, path: &std::path::Path) {
        self.inner.workspace.close_tab(path);
    }

    pub(crate) fn log(&mut self, message: String) {
        self.inner.state.log(message);
    }

    pub(crate) fn select_row(&mut self, row: crate::state::SelectedRow) {
        self.inner.state.selected_row = Some(row);
    }

    /// Pindah ke baris tertentu (0-based) di Editor.
    pub(crate) fn goto_line(&mut self, line: usize) {
        self.inner.state.editor_cursor_line = line;
        self.inner.state.editor_cursor_col = 0;
        self.inner.workspace.set_page(PageId::EditorEditor);
    }

    /// Set posisi kursor editor (0-based).
    pub(crate) fn set_cursor(&mut self, line: usize, col: usize) {
        self.inner.state.editor_cursor_line = line;
        self.inner.state.editor_cursor_col = col;
    }

    /// Akses state mutable untuk halaman workspace (mis. cursor waveform).
    pub(crate) fn state(&self) -> &GuiState {
        &self.inner.state
    }

    pub(crate) fn state_mut(&mut self) -> &mut GuiState {
        &mut self.inner.state
    }

    /// Ekspor laporan simulasi ke `sim_report.txt` di project root (atau cwd).
    pub(crate) fn export_sim_report(&mut self) -> Result<std::path::PathBuf, String> {
        let state = &self.inner.state;
        let mut out = String::new();
        out.push_str("MIVON SIMULATION REPORT\n");
        out.push_str(&format!("project: {}\n", state.project_name));
        out.push_str(&format!("cycles: {}\n", state.cycles));
        out.push_str(&format!("sim_time_ms: {:.3}\n", state.sim_time_ms));
        out.push_str(&format!("signals: {}\n", state.signals.len()));
        out.push_str(&format!("events: {}\n", state.events.len()));
        out.push_str(&format!("assertions: {}\n", state.assertions.len()));
        out.push_str(&format!(
            "coverage_line_percent: {:.1}\n",
            state.coverage.line_percent()
        ));
        out.push_str(&format!("diagnostics: {}\n", state.diagnostics.len()));
        for d in &state.diagnostics {
            out.push_str(&format!(
                "  {:?} {}:{} {}\n",
                d.level, d.file, d.line, d.message
            ));
        }
        let dir = state
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let path = dir.join("sim_report.txt");
        std::fs::write(&path, out)
            .map_err(|e| format!("gagal menulis {}: {}", path.display(), e))?;
        self.inner
            .state
            .log(format!("💾 Laporan simulasi: {}", path.display()));
        Ok(path)
    }

    /// Ekspor laporan sintesis ke `synth_report.txt` di project root (atau cwd).
    pub(crate) fn export_synth_report(&mut self) -> Result<std::path::PathBuf, String> {
        let state = &self.inner.state;
        let mut out = String::new();
        out.push_str("MIVON SYNTHESIS REPORT\n");
        out.push_str(&format!("project: {}\n", state.project_name));
        if let Some(rep) = &state.synth_report {
            out.push_str(&format!(
                "status: {}\n",
                if rep.ok { "ok" } else { "failed" }
            ));
            out.push_str(&rep.syn_check);
            out.push_str(&rep.util);
            out.push_str(&rep.fsm);
            out.push_str(&rep.timing);
            out.push_str(&rep.area);
        } else {
            out.push_str("status: belum ada hasil sintesis\n");
        }
        if let Some(data) = &state.synth_data {
            out.push_str(&format!("cells: {}\n", data.netlist_cells.len()));
            out.push_str(&format!("ffs: {}\n", data.ff_count));
            out.push_str(&format!("fsms: {}\n", data.fsms.len()));
            if let Some(area) = &data.area {
                out.push_str(&format!("area_units_est: {:.2}\n", area.area_units));
            }
            if let Some(timing) = &data.timing {
                out.push_str(&format!("wns_ns_est: {:.2}\n", timing.wns_ns));
                out.push_str(&format!("tns_ns_est: {:.2}\n", timing.tns_ns));
            }
            out.push_str(&format!("warnings: {}\n", data.check_warnings));
            for issue in &data.issues {
                out.push_str(&format!(
                    "  {} [{}] {}: {}\n",
                    issue.code, issue.severity, issue.module, issue.message
                ));
            }
        }
        let dir = state
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let path = dir.join("synth_report.txt");
        std::fs::write(&path, out)
            .map_err(|e| format!("gagal menulis {}: {}", path.display(), e))?;
        self.inner
            .state
            .log(format!("💾 Laporan sintesis: {}", path.display()));
        Ok(path)
    }

    // ── Aksi workspace VM ──

    fn vm_ensure_runtime(&mut self) -> Result<String, String> {
        let Some(sel) = self.inner.state.vm_data.selected.clone() else {
            return Err("Belum ada VM — buat instance di VM Manager".into());
        };
        if self
            .inner
            .state
            .vm_runtime
            .as_ref()
            .map(|rt| rt.machine_name == sel.name)
            .unwrap_or(false)
        {
            return Ok(sel.name);
        }
        let idx = self.inner.state.vm_boot_selected;
        let boot = self
            .inner
            .state
            .vm_data
            .boot_images
            .get(idx)
            .or_else(|| self.inner.state.vm_data.boot_images.first())
            .cloned();
        let boot_path = boot.as_ref().filter(|b| b.valid).map(|b| b.path.clone());
        let rt = crate::derive::vm::VmRuntime::build(
            &sel.dir,
            &sel.name,
            boot_path.as_deref(),
            sel.mode_config,
        )?;
        self.inner.state.vm_runtime = Some(Box::new(rt));
        Ok(sel.name)
    }

    pub(crate) fn vm_select(&mut self, name: String) {
        self.inner.state.vm_selected = Some(name);
        self.inner.state.vm_pending_delete = None;
        self.inner.state.refresh_vm();
    }

    pub(crate) fn vm_new(&mut self) {
        let arch = self
            .inner
            .state
            .vm_data
            .hardware
            .cpu
            .as_ref()
            .map(|c| c.arch.clone())
            .or_else(|| {
                self.inner
                    .state
                    .vm_data
                    .selected
                    .as_ref()
                    .map(|m| m.architecture.clone())
            })
            .filter(|a| a != "—")
            .unwrap_or_else(|| "riscv32".to_string());
        let existing: Vec<String> = self
            .inner
            .state
            .vm_data
            .machines
            .iter()
            .map(|m| m.name.clone())
            .collect();
        let name = crate::derive::vm::next_machine_name(&existing, "vm");
        let ram_base = mivon_vm::config::default_ram_base(Some(&arch));
        match crate::derive::vm::create_machine(
            self.inner.state.project_root.as_deref(),
            &name,
            &arch,
            "generic",
            ram_base,
            128 * 1024,
            64 * 1024,
            "functional",
        ) {
            Ok(()) => {
                self.inner.state.vm_selected = Some(name.clone());
                self.inner
                    .state
                    .log(format!("✅ VM '{}' dibuat ({})", name, arch));
                self.inner.session.record(ArtifactKind::Vm, "vm create");
                self.inner.state.refresh_vm();
            }
            Err(e) => self.inner.state.log(format!("❌ VM create gagal: {}", e)),
        }
    }

    pub(crate) fn vm_clone(&mut self) {
        let Some(src) = self
            .inner
            .state
            .vm_data
            .selected
            .as_ref()
            .map(|m| m.name.clone())
        else {
            self.inner.state.log("❌ Pilih VM dulu untuk clone");
            return;
        };
        let existing: Vec<String> = self
            .inner
            .state
            .vm_data
            .machines
            .iter()
            .map(|m| m.name.clone())
            .collect();
        let dst = crate::derive::vm::next_machine_name(&existing, &src);
        match crate::derive::vm::clone_machine(self.inner.state.project_root.as_deref(), &src, &dst)
        {
            Ok(()) => {
                self.inner.state.vm_selected = Some(dst.clone());
                self.inner
                    .state
                    .log(format!("✅ VM '{}' di-clone → '{}'", src, dst));
                self.inner.state.refresh_vm();
            }
            Err(e) => self.inner.state.log(format!("❌ VM clone gagal: {}", e)),
        }
    }

    pub(crate) fn vm_delete(&mut self, name: &str) {
        match crate::derive::vm::delete_machine(self.inner.state.project_root.as_deref(), name) {
            Ok(()) => {
                if self.inner.state.vm_selected.as_deref() == Some(name) {
                    self.inner.state.vm_selected = None;
                }
                if self
                    .inner
                    .state
                    .vm_runtime
                    .as_ref()
                    .map(|rt| rt.machine_name == name)
                    .unwrap_or(false)
                {
                    self.inner.state.vm_runtime = None;
                }
                self.inner.state.vm_pending_delete = None;
                self.inner.state.log(format!("🗑 VM '{}' dihapus", name));
                self.inner.state.refresh_vm();
            }
            Err(e) => self.inner.state.log(format!("❌ VM delete gagal: {}", e)),
        }
    }

    pub(crate) fn vm_start(&mut self) {
        if let Err(e) = self.vm_ensure_runtime() {
            self.inner.state.log(format!("❌ VM start gagal: {}", e));
            return;
        }
        let breakpoints = self.inner.state.breakpoints.clone();
        let outcome = {
            let Some(rt) = self.inner.state.vm_runtime.as_mut() else {
                return;
            };
            let steps = rt.max_chunk;
            rt.start(&breakpoints, steps).map(|_| {
                (
                    rt.machine_name.clone(),
                    rt.instructions,
                    rt.cycles,
                    rt.pc,
                    rt.state.label(),
                )
            })
        };
        match outcome {
            Ok((name, instr, cycles, pc, state)) => {
                self.inner.state.log(format!(
                    "▶ VM '{}' — {} instr / {} cyc @ 0x{:08x} ({})",
                    name, instr, cycles, pc, state
                ));
                let _ = crate::derive::vm::set_machine_status(
                    self.inner.state.project_root.as_deref(),
                    &name,
                    true,
                );
                self.inner.session.record(ArtifactKind::Vm, "vm start");
            }
            Err(e) => self.inner.state.log(format!("❌ VM start: {}", e)),
        }
        self.inner.state.refresh_vm();
    }

    pub(crate) fn vm_pause(&mut self) {
        let outcome = self.inner.state.vm_runtime.as_mut().map(|rt| {
            rt.pause();
            (rt.machine_name.clone(), rt.pc)
        });
        if let Some((name, pc)) = outcome {
            self.inner
                .state
                .log(format!("⏸ VM '{}' paused @ 0x{:08x}", name, pc));
            let _ = crate::derive::vm::set_machine_status(
                self.inner.state.project_root.as_deref(),
                &name,
                false,
            );
        }
        self.inner.state.refresh_vm();
    }

    pub(crate) fn vm_step(&mut self) {
        if let Err(e) = self.vm_ensure_runtime() {
            self.inner.state.log(format!("❌ VM step gagal: {}", e));
            return;
        }
        let breakpoints = self.inner.state.breakpoints.clone();
        let outcome = {
            let Some(rt) = self.inner.state.vm_runtime.as_mut() else {
                return;
            };
            rt.step(&breakpoints).map(|_| {
                (
                    rt.machine_name.clone(),
                    rt.instructions,
                    rt.pc,
                    rt.state.label(),
                )
            })
        };
        match outcome {
            Ok((name, instr, pc, state)) => {
                self.inner.state.log(format!(
                    "⏭ VM '{}' step → {} instr @ 0x{:08x} ({})",
                    name, instr, pc, state
                ));
                let _ = crate::derive::vm::set_machine_status(
                    self.inner.state.project_root.as_deref(),
                    &name,
                    false,
                );
            }
            Err(e) => self.inner.state.log(format!("❌ VM step: {}", e)),
        }
        self.inner.state.refresh_vm();
    }

    pub(crate) fn vm_reset(&mut self) {
        let outcome = match self.inner.state.vm_runtime.as_mut() {
            Some(rt) => rt.reset().map(|_| (rt.machine_name.clone(), rt.pc)),
            None => Err("VM belum berjalan — Start dulu".to_string()),
        };
        match outcome {
            Ok((name, pc)) => {
                self.inner
                    .state
                    .log(format!("⟲ VM '{}' reset @ 0x{:08x}", name, pc));
                let _ = crate::derive::vm::set_machine_status(
                    self.inner.state.project_root.as_deref(),
                    &name,
                    false,
                );
            }
            Err(e) => self.inner.state.log(format!("❌ VM reset: {}", e)),
        }
        self.inner.state.refresh_vm();
    }

    pub(crate) fn vm_save_snapshot(&mut self) {
        if let Err(e) = self.vm_ensure_runtime() {
            self.inner.state.log(format!("❌ Snapshot gagal: {}", e));
            return;
        }
        let Some(sel) = self.inner.state.vm_data.selected.clone() else {
            self.inner.state.log("❌ Belum ada VM");
            return;
        };
        let snap_res = match self.inner.state.vm_runtime.as_ref() {
            Some(rt) => rt.snapshot(),
            None => Err("VM belum berjalan — Start dulu".to_string()),
        };
        let snap = match snap_res {
            Ok(s) => s,
            Err(e) => {
                self.inner.state.log(format!("❌ Snapshot gagal: {}", e));
                return;
            }
        };
        let cycles = snap.cycles;
        let base_name = format!("snap-{}", cycles);
        let mut name = base_name.clone();
        let mut idx = 2;
        while self
            .inner
            .state
            .vm_data
            .snapshots
            .iter()
            .any(|s| s.name == name)
        {
            name = format!("{}-{}", base_name, idx);
            idx += 1;
        }
        let mode = self
            .inner
            .state
            .vm_runtime
            .as_ref()
            .map(|rt| rt.mode_effective)
            .unwrap_or(sel.mode_effective);
        match crate::derive::vm::save_snapshot(
            &sel.dir,
            &name,
            &snap,
            mode,
            self.inner.session.source_rev,
        ) {
            Ok(path) => {
                self.inner.state.log(format!(
                    "📷 Snapshot '{}' disimpan: {}",
                    name,
                    path.display()
                ));
                self.inner.state.refresh_vm();
            }
            Err(e) => self.inner.state.log(format!("❌ Snapshot gagal: {}", e)),
        }
    }

    pub(crate) fn vm_restore_snapshot(&mut self, file_name: &str) {
        let Some(sel) = self.inner.state.vm_data.selected.clone() else {
            self.inner.state.log("❌ Belum ada VM");
            return;
        };
        let path = sel.dir.join("snapshots").join(file_name);
        let snap = match mivon_vm::snapshot::MachineSnapshot::load_file(&path) {
            Ok(s) => s,
            Err(e) => {
                self.inner.state.log(format!("❌ Restore gagal: {}", e));
                return;
            }
        };
        if let Err(e) = self.vm_ensure_runtime() {
            self.inner.state.log(format!("❌ Restore gagal: {}", e));
            return;
        }
        let outcome = self
            .inner
            .state
            .vm_runtime
            .as_mut()
            .map(|rt| rt.restore(&snap).map(|_| (rt.pc, rt.cycles)));
        match outcome {
            Some(Ok((pc, cycles))) => {
                self.inner.state.log(format!(
                    "♻ Snapshot '{}' dipulihkan — {} cyc @ 0x{:08x}",
                    file_name, cycles, pc
                ));
                let _ = crate::derive::vm::set_machine_status(
                    self.inner.state.project_root.as_deref(),
                    &sel.name,
                    false,
                );
            }
            Some(Err(e)) => self.inner.state.log(format!("❌ Restore gagal: {}", e)),
            None => self
                .inner
                .state
                .log("❌ Restore gagal: runtime tidak tersedia"),
        }
        self.inner.state.refresh_vm();
    }

    pub(crate) fn vm_delete_snapshot(&mut self, file_name: &str) {
        let Some(sel) = self.inner.state.vm_data.selected.clone() else {
            return;
        };
        match crate::derive::vm::delete_snapshot(&sel.dir, file_name) {
            Ok(()) => {
                self.inner.state.vm_pending_snapshot_delete = None;
                self.inner
                    .state
                    .log(format!("🗑 Snapshot '{}' dihapus", file_name));
                self.inner.state.refresh_vm();
            }
            Err(e) => self
                .inner
                .state
                .log(format!("❌ Hapus snapshot gagal: {}", e)),
        }
    }

    pub(crate) fn vm_export_report(&mut self) -> Result<std::path::PathBuf, String> {
        let text = crate::derive::vm::build_report(&self.inner.state);
        let dir = self
            .inner
            .state
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let path = dir.join("vm_report.txt");
        std::fs::write(&path, text)
            .map_err(|e| format!("gagal menulis {}: {}", path.display(), e))?;
        self.inner
            .state
            .log(format!("💾 Laporan VM: {}", path.display()));
        Ok(path)
    }

    pub(crate) fn vm_export_dtb(&mut self) -> Result<std::path::PathBuf, String> {
        let path = crate::derive::vm::export_dtb(&self.inner.state)?;
        self.inner
            .state
            .log(format!("💾 Device tree diekspor: {}", path.display()));
        Ok(path)
    }
}

/// Tulis laporan diagnostik lengkap (project, artifact, diagnostik, log,
/// runtime, sistem, path log) ke `.mivon/diagnostics.txt` (atau direktori
/// konfigurasi bila belum ada project). Mengembalikan path file yang ditulis.
fn export_diagnostics_report(
    state: &GuiState,
    shell: &WorkspaceShell,
    session: &DesignSession,
) -> Result<std::path::PathBuf, String> {
    use std::fmt::Write as _;
    let mut out = String::new();
    out.push_str("MIVON GUI DIAGNOSTICS REPORT\n");
    out.push_str(&format!(
        "project: {} ({})\n",
        state.project_name,
        state
            .project_root
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "—".to_string())
    ));
    out.push_str(&format!(
        "workspace: {} / {:02} {}\n",
        shell.active_workspace.tag(),
        shell.active_page.number(),
        shell.active_page.label()
    ));
    out.push_str(&format!("theme: {}\n", state.theme.label()));
    out.push_str(&format!("source_rev: r{}\n", session.source_rev));
    out.push_str(&format!("build_config: {}\n", session.build_config));
    out.push_str("artifacts:\n");
    for kind in [
        ArtifactKind::Elaborated,
        ArtifactKind::Simulation,
        ArtifactKind::Netlist,
        ArtifactKind::Vm,
    ] {
        let status = match session.revision_of(kind) {
            Some(rev) => format!(
                "r{}{}",
                rev,
                if session.is_stale(kind) {
                    " STALE"
                } else {
                    " fresh"
                }
            ),
            None => "—".to_string(),
        };
        out.push_str(&format!("  {}: {}\n", kind.label(), status));
    }
    let errors = state
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.level,
                crate::state::DiagLevel::Fatal
                    | crate::state::DiagLevel::Bug
                    | crate::state::DiagLevel::Error
            )
        })
        .count();
    let warnings = state
        .diagnostics
        .iter()
        .filter(|d| d.level == crate::state::DiagLevel::Warning)
        .count();
    out.push_str(&format!(
        "diagnostics: {} total ({} error, {} warning)\n",
        state.diagnostics.len(),
        errors,
        warnings
    ));
    out.push_str("\n--- diagnostics (maks 50) ---\n");
    if state.diagnostics.is_empty() {
        out.push_str("(tidak ada)\n");
    }
    for d in state.diagnostics.iter().take(50) {
        let _ = writeln!(out, "[{:?}] {}:{} {}", d.level, d.file, d.line, d.message);
    }
    out.push_str("\n--- recent log (maks 50) ---\n");
    let recent: Vec<&String> = state.debug_events.iter().rev().take(50).collect();
    for line in recent.into_iter().rev() {
        let _ = writeln!(out, "{}", line);
    }
    out.push_str("\n--- runtime ---\n");
    out.push_str(&format!(
        "sim: running={} paused={} max_time={}\n",
        state.is_running, state.is_paused, state.max_time
    ));
    out.push_str(&format!(
        "lsp: connected={} info={}\n",
        state.lsp_connected,
        state.lsp_server_info.as_deref().unwrap_or("—")
    ));
    out.push_str(&format!(
        "vm_selected: {}\n",
        state.vm_selected.as_deref().unwrap_or("—")
    ));
    if let Some(rt) = state.vm_active_runtime() {
        let _ = writeln!(
            out,
            "vm_runtime: state={} pc=0x{:08x} cycles={} instructions={} mode={} (cfg {})",
            rt.state.label(),
            rt.pc,
            rt.cycles,
            rt.instructions,
            rt.mode_effective.label(),
            rt.mode_config.label()
        );
    }
    out.push_str("\n--- system ---\n");
    let _ = writeln!(
        out,
        "os: {} arch: {}\ncpu_cores: {} memory_gb: {:.1}",
        state.tool_environment.system.os,
        std::env::consts::ARCH,
        state.tool_environment.system.cpu_cores,
        state.tool_environment.system.memory_gb
    );
    out.push_str("\n--- log files ---\n");
    let _ = writeln!(out, "gui: {}", crate::diagnostics::gui_log_path().display());
    let _ = writeln!(
        out,
        "crash: {}",
        crate::diagnostics::crash_log_path().display()
    );
    let _ = writeln!(
        out,
        "session: {}",
        crate::diagnostics::session_log_path().display()
    );

    let path = match &state.project_root {
        Some(root) => root.join(".mivon").join("diagnostics.txt"),
        None => crate::diagnostics::config_dir()
            .join("mivon")
            .join("diagnostics.txt"),
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("gagal membuat {}: {}", parent.display(), e))?;
    }
    std::fs::write(&path, out).map_err(|e| format!("gagal menulis {}: {}", path.display(), e))?;
    Ok(path)
}

/// Fingerprint isi file `.sv`/`.svh` pada tree project.
fn source_fingerprint(state: &GuiState) -> String {
    fingerprint_paths(&state.collect_sv_files())
}

/// Sinkronkan `DesignSession` dengan source saat ini. Mengembalikan `true`
/// bila source berubah dan artifact lama baru saja ditandai stale.
fn sync_source_rev(state: &GuiState, session: &mut DesignSession) -> bool {
    session.build_config = format!("max_time={}", state.max_time);
    session.observe_source(source_fingerprint(state))
}

impl Render for MivonApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render(window, cx)
    }
}

/// Terapkan `ThemeVariant` ke token tema global.
fn apply_theme(state: &GuiState) {
    let mode = match state.theme {
        ThemeVariant::Dark => theme::Mode::Dark,
        ThemeVariant::Light => theme::Mode::Light,
        ThemeVariant::HighContrast => theme::Mode::HighContrast,
    };
    theme::set_mode(mode);
}

fn first_source_file(nodes: &[crate::backend::FileNode]) -> Option<std::path::PathBuf> {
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
