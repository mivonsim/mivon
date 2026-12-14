//! Regression Management & Batch Execution — manajemen kumpulan run, konfigurasi,
//! seeds, regression, dan hasil secara terorganisasi.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{GuiState, RegressionJob, RegressionJobStatus, RegressionSuiteType};
use crate::theme;

pub struct RegressionManagementPanel;

impl RegressionManagementPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let result = &state.regression_result;

        if result.jobs.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme::bg())
                .text_color(theme::text_dim())
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .px(px(12.0))
                        .py(px(8.0))
                        .bg(theme::border())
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
                );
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
                    .child("Regression Management & Batch Execution")
                    .child(div().flex_1().child(""))
                    .child(format!(
                        "Total: {} | Pass: {} | Failed: {}",
                        result.total_runs, result.passed, result.failed
                    ))
                    .child(format!(
                        "Incomplete: {} | Crashed: {} | Flaky: {}",
                        result.incomplete, result.crashed, result.flaky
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
                        "Unique Failures: {} | Failure Clusters: {}",
                        result.unique_failures,
                        result.failure_clusters.len()
                    ))
                    .child("Run Queue · Job Priority · Concurrency · Retry Policy"),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_jobs(&result.jobs)),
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
            .children(jobs.iter().map(|job| {
                let status_color = match job.status {
                    RegressionJobStatus::Passed => theme::success(),
                    RegressionJobStatus::Failed => theme::danger(),
                    RegressionJobStatus::Incomplete => theme::warn(),
                    RegressionJobStatus::Crashed => theme::danger_soft(),
                    RegressionJobStatus::Flaky => theme::violet(),
                    RegressionJobStatus::Queued => theme::text_muted(),
                    RegressionJobStatus::Running => theme::accent(),
                };
                div()
                    .flex()
                    .flex_col()
                    .bg(theme::surface())
                    .border_1()
                    .border_color(theme::border_soft())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .px(px(12.0))
                            .py(px(8.0))
                            .bg(theme::card_alt())
                            .border_b_1()
                            .border_color(theme::border_soft())
                            .child(job.id.clone())
                            .child(div().flex_1().child(""))
                            .child(format!("{} · {}", job.suite.label(), job.status.label()))
                            .text_color(status_color),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .px(px(12.0))
                            .py(px(8.0))
                            .child(job.test_name.clone())
                            .child(format!(
                                "Seed: {} · Config: {}",
                                job.seed, job.configuration
                            ))
                            .child(format!(
                                "Runtime: {} ms · RSS: {:.1} MB · Coverage: {:.1}%",
                                job.runtime_ms, job.rss_mb, job.coverage
                            ))
                            .child("")
                            .child("Failures:")
                            .child(div().flex().flex_col().gap(px(2.0)).children(
                                job.failures.iter().map(|f| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .px(px(4.0))
                                        .py(px(2.0))
                                        .bg(theme::bg())
                                        .text_color(theme::text_muted())
                                        .child(format!("• {}", f))
                                }),
                            )),
                    )
            }))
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
