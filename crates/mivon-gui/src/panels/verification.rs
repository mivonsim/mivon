//! Verification Center — assertion, checker, test result, coverage,
//! dan verification matrix per subsystem.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{GuiState, TestResult, VerificationMatrixRow, VerificationStatus};
use crate::theme;
use crate::ui::table;

pub struct VerificationPanel;

impl VerificationPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let pass: u64 = state.assertions.iter().map(|a| a.pass).sum();
        let fail: u64 = state.assertions.iter().map(|a| a.fail).sum();
        let total_tests = state.test_runs.len() as u64;
        let passed_tests = state
            .test_runs
            .iter()
            .filter(|t| matches!(t.result, TestResult::Pass))
            .count() as u64;
        let _failed_tests = state
            .test_runs
            .iter()
            .filter(|t| matches!(t.result, TestResult::Fail))
            .count() as u64;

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
                    .child("Verification Center")
                    .child(div().flex_1().child(""))
                    .child(format!("Tests: {} / {}", passed_tests, total_tests)),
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
                        "Assertions: {pass} pass, {fail} fail  ·  Checker Results: {}  ·  Test Runs: {}",
                        state.checker_results.len(),
                        total_tests
                    )),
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
            return div().child("Tidak ada data verifikasi — jalankan simulasi dulu (F5)");
        }

        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child("Subsystem")
                    .child("Tests")
                    .child("Pass")
                    .child("Fail")
                    .child("Coverage")
                    .child("Status"),
            )
            .child(div().flex().flex_col().children(matrix.iter().map(|row| {
                let status_color = match row.status {
                    VerificationStatus::Pass => theme::success(),
                    VerificationStatus::Fail => theme::danger(),
                };
                table::body_row()
                    .child(row.subsystem.clone())
                    .child(format!("{}", row.tests))
                    .child(format!("{}", row.pass))
                    .child(format!("{}", row.fail))
                    .child(format!("{:.1}%", row.coverage))
                    .child(if matches!(row.status, VerificationStatus::Pass) {
                        "Pass"
                    } else {
                        "Fail"
                    })
                    .text_color(status_color)
            })))
    }
}
