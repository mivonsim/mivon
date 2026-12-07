//! `MivonApp` — root view dan window utama gpui.
//!
//! Memproses GuiEvent dari worker thread dan me-render panel yang sesuai.

use gpui::prelude::*;
use gpui::{actions, div, px, rgb, Context, Render, Window};

use super::panels::{CommandPalette, StatusbarPanel};
use super::state::{BottomTab, GuiEvent, GuiState, MainTab};
use super::workspace::WorkspaceShell;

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
            },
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
                if this.update(cx, |_, cx| cx.notify()).is_err() {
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
            .bg(rgb(0x171717))
            .child(self.render_header(cx))
            .child(self.render_body(window, cx))
            .child(self.render_statusbar())
            .child(self.command_palette.render(&self.state))
    }

    fn render_header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(8.0))
            .bg(rgb(0x111827))
            .text_color(rgb(0xffffff))
            .child(div().px(px(8.0)).py(px(4.0)).bg(rgb(0x312e81)).child("⬡"))
            .child(div().mr(px(12.0)).child("Mivon"))
            .child(event_button("Open CWD", GuiEvent::OpenProjectRequested, cx))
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
            )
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
                    .text_color(if self.state.design.is_some() {
                        rgb(0x4ade80)
                    } else {
                        rgb(0x94a3b8)
                    })
                    .child(if self.state.design.is_some() {
                        "● RTL ready"
                    } else {
                        "○ No design"
                    }),
            )
            .child(event_button("Compile · F7", GuiEvent::CompileRequested, cx))
            .child(event_button("Run · F5", GuiEvent::RunRequested, cx))
            .child(event_button("Pause · F8", GuiEvent::PauseRequested, cx))
            .child(event_button("Stop · F9", GuiEvent::StopRequested, cx))
            .child(event_button(
                "Restart · F10",
                GuiEvent::RestartRequested,
                cx,
            ))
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
            .bg(rgb(0x0b1020))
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
        .px(px(10.0))
        .py(px(7.0))
        .bg(if selected {
            rgb(0x1e293b)
        } else {
            rgb(0x111827)
        })
        .text_color(if selected {
            rgb(0x60a5fa)
        } else {
            rgb(0xcbd5e1)
        })
        .child(label)
}

fn event_button(label: &'static str, event: GuiEvent, cx: &mut Context<MivonApp>) -> gpui::Div {
    div()
        .px(px(8.0))
        .py(px(5.0))
        .bg(rgb(0x1e293b))
        .text_color(rgb(0xe2e8f0))
        .child(label)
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
