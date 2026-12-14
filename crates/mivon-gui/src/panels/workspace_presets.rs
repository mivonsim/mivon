//! Workspace Presets — preset workspace configurations untuk berbagai jenis
//! pekerjaan engineer: Waveform, Debug, Performance, Verification, Comparison,
//! dan Review.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{GuiState, WorkspacePreset};
use crate::theme;

pub struct WorkspacePresetsPanel;

impl WorkspacePresetsPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let current_preset = state.workspace_preset;

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg())
            .text_color(theme::text())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(theme::border())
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
            theme::border_soft()
        } else {
            theme::surface()
        };
        let border_color = if is_active {
            theme::accent()
        } else {
            theme::border_soft()
        };
        let text_color = if is_active {
            theme::accent()
        } else {
            theme::text()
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
                    .bg(theme::card_alt())
                    .border_b_1()
                    .border_color(theme::border_soft())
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
