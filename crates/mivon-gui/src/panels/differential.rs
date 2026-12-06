//! Differential Analysis — bandingkan Run A (baseline) vs Run B (candidate).
//! Mendeteksi regresi, improvement, behavioral change, dan unchanged.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{ComparisonResult, GuiState, RegressionType, SignalDiff};

pub struct DifferentialPanel;

impl DifferentialPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let comparison = &state.comparison_result;

        if comparison.signal_diffs.is_empty() && comparison.timing_deltas.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(0x0f0f0f))
                .text_color(rgb(0x888888))
                .child("Differential Analysis")
                .child("Tidak ada perbandingan run — jalankan dua simulasi dan bandingkan");
        }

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
                    .child("Differential Analysis")
                    .child(div().flex_1().child(""))
                    .child(format!(
                        "Run A: {} | Run B: {}",
                        comparison.run_a_name, comparison.run_b_name
                    ))
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x94a3b8))
                    .child(format!("Regression: {}", comparison.regression_count))
                    .child(format!("Improvement: {}", comparison.improvement_count))
                    .child(format!("Behavioral Change: {}", comparison.behavioral_change_count))
                    .child(format!("Unchanged: {}", comparison.unchanged_count))
                    .child(format!("Coverage Delta: {:.1}%", comparison.coverage_delta))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_signal_diffs(&comparison.signal_diffs)),
            )
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .text_color(rgb(0x94a3b8))
                    .child(format!(
                        "Timing Deltas: {} | Assertion Diffs: {}",
                        comparison.timing_deltas.len(),
                        comparison.assertion_diffs.len()
                    ))
            )
    }

    fn render_signal_diffs(diffs: &[SignalDiff]) -> impl IntoElement {
        if diffs.is_empty() {
            return div().child("Tidak ada perbedaan sinyal");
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
                    .child("Signal")
                    .child("Value A")
                    .child("Value B")
                    .child("Changed")
                    .child("Type")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        diffs.iter().map(|diff| {
                            let color = match diff.regression_type {
                                RegressionType::Regression => rgb(0xef4444),
                                RegressionType::NewFailure => rgb(0xf59e0b),
                                RegressionType::Improvement => rgb(0x4ade80),
                                RegressionType::BehavioralChange => rgb(0x0ea5e9),
                                RegressionType::Unchanged => rgb(0x94a3b8),
                            };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(diff.name.clone())
                                .child(diff.value_a.clone())
                                .child(diff.value_b.clone())
                                .child(if diff.changed { "Yes" } else { "No" })
                                .child(Self::reg_label(diff.regression_type))
                                .text_color(color)
                        })
                    ),
            )
    }

    fn reg_label(reg_type: RegressionType) -> &'static str {
        match reg_type {
            RegressionType::Regression => "Regression",
            RegressionType::NewFailure => "New Failure",
            RegressionType::Improvement => "Improvement",
            RegressionType::BehavioralChange => "Behavioral Change",
            RegressionType::Unchanged => "Unchanged",
        }
    }
}
