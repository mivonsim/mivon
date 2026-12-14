//! Data & Trace Management panel — trace storage controls, retention policy,
//! selective signal recording, disk usage monitoring.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{
    DataTraceManagement, SelectiveSignalRecording, SignalRecordingProfile, TraceStorageConfig,
    TraceStorageStats,
};
use crate::theme;

pub struct DataTraceManagementPanel;

impl DataTraceManagementPanel {
    pub fn render(state: &crate::state::GuiState) -> impl IntoElement {
        let dtm = &state.data_trace_management;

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
                    .child("Data & Trace Management")
                    .child(div().flex_1().child(""))
                    .child(format!("Usage: {:.1}%", dtm.storage_stats.usage_percent))
                    .child(if dtm.storage_stats.is_over_quota {
                        "OVER QUOTA".to_string()
                    } else {
                        "OK".to_string()
                    })
                    .text_color(if dtm.storage_stats.is_over_quota {
                        theme::danger()
                    } else {
                        theme::success()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child(Self::render_storage_config(&dtm.storage_config))
                    .child("")
                    .child(Self::render_storage_stats(&dtm.storage_stats))
                    .child("")
                    .child(Self::render_recording_profile(&dtm.recording_profile))
                    .child("")
                    .child(Self::render_selective_recording(&dtm.selective_recording))
                    .child("")
                    .child(Self::render_storage_controls(dtm)),
            )
    }

    fn render_storage_config(config: &TraceStorageConfig) -> impl IntoElement {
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
                    .child("Trace Storage Config")
                    .text_color(theme::text()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(format!("Trace Size: {:.1} GB", config.trace_size_gb))
                    .child(format!("Disk Quota: {:.1} GB", config.disk_quota_gb))
                    .child(format!("Retention: {} days", config.retention_days))
                    .child(format!(
                        "Compression: {}",
                        if config.trace_compression {
                            "On"
                        } else {
                            "Off"
                        }
                    ))
                    .child(format!(
                        "Selective Recording: {}",
                        if config.selective_signal_recording {
                            "On"
                        } else {
                            "Off"
                        }
                    ))
                    .child(format!(
                        "Event Filtering: {}",
                        if config.event_filtering { "On" } else { "Off" }
                    )),
            )
    }

    fn render_storage_stats(stats: &TraceStorageStats) -> impl IntoElement {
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
                    .child("Storage Stats")
                    .text_color(theme::text()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(format!("Total Trace Size: {:.1} GB", stats.trace_size_gb))
                    .child(format!("Disk Quota: {:.1} GB", stats.disk_quota_gb))
                    .child(format!("Current Usage: {:.1} GB", stats.current_usage_gb))
                    .child(format!("Usage: {:.1}%", stats.usage_percent))
                    .child(format!("Retention: {} days", stats.retention_days))
                    .child(format!("Signals: {}", stats.signal_count))
                    .child(format!("Events: {}", stats.event_count))
                    .child(format!(
                        "Over Quota: {}",
                        if stats.is_over_quota { "Yes" } else { "No" }
                    ))
                    .text_color(if stats.is_over_quota {
                        theme::danger()
                    } else {
                        theme::text()
                    }),
            )
    }

    fn render_recording_profile(profile: &SignalRecordingProfile) -> impl IntoElement {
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
                    .child("Recording Profile")
                    .text_color(theme::text()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(format!("Profile: {:?}", profile))
                    .child("")
                    .child("Minimal: Runtime, status, diagnostics, essential signals")
                    .child("Debug: Selected hierarchy, detailed event trace")
                    .child("Full Trace: Maximum observability")
                    .child("Custom: Engineer-defined scope"),
            )
    }

    fn render_selective_recording(rec: &SelectiveSignalRecording) -> impl IntoElement {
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
                    .child("Selective Signal Recording")
                    .text_color(theme::text()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(format!(
                        "Enabled: {}",
                        if rec.enabled { "Yes" } else { "No" }
                    ))
                    .child(format!(
                        "Record All: {}",
                        if rec.record_all_signals { "Yes" } else { "No" }
                    ))
                    .child(format!(
                        "Record Clock: {}",
                        if rec.record_clock_signals {
                            "Yes"
                        } else {
                            "No"
                        }
                    ))
                    .child(format!(
                        "Record Reset: {}",
                        if rec.record_reset_signals {
                            "Yes"
                        } else {
                            "No"
                        }
                    ))
                    .child(format!(
                        "Record Bus: {}",
                        if rec.record_bus_signals { "Yes" } else { "No" }
                    ))
                    .child(format!("Selected Signals: {}", rec.selected_signals.len()))
                    .child(format!(
                        "Custom Signals: {}",
                        rec.record_custom_signals.len()
                    )),
            )
    }

    fn render_storage_controls(dtm: &DataTraceManagement) -> impl IntoElement {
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
                    .child("Storage Controls")
                    .text_color(theme::text()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(format!(
                        "Cleanup Runs: {}",
                        if dtm.cleanup_runs { "On" } else { "Off" }
                    ))
                    .child(format!(
                        "Archive: {}",
                        if dtm.archive_enabled { "On" } else { "Off" }
                    ))
                    .child(format!(
                        "Export: {}",
                        if dtm.export_enabled { "On" } else { "Off" }
                    ))
                    .child(format!(
                        "DB Integrity Check: {}",
                        if dtm.database_integrity_check {
                            "On"
                        } else {
                            "Off"
                        }
                    ))
                    .child("")
                    .child("Actions:")
                    .child("• Cleanup incomplete runs")
                    .child("• Archive old traces")
                    .child("• Export trace data")
                    .child("• Run database integrity check")
                    .child("• Reset to default profile"),
            )
    }
}
