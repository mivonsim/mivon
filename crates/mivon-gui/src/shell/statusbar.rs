//! Status bar global — bahasa/encoding/kursor, build state, artifact
//! revision, memori (RSS), task berjalan, indikator LSP.

use gpui::prelude::*;
use gpui::{div, px, Div};

use crate::app::navigation::WorkspaceId;
use crate::app::session::{ArtifactKind, DesignSession};
use crate::app::workspace::WorkspaceShell;
use crate::state::GuiState;
use crate::theme;

pub fn render(state: &GuiState, shell: &WorkspaceShell, session: &DesignSession) -> Div {
    let build_state = if state.is_paused {
        "sim paused"
    } else if state.is_running {
        "simulating"
    } else if state.design.is_some() {
        "idle"
    } else {
        "no design"
    };

    let source_label = shell
        .active_source
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "no file".to_string());

    let rss = process_rss_mb();
    let running_tasks = usize::from(state.is_running);

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .h(px(26.0))
        .flex_shrink_0()
        .px(px(theme::SP3))
        .bg(theme::surface())
        .border_t_1()
        .border_color(theme::border())
        .text_color(theme::text_muted())
        .text_size(px(theme::FONT_XS))
        .child(
            div()
                .flex_shrink_0()
                .child("SystemVerilog · UTF-8"),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(format!(
                    "Ln {} · Col {}",
                    state.editor_cursor_line + 1,
                    state.editor_cursor_col + 1
                )),
        )
        .child(div().flex_1().min_w(px(0.0)).child(source_label))
        .child(
            div()
                .flex_shrink_0()
                .child(format!("Build {}", build_state)),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(format!(
                    "elab {} · sim {} · net {} · vm {}",
                    rev_label(session, ArtifactKind::Elaborated),
                    rev_label(session, ArtifactKind::Simulation),
                    rev_label(session, ArtifactKind::Netlist),
                    rev_label(session, ArtifactKind::Vm),
                )),
        )
        .child(synth_segment(state, shell))
        .child(vm_segment(state, shell))
        .child(
            div()
                .flex_shrink_0()
                .child(format!("RSS {}", rss)),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(format!("tasks {}", running_tasks)),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(format!("LSP {}", if state.lsp_connected { "●" } else { "○" })),
        )
}

/// Segmen status khusus workspace SYNTHESIS: sel + area EST.
fn synth_segment(state: &GuiState, shell: &WorkspaceShell) -> Div {
    if shell.active_workspace != WorkspaceId::Synthesis {
        return div();
    }
    let text = match &state.synth_data {
        Some(data) => {
            let area = data
                .area
                .as_ref()
                .map(|a| format!("{:.2} u (EST)", a.area_units))
                .unwrap_or_else(|| "—".to_string());
            format!("synth cells {} · area {}", data.netlist_cells.len(), area)
        }
        None => "synth idle".to_string(),
    };
    div().flex_shrink_0().child(text)
}

/// Segmen status khusus workspace VM: machine, state, mode/akurasi, cycles.
fn vm_segment(state: &GuiState, shell: &WorkspaceShell) -> Div {
    if shell.active_workspace != WorkspaceId::Vm {
        return div();
    }
    let text = match &state.vm_data.selected {
        Some(m) => {
            let runtime = state.vm_active_runtime();
            let state_label = runtime
                .map(|rt| rt.state.label())
                .unwrap_or("Stopped");
            let cycles = runtime
                .map(|rt| format!("{} cyc", rt.cycles))
                .unwrap_or_else(|| "—".to_string());
            format!(
                "vm {} · {} · {} (cfg {}) · {}",
                m.name, state_label, m.mode_effective.label(), m.mode_config.label(), cycles
            )
        }
        None => "vm none".to_string(),
    };
    div().flex_shrink_0().child(text)
}

fn rev_label(session: &DesignSession, kind: ArtifactKind) -> String {
    match session.revision_of(kind) {
        Some(rev) if session.is_stale(kind) => format!("r{}!", rev),
        Some(rev) => format!("r{}", rev),
        None => "—".to_string(),
    }
}

/// RSS proses saat ini (MB) dari `/proc/self/status`; `—` bila tidak tersedia.
fn process_rss_mb() -> String {
    let Ok(text) = std::fs::read_to_string("/proc/self/status") else {
        return "—".to_string();
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            if let Some(kb) = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
            {
                return format!("{:.0}MB", kb / 1024.0);
            }
        }
    }
    "—".to_string()
}
