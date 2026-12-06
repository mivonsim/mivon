//! Regression Management & Batch Execution — manajemen kumpulan run, konfigurasi,
//! seeds, regression, dan hasil secara terorganisasi.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{GuiState, RegressionJob, RegressionJobStatus, RegressionResult, RegressionSuiteType};

pub struct RegressionManagementPanel;

impl RegressionManagementPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let result = &state.regression_result;

        if result.jobs.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(0x0f0f0f))
                .text_color(rgb(0x888888))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .px(px(12.0))
                        .py(px(8.0))
                        .bg(rgb(0x262626))
                        .child("Regression Management & Batch Execution")
                        .child(div().flex_1().child(""))
                        .child("0 jobs")
                )
                .child(
                    div()
                        .flex_1()
                        .px(px(16.0))
                        .py(px(12.0))
                        .child("Belum ada regression job. Tambahkan run queue, konfigurasi, seeds untuk memulai regression testing.")
                        .child("")
                        .child("Suites: Smoke · Functional · Stress · Randomized · Performance")
                )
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
                    .child("Regression Management & Batch Execution")
                    .child(div().flex_1().child(""))
                    .child(format!("Total: {} | Pass: {} | Failed: {}", result.total_runs, result.passed, result.failed))
                    .child(format!("Incomplete: {} | Crashed: {} | Flaky: {}", result.incomplete, result.crashed, result.flaky))
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x94a3b8))
                    .child(format!("Unique Failures: {} | Failure Clusters: {}", result.unique_failures, result.failure_clusters.len()))
                    .child("Run Queue · Job Priority · Concurrency · Retry Policy")
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_jobs(&result.jobs))
            )
    }

    fn render_jobs(jobs: &[RegressionJob]) -> impl IntoElement {
        if jobs.is_empty() {
            return div().child("Tidak ada regression job");
        }

        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(
                jobs.iter().map(|job| {
                    let status_color = match job.status {
                        RegressionJobStatus::Passed => rgb(0x4ade80),
                        RegressionJobStatus::Failed => rgb(0xef4444),
                        RegressionJobStatus::Incomplete => rgb(0xf59e0b),
                        RegressionJobStatus::Crashed => rgb(0x7f1d1d),
                        RegressionJobStatus::Flaky => rgb(0x8b5cf6),
                        RegressionJobStatus::Queued => rgb(0x94a3b8),
                        RegressionJobStatus::Running => rgb(0x0ea5e9),
                    };
                    div()
                        .flex()
                        .flex_col()
                        .bg(rgb(0x171717))
                        .border_1()
                        .border_color(rgb(0x3a3a3a))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .px(px(12.0))
                                .py(px(8.0))
                                .bg(rgb(0x1a1a1a))
                                .border_b_1()
                                .border_color(rgb(0x3a3a3a))
                                .child(job.id.clone())
                                .child(div().flex_1().child(""))
                                .child(format!("{} · {}", job.suite.label(), job.status.label()))
                                .text_color(status_color)
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .px(px(12.0))
                                .py(px(8.0))
                                .child(job.test_name.clone())
                                .child(format!("Seed: {} · Config: {}", job.seed, job.configuration))
                                .child(format!("Runtime: {} ms · RSS: {:.1} MB · Coverage: {:.1}%", job.runtime_ms, job.rss_mb, job.coverage))
                                .child("")
                                .child("Failures:")
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .children(
                                            job.failures.iter().map(|f| {
                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .px(px(4.0))
                                                    .py(px(2.0))
                                                    .bg(rgb(0x0f0f0f))
                                                    .text_color(rgb(0x94a3b8))
                                                    .child(format!("• {}", f))
                                            })
                                        )
                                )
                        )
                })
            )
    }
}

impl RegressionSuiteType {
    fn label(&self) -> &'static str {
        match self {
            RegressionSuiteType::Smoke => "Smoke",
            RegressionSuiteType::Functional => "Functional",
            RegressionSuiteType::Stress => "Stress",
            RegressionSuiteType::Randomized => "Randomized",
            RegressionSuiteType::Performance => "Performance",
        }
    }
}

impl RegressionJobStatus {
    fn label(&self) -> &'static str {
        match self {
            RegressionJobStatus::Queued => "Queued",
            RegressionJobStatus::Running => "Running",
            RegressionJobStatus::Passed => "Passed",
            RegressionJobStatus::Failed => "Failed",
            RegressionJobStatus::Incomplete => "Incomplete",
            RegressionJobStatus::Crashed => "Crashed",
            RegressionJobStatus::Flaky => "Flaky",
        }
    }
}
