//! Reports & Engineering Evidence — laporan teknis, audit, export hasil.
//! Mendukung HTML, PDF, JSON, CSV export dan report integrity hash.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{GuiState, ReportFormat, ReportRecord, ReportType};
use crate::theme;

pub struct ReportsPanel;

impl ReportsPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let reports = &state.report_records.reports;

        if reports.is_empty() {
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
                        .child("Reports & Engineering Evidence")
                        .child(div().flex_1().child(""))
                        .child("0 reports")
                )
                .child(
                    div()
                        .flex_1()
                        .px(px(16.0))
                        .py(px(12.0))
                        .child("Belum ada laporan. Buat laporan baru dari hasil simulasi, verifikasi, atau investigasi.")
                        .child("")
                        .child("Format export: HTML · PDF · JSON · CSV")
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
                    .child("Reports & Engineering Evidence")
                    .child(div().flex_1().child(""))
                    .child(format!("{} reports", reports.len()))
                    .child("New · Export · Import"),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_reports_owned(reports.clone())),
            )
    }

    fn render_reports_owned(reports: Vec<ReportRecord>) -> impl IntoElement {
        let report_elements: Vec<_> = reports
            .into_iter()
            .map(|report| {
                let type_color = match report.report_type {
                    ReportType::Simulation => theme::accent(),
                    ReportType::Verification => theme::success(),
                    ReportType::FailureInvestigation => theme::danger(),
                    ReportType::Performance => theme::warn(),
                    ReportType::Regression => theme::violet(),
                    ReportType::DesignHealth => theme::success(),
                };
                let format_label = match report.format {
                    ReportFormat::HTML => "HTML",
                    ReportFormat::PDF => "PDF",
                    ReportFormat::JSON => "JSON",
                    ReportFormat::CSV => "CSV",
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
                            .child(report.id.clone())
                            .child(div().flex_1().child(""))
                            .child(format!("{} · {}", format_label, report.report_type.label()))
                            .text_color(type_color),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .px(px(12.0))
                            .py(px(8.0))
                            .child(report.title.clone())
                            .child(format!(
                                "Project: {} · Design: {}",
                                report.project_identity, report.design_revision
                            ))
                            .child(format!(
                                "Build: {} · Run: {}",
                                report.build_identity, report.run_identity
                            ))
                            .child(format!(
                                "Timestamp: {} · Seed: {}",
                                report.timestamp,
                                report
                                    .seed
                                    .map(|s| s.to_string())
                                    .unwrap_or("-".to_string())
                            ))
                            .child("")
                            .child("Result Summary:")
                            .child(report.result_summary.clone())
                            .child("")
                            .child("Limitations:")
                            .child(report.limitations.clone())
                            .child("")
                            .child("Reproducibility:")
                            .child(report.reproducibility_metadata.clone())
                            .child("")
                            .child("Integrity Hash:")
                            .child(report.report_integrity_hash.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .px(px(12.0))
                            .py(px(8.0))
                            .bg(theme::card_alt())
                            .border_t_1()
                            .border_color(theme::border_soft())
                            .child("Evidence:")
                            .child(div().flex_1().child(""))
                            .child(format!("{} items", report.evidence_references.len())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .px(px(12.0))
                            .py(px(8.0))
                            .child(div().flex().flex_col().gap(px(2.0)).children(
                                report.evidence_references.iter().map(|ref_| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .px(px(4.0))
                                        .py(px(2.0))
                                        .bg(theme::bg())
                                        .text_color(theme::text_muted())
                                        .child(format!("• {}", ref_))
                                }),
                            ))
                            .child("")
                            .child("Export Path:")
                            .child(report.export_path.clone().unwrap_or_default())
                            .child("")
                            .child("Generated At:")
                            .child(format!("{}", report.generated_at)),
                    )
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(report_elements)
    }
}

impl ReportType {
    fn label(&self) -> &'static str {
        match self {
            ReportType::Simulation => "Simulation",
            ReportType::Verification => "Verification",
            ReportType::FailureInvestigation => "Failure Investigation",
            ReportType::Performance => "Performance",
            ReportType::Regression => "Regression",
            ReportType::DesignHealth => "Design Health",
        }
    }
}
