//! Workspace Presets — preset workspace configurations untuk berbagai jenis
//! pekerjaan engineer: Waveform, Debug, Performance, Verification, Comparison,
//! dan Review.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{GuiState, WorkspacePreset};

pub struct WorkspacePresetsPanel;

impl WorkspacePresetsPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let current_preset = state.workspace_preset;

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x0f0f0f))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .child("Workspace Presets")
                    .child(div().flex_1().child(""))
                    .child(format!("Current: {:?}", current_preset)),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Pilih preset workspace berdasarkan jenis pekerjaan:")
                    .child("")
                    .child(Self::render_preset_card(
                        "Waveform Workspace",
                        "Signal list, waveform, cursors, event navigation, timing measurement",
                        WorkspacePreset::Waveform,
                        current_preset == WorkspacePreset::Waveform,
                    ))
                    .child(Self::render_preset_card(
                        "Debug Workspace",
                        "Hierarchy, findings, event trace, signal inspector, dependency graph",
                        WorkspacePreset::Debug,
                        current_preset == WorkspacePreset::Debug,
                    ))
                    .child(Self::render_preset_card(
                        "Performance Workspace",
                        "CPU, scheduler, memory, runtime, hotspots, execution bottlenecks",
                        WorkspacePreset::Performance,
                        current_preset == WorkspacePreset::Performance,
                    ))
                    .child(Self::render_preset_card(
                        "Verification Workspace",
                        "Test results, assertions, coverage, regression status",
                        WorkspacePreset::Verification,
                        current_preset == WorkspacePreset::Verification,
                    ))
                    .child(Self::render_preset_card(
                        "Comparison Workspace",
                        "Run A vs B, timing delta, signal changes, regression detection",
                        WorkspacePreset::Comparison,
                        current_preset == WorkspacePreset::Comparison,
                    ))
                    .child(Self::render_preset_card(
                        "Review Workspace",
                        "Finding, evidence, report, annotations, engineering review",
                        WorkspacePreset::Review,
                        current_preset == WorkspacePreset::Review,
                    )),
            )
    }

    fn render_preset_card(
        title: &str,
        description: &str,
        _preset: WorkspacePreset,
        is_active: bool,
    ) -> impl IntoElement {
        let bg_color = if is_active {
            rgb(0x3a3a3a)
        } else {
            rgb(0x171717)
        };
        let border_color = if is_active {
            rgb(0x0ea5e9)
        } else {
            rgb(0x3a3a3a)
        };
        let text_color = if is_active {
            rgb(0x0ea5e9)
        } else {
            rgb(0xe0e0e0)
        };

        div()
            .flex()
            .flex_col()
            .bg(bg_color)
            .border_1()
            .border_color(border_color)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x1a1a1a))
                    .border_b_1()
                    .border_color(rgb(0x3a3a3a))
                    .child(title.to_string())
                    .child(div().flex_1().child(""))
                    .child(if is_active { "Active" } else { "Select" })
                    .text_color(text_color),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(description.to_string()),
            )
    }
}
