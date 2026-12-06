//! Coverage & Metrics — coverage breakdown, bin detail, dan statistik.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{CoverageBin, CoverageInfo, GuiState};

pub struct CoveragePanel;

impl CoveragePanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let cov = &state.coverage;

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
                    .child("Coverage & Metrics")
                    .child(div().flex_1().child(""))
                    .child(format!("Line: {:.1}%", cov.line_percent()))
                    .child(format!("Branch: {:.1}%", cov.branch_percent))
                    .child(format!("Toggle: {:.1}%", cov.toggle_percent()))
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x94a3b8))
                    .child(format!("Line items: {} / {}", cov.line_hits, cov.line_items))
                    .child(format!("Toggle signals: {}", cov.toggle_signals))
                    .child(format!("Branch: {} / {}", cov.branch_covered, cov.branch_total))
                    .child(format!("FSM states: {} / {}", cov.fsm_states, cov.fsm_signals))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_bins(&state.coverage_bins)),
            )
    }

    fn render_bins(bins: &[CoverageBin]) -> impl IntoElement {
        if bins.is_empty() {
            return div()
                .child("Tidak ada coverage bin — jalankan simulasi dulu (F5)");
        }

        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(4.0))
                    .py(px(2.0))
                    .bg(rgb(0x1a1a1a))
                    .text_color(rgb(0x666666))
                    .child("Bin Name")
                    .child("Type")
                    .child("Covered")
                    .child("Total")
                    .child("Hit Count")
                    .child("Status")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        bins.iter().map(|bin| {
                            let color = if bin.is_covered {
                                rgb(0x4ade80)
                            } else {
                                rgb(0xef4444)
                            };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(bin.name.clone())
                                .child(bin.cover_type.clone())
                                .child(format!("{}", bin.covered))
                                .child(format!("{}", bin.total))
                                .child(format!("{}", bin.hit_count))
                                .child(if bin.is_covered { "Covered" } else { "Uncovered" })
                                .text_color(color)
                        })
                    ),
            )
    }
}

impl CoverageInfo {
    pub fn line_percent(&self) -> f64 {
        if self.line_items == 0 {
            0.0
        } else {
            self.line_hits as f64 / self.line_items as f64 * 100.0
        }
    }

    pub fn toggle_percent(&self) -> f64 {
        if self.toggle_signals == 0 {
            0.0
        } else {
            self.toggle_transitions as f64 / self.toggle_signals as f64 * 100.0
        }
    }
}
