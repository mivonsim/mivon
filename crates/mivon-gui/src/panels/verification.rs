//! Verification Center — assertion, checker, test result, coverage,
//! dan verification matrix per subsystem.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{GuiState, TestResult, VerificationMatrixRow, VerificationStatus};

pub struct VerificationPanel;

impl VerificationPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let pass: u64 = state.assertions.iter().map(|a| a.pass).sum();
        let fail: u64 = state.assertions.iter().map(|a| a.fail).sum();
        let total_tests = state.test_runs.len() as u64;
        let passed_tests = state.test_runs.iter().filter(|t| matches!(t.result, TestResult::Pass)).count() as u64;
        let _failed_tests = state.test_runs.iter().filter(|t| matches!(t.result, TestResult::Fail)).count() as u64;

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
                    .child("Verification Center")
                    .child(div().flex_1().child(""))
                    .child(format!("Tests: {} / {}", passed_tests, total_tests))
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x94a3b8))
                    .child(format!("Assertions: {pass} pass, {fail} fail"))
                    .child(format!("Checker Results: {}", state.checker_results.len()))
                    .child(format!("Test Runs: {}", total_tests))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_matrix(&state.verification_matrix)),
            )
    }

    fn render_matrix(matrix: &[VerificationMatrixRow]) -> impl IntoElement {
        if matrix.is_empty() {
            return div()
                .child("Tidak ada data verifikasi — jalankan simulasi dulu (F5)");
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
                    .child("Subsystem")
                    .child("Tests")
                    .child("Pass")
                    .child("Fail")
                    .child("Coverage")
                    .child("Status")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        matrix.iter().map(|row| {
                            let status_color = match row.status {
                                VerificationStatus::Pass => rgb(0x4ade80),
                                VerificationStatus::Fail => rgb(0xef4444),
                            };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(row.subsystem.clone())
                                .child(format!("{}", row.tests))
                                .child(format!("{}", row.pass))
                                .child(format!("{}", row.fail))
                                .child(format!("{:.1}%", row.coverage))
                                .child(if matches!(row.status, VerificationStatus::Pass) { "Pass" } else { "Fail" })
                                .text_color(status_color)
                        })
                    ),
            )
    }
}
