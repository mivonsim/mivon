//! Failure Investigation Center — pusat investigasi kegagalan dari berbagai
//! subsystem dengan klasifikasi failure dan konteks investigasi lengkap.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{FailureCategory, FailureInfo, FailureSeverity, GuiState};

pub struct FailureInvestigationPanel;

impl FailureInvestigationPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let failures = &state.failures;

        if failures.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(0x0f0f0f))
                .text_color(rgb(0x888888))
                .child("Failure Investigation Center")
                .child("Tidak ada failure yang tercatat");
        }

        let critical_count = failures.iter().filter(|f| matches!(f.severity, FailureSeverity::Critical)).count();
        let major_count = failures.iter().filter(|f| matches!(f.severity, FailureSeverity::Major)).count();
        let minor_count = failures.iter().filter(|f| matches!(f.severity, FailureSeverity::Minor)).count();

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
                    .child("Failure Investigation Center")
                    .child(
                        div()
                            .flex_1()
                            .child(format!("Failures: {}", failures.len())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x94a3b8))
                    .child(format!("Critical: {}", critical_count))
                    .child(format!("Major: {}", major_count))
                    .child(format!("Minor: {}", minor_count))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_failure_table(failures)),
            )
    }

    fn render_failure_table(failures: &[FailureInfo]) -> impl IntoElement {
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
                    .child("ID")
                    .child("Category")
                    .child("Severity")
                    .child("Module")
                    .child("Instance")
                    .child("Status")
                    .child("Time")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        failures.iter().map(|f| {
                            let severity_color = match f.severity {
                                FailureSeverity::Critical => rgb(0xef4444),
                                FailureSeverity::Major => rgb(0xf59e0b),
                                FailureSeverity::Minor => rgb(0xeab308),
                                FailureSeverity::Info => rgb(0x0ea5e9),
                            };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(f.id.clone())
                                .child(Self::cat_label(f.category))
                                .child(Self::severity_str(f.severity))
                                .text_color(severity_color)
                                .child(f.module.clone())
                                .child(f.instance.clone())
                                .child(f.status.clone())
                                .child(format!("{} ns", f.sim_time))
                        })
                    ),
            )
    }

    fn cat_label(cat: FailureCategory) -> &'static str {
        match cat {
            FailureCategory::AssertionFailure => "Assertion",
            FailureCategory::FunctionalFailure => "Functional",
            FailureCategory::UnknownPropagation => "Unknown Prop",
            FailureCategory::HighImpedance => "High-Z",
            FailureCategory::Deadlock => "Deadlock",
            FailureCategory::Livelock => "Livelock",
            FailureCategory::TimingAnomaly => "Timing",
            FailureCategory::ProtocolViolation => "Protocol",
            FailureCategory::StateAnomaly => "State",
            FailureCategory::MemoryAnomaly => "Memory",
            FailureCategory::SchedulerAnomaly => "Scheduler",
            FailureCategory::SimulationCrash => "Crash",
            FailureCategory::PerformanceRegression => "Perf Regression",
            FailureCategory::StructuralAnomaly => "Structural",
        }
    }

    fn severity_str(severity: FailureSeverity) -> &'static str {
        match severity {
            FailureSeverity::Critical => "Critical",
            FailureSeverity::Major => "Major",
            FailureSeverity::Minor => "Minor",
            FailureSeverity::Info => "Info",
        }
    }
}
