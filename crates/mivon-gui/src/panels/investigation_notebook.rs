//! Investigation Notebook — catatan investigasi untuk failure dan anomaly.

use gpui::prelude::*;
use gpui::{div, px, rgb, Div, IntoElement};

use crate::state::{
    InvestigationCategory, InvestigationEvidence, InvestigationExperiment, InvestigationRecord,
    InvestigationSeverity, InvestigationStatus, GuiState,
};

pub struct InvestigationNotebook;

impl InvestigationNotebook {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let records = &state.investigation_records.records;

        if records.is_empty() {
            return Self::render_empty();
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
                    .child("Investigation Notebook")
                    .child(div().flex_1().child(""))
                    .child(format!("{} records", records.len()))
                    .child("New · Export · Import")
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_records(records.clone()))
            )
    }

    fn render_empty() -> Div {
        div()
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
                    .child("Investigation Notebook")
                    .child(div().flex_1().child(""))
                    .child("0 records")
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Belum ada investigation record. Buat record baru untuk memulai investigasi failure.")
                    .child("")
                    .child("Tombol: New Investigation · Export All · Import")
            )
    }

    fn render_records(records: Vec<InvestigationRecord>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(
                records.into_iter().map(|record| Self::render_record(record))
            )
    }

    fn render_record(record: InvestigationRecord) -> impl IntoElement {
        let severity_color = match record.severity {
            InvestigationSeverity::Critical => rgb(0xef4444),
            InvestigationSeverity::Major => rgb(0xf59e0b),
            InvestigationSeverity::Minor => rgb(0xeab308),
            InvestigationSeverity::Info => rgb(0x0ea5e9),
        };
        let status_text = match record.status {
            InvestigationStatus::Open => "Open",
            InvestigationStatus::Investigating => "Investigating",
            InvestigationStatus::Resolved => "Resolved",
            InvestigationStatus::Unresolved => "Unresolved",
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
                    .child(record.id.clone())
                    .child(div().flex_1().child(""))
                    .child(format!("{} · {}", record.severity_label(), status_text))
                    .text_color(severity_color)
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(record.title.clone())
                    .child(format!("Subsystem: {} · Run: {}", record.subsystem, record.simulation_run))
                    .child("")
                    .child("Observation:")
                    .child(record.observation.clone())
                    .child("")
                    .child("Hypothesis:")
                    .child(record.hypothesis.clone().unwrap_or_default())
                    .child("")
                    .child("Conclusion:")
                    .child(record.conclusion.clone().unwrap_or_default())
                    .child("")
                    .child("Resolution:")
                    .child(record.resolution.clone().unwrap_or_default())
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x1a1a1a))
                    .border_t_1()
                    .border_color(rgb(0x3a3a3a))
                    .child("Evidence:")
                    .child(div().flex_1().child(""))
                    .child(format!("{} items", record.evidence.len()))
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(
                                record.evidence.iter().map(|e| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .px(px(4.0))
                                        .py(px(2.0))
                                        .bg(rgb(0x0f0f0f))
                                        .text_color(rgb(0x94a3b8))
                                        .child(format!("• {}: {}", e.evidence_type, e.description))
                                })
                            )
                    )
                    .child("")
                    .child("Experiments:")
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(
                                record.experiments.iter().map(|exp| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .px(px(4.0))
                                        .py(px(2.0))
                                        .bg(rgb(0x0f0f0f))
                                        .text_color(rgb(0x94a3b8))
                                        .child(format!("• {} (seed: {})", exp.name, exp.seed.map(|s| s.to_string()).unwrap_or("-".to_string())))
                                        .child(div().flex_1().child(""))
                                        .child(exp.result.clone())
                                })
                            )
                    )
            )
    }
}

impl InvestigationSeverity {
    fn label(&self) -> &'static str {
        match self {
            InvestigationSeverity::Critical => "Critical",
            InvestigationSeverity::Major => "Major",
            InvestigationSeverity::Minor => "Minor",
            InvestigationSeverity::Info => "Info",
        }
    }
}

impl InvestigationRecord {
    fn severity_label(&self) -> &'static str {
        match self.severity {
            InvestigationSeverity::Critical => "Critical",
            InvestigationSeverity::Major => "Major",
            InvestigationSeverity::Minor => "Minor",
            InvestigationSeverity::Info => "Info",
        }
    }
}
