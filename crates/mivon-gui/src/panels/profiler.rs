//! Runtime Profiler — CPU, memori, dan scheduler analysis untuk investigasi performa simulasi.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{CpuMetric, GuiState, MemoryMetric, ProfilerResult, SchedulerMetric};

pub struct ProfilerPanel;

impl ProfilerPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let prof = &state.profiler_result;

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
                    .child("Runtime Profiler")
                    .child(div().flex_1().child(""))
                    .child(format!("Total Runtime: {:.1} ms", prof.total_runtime_ms))
                    .child(format!("Total RSS: {:.1} MB", prof.total_rss_mb))
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x94a3b8))
                    .child(format!("CPU: {:.1}%", prof.total_cpu_percent))
                    .child(format!("Metrics: {} CPU, {} Memory, {} Scheduler", prof.cpu_metrics.len(), prof.memory_metrics.len(), prof.scheduler_metrics.len()))
                    .child(format!("Anomalies: {}", prof.anomaly_flags.len()))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_cpu_table(&prof.cpu_metrics))
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_memory_table(&prof.memory_metrics))
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_scheduler_table(&prof.scheduler_metrics))
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0xe0e0e0))
                    .child(Self::render_anomalies(&prof.anomaly_flags)),
            )
    }

    fn render_cpu_table(metrics: &[CpuMetric]) -> impl IntoElement {
        if metrics.is_empty() {
            return div().child("Tidak ada data CPU profiler");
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
                    .child("Module/Process")
                    .child("CPU %")
                    .child("Exec Time (ms)")
                    .child("Events")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        metrics.iter().map(|m| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(m.name.clone())
                                .child(format!("{:.1}", m.cpu_percent))
                                .child(format!("{:.1}", m.execution_time_ms))
                                .child(format!("{}", m.event_count))
                        })
                    ),
            )
    }

    fn render_memory_table(metrics: &[MemoryMetric]) -> impl IntoElement {
        if metrics.is_empty() {
            return div().child("Tidak ada data memori profiler");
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
                    .child("Module/Process")
                    .child("Current RSS (MB)")
                    .child("Peak RSS (MB)")
                    .child("Heap (MB)")
                    .child("Allocs")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        metrics.iter().map(|m| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(m.name.clone())
                                .child(format!("{:.1}", m.current_rss_mb))
                                .child(format!("{:.1}", m.peak_rss_mb))
                                .child(format!("{:.1}", m.heap_alloc_mb))
                                .child(format!("{}", m.allocation_count))
                        })
                    ),
            )
    }

    fn render_scheduler_table(metrics: &[SchedulerMetric]) -> impl IntoElement {
        if metrics.is_empty() {
            return div().child("Tidak ada data scheduler profiler");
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
                    .child("Scheduler/Module")
                    .child("Events")
                    .child("Event Rate")
                    .child("Delta Cycle")
                    .child("Queue Depth")
                    .child("Wakeups")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        metrics.iter().map(|m| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(m.name.clone())
                                .child(format!("{}", m.event_count))
                                .child(format!("{:.1}", m.event_rate))
                                .child(format!("{}", m.delta_cycle))
                                .child(format!("{}", m.queue_depth))
                                .child(format!("{}", m.wakeup_freq))
                        })
                    ),
            )
    }

    fn render_anomalies(flags: &[String]) -> impl IntoElement {
        if flags.is_empty() {
            return div().child("Tidak ada anomaly terdeteksi");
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
                    .text_color(rgb(0xf59e0b))
                    .child("Anomaly Detection")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        flags.iter().map(|flag| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xf59e0b))
                                .child(format!("⚠ {}", flag))
                        })
                    ),
            )
    }
}
