//! Failure Investigation Center — pusat investigasi kegagalan dari berbagai
//! subsystem dengan klasifikasi failure dan konteks investigasi lengkap.

use gpui::prelude::*;
use gpui::{div, px, Context, IntoElement};

use crate::app::MivonApp;
use crate::state::{FailureCategory, FailureInfo, FailureSeverity, GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

pub struct FailureInvestigationPanel;

impl FailureInvestigationPanel {
    pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> impl IntoElement {
        let failures = &state.failures;
        let selected_label = match &state.selected_row {
            Some(SelectedRow::Failure(id)) => id.clone(),
            _ => "—".to_string(),
        };

        if failures.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme::bg())
                .text_color(theme::text_dim())
                .child("Failure Investigation Center")
                .child("Tidak ada failure yang tercatat");
        }

        let critical_count = failures
            .iter()
            .filter(|f| matches!(f.severity, FailureSeverity::Critical))
            .count();
        let major_count = failures
            .iter()
            .filter(|f| matches!(f.severity, FailureSeverity::Major))
            .count();
        let minor_count = failures
            .iter()
            .filter(|f| matches!(f.severity, FailureSeverity::Minor))
            .count();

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
                    .child("Failure Investigation Center")
                    .child(div().flex_1().child(format!(
                        "Failures: {}  ·  Selected: {}",
                        failures.len(),
                        selected_label
                    ))),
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
                        "Critical: {}  ·  Major: {}  ·  Minor: {}",
                        critical_count, major_count, minor_count
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_failure_table(
                        failures,
                        state.selected_row.as_ref(),
                        cx,
                    )),
            )
    }

    fn render_failure_table(
        failures: &[FailureInfo],
        selected_row: Option<&SelectedRow>,
        cx: &mut Context<MivonApp>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child("ID")
                    .child("Category")
                    .child("Severity")
                    .child("Module")
                    .child("Instance")
                    .child("Status")
                    .child("Time"),
            )
            .child(div().flex().flex_col().children(failures.iter().map(|f| {
                let severity_color = match f.severity {
                    FailureSeverity::Critical => theme::danger(),
                    FailureSeverity::Major => theme::warn(),
                    FailureSeverity::Minor => theme::warn(),
                    FailureSeverity::Info => theme::accent(),
                };
                let selected = matches!(
                    selected_row,
                    Some(SelectedRow::Failure(id)) if id == &f.id
                );
                let base = if selected {
                    table::selected_row()
                } else {
                    table::body_row()
                };
                let failure_id = f.id.clone();
                base.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.select_row(SelectedRow::Failure(failure_id.clone()));
                        cx.notify();
                    }),
                )
                .child(f.id.clone())
                .child(Self::cat_label(f.category))
                .child(Self::severity_str(f.severity))
                .text_color(severity_color)
                .child(f.module.clone())
                .child(f.instance.clone())
                .child(f.status.clone())
                .child(format!("{} ns", f.sim_time))
            })))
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
