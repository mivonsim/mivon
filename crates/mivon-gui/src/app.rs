//! `MivonApp` — root view dan window utama gpui.
//!
//! Memproses GuiEvent dari worker thread dan me-render panel yang sesuai.

use gpui::prelude::*;
use gpui::{Context, Render, Window, div, px, rgb, actions};

use super::state::{BottomTab, GuiState};
use super::workspace::WorkspaceShell;
use super::panels::{StatusbarPanel, OverviewPanel, CommandPalette};

actions!(MivonApp, [CompileAction, RunAction, PauseAction, StopAction, RestartAction]);

/// Root application entity.
pub struct MivonApp {
    state: GuiState,
    workspace: WorkspaceShell,
    command_palette: CommandPalette,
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
        if !targets.is_empty() {
            let dir = &targets[0];
            let project_root = if dir.is_dir() {
                Some(dir.clone())
            } else {
                dir.parent().map(|p| p.to_path_buf())
            };
            let files = super::backend::scan_tree(
                project_root
                    .as_deref()
                    .unwrap_or(std::path::Path::new("")),
            );
            if let Some(root) = project_root {
                state.project_name = root
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Project".to_string());
                state.project_root = Some(root);
                state.files = files;
            }
            if let Some(mt) = max_time {
                state.max_time = mt;
            }
            if let Some(t) = top {
                state.log(format!("Top module: {}", t));
            }
        }
        Self {
            state,
            workspace: WorkspaceShell::new(),
            command_palette: CommandPalette::new(),
        }
    }

    /// Poll event dari worker thread dan update state.
    fn poll_events(&mut self) {
        use std::sync::mpsc::TryRecvError;
        loop {
            match self.state.rx.try_recv() {
                Ok(event) => self.handle_event(event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn handle_event(&mut self, event: super::state::GuiEvent) {
        use super::state::GuiEvent;
        match event {
            GuiEvent::CompileDone(result) => match result {
                Ok((info, design)) => {
                    self.state.design = Some(design);
                    self.state.compile_info = Some(info);
                    self.state.log("✅ Compile selesai");
                }
                Err(diags) => {
                    self.state.diagnostics.extend(diags);
                    self.state.log("❌ Compile gagal");
                }
            }
            GuiEvent::SimDone(result) => {
                self.state.is_running = false;
                self.state.is_paused = false;
                match result {
                    Ok(info) => {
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
                        self.state.log(format!("✅ Formal selesai — {}/{} lulus", passed, total));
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

    pub fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Poll event dari worker
        self.poll_events();

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x171717))
            .child(self.render_header())
            .child(self.render_overview())
            .child(self.render_body(window, cx))
            .child(self.render_statusbar())
            .child(self.command_palette.render(&self.state))
    }

    fn render_header(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .px(px(12.0))
            .py(px(8.0))
            .bg(rgb(0x0f0f0f))
            .text_color(rgb(0xffffff))
            .child("MIVON")
            .child("Hardware Investigation Workbench")
            .child(
                div()
                    .flex_1()
                    .child(format!(
                        "Project: {}",
                        if self.state.project_name.is_empty() {
                            "-"
                        } else {
                            &self.state.project_name
                        }
                    ))
                    .text_color(rgb(0x94a3b8)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(4.0))
                    .child("🔍 Search everything...")
                    .child(div().flex_1().child(self.state.global_search_query.clone()))
                    .child(format!("{} results", self.state.global_search_results.len()))
            )
    }

    fn render_overview(&self) -> impl IntoElement {
        OverviewPanel::render(&self.state)
    }

    fn render_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(nav_btn("Overview"))
                    .child(nav_btn("Design Explorer"))
                    .child(nav_btn("Simulation"))
                    .child(nav_btn("Waveform"))
                    .child(nav_btn("Debug & Inv."))
                    .child(nav_btn("Differential"))
                    .child(nav_btn("Verification"))
                    .child(nav_btn("Coverage"))
                    .child(nav_btn("Trace"))
                    .child(nav_btn("Reports"))
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .size_full()
                    .bg(rgb(0x171717))
                    .child(self.workspace.render(window, cx, &mut self.state)),
            )
    }

    fn render_statusbar(&self) -> impl IntoElement {
        StatusbarPanel::render(&self.state)
    }

    pub fn set_bottom_tab(&mut self, tab: BottomTab) {
        self.workspace.set_bottom_tab(tab);
    }
}

impl Render for MivonApp {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.render(window, cx)
    }
}

/// Tombol navigasi (statis, tanpa aksi klik untuk sekarang).
fn nav_btn(label: &'static str) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .px(px(12.0))
        .py(px(8.0))
        .bg(rgb(0x262626))
        .text_color(rgb(0xa0a0a0))
        .child(label)
}
