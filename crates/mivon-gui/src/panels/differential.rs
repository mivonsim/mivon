//! Differential Analysis — bandingkan Run A (baseline) vs Run B (candidate).
//! Mendeteksi regresi, improvement, behavioral change, dan unchanged.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{GuiState, RegressionType, SignalDiff};
use crate::theme;
use crate::ui::table;

pub struct DifferentialPanel;

impl DifferentialPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let comparison = &state.comparison_result;

        if comparison.signal_diffs.is_empty() && comparison.timing_deltas.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme::bg())
                .text_color(theme::text_dim())
                .child("Differential Analysis")
                .child("Tidak ada perbandingan run — jalankan dua simulasi dan bandingkan");
        }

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
                    .child("Differential Analysis")
                    .child(div().flex_1().child(""))
                    .child(format!(
                        "Run A: {} | Run B: {}",
                        comparison.run_a_name, comparison.run_b_name
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(theme::surface())
                    .text_color(theme::text_muted())
                    .child(format!(
                        "Regression: {}  ·  Improvement: {}  ·  Behavioral Change: {}  ·  Unchanged: {}  ·  Coverage Delta: {:.1}%",
                        comparison.regression_count,
                        comparison.improvement_count,
                        comparison.behavioral_change_count,
                        comparison.unchanged_count,
                        comparison.coverage_delta
                    )),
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
                    .bg(theme::border())
                    .text_color(theme::text_muted())
                    .child(format!(
                        "Timing Deltas: {} | Assertion Diffs: {}",
                        comparison.timing_deltas.len(),
                        comparison.assertion_diffs.len()
                    )),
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
                table::header_row()
                    .child("Signal")
                    .child("Value A")
                    .child("Value B")
                    .child("Changed")
                    .child("Type"),
            )
            .child(div().flex().flex_col().children(diffs.iter().map(|diff| {
                let color = match diff.regression_type {
                    RegressionType::Regression => theme::danger(),
                    RegressionType::NewFailure => theme::warn(),
                    RegressionType::Improvement => theme::success(),
                    RegressionType::BehavioralChange => theme::accent(),
                    RegressionType::Unchanged => theme::text_muted(),
                };
                table::body_row()
                    .child(diff.name.clone())
                    .child(diff.value_a.clone())
                    .child(diff.value_b.clone())
                    .child(if diff.changed { "Yes" } else { "No" })
                    .child(Self::reg_label(diff.regression_type))
                    .text_color(color)
            })))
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
