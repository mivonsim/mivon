//! Runtime Profiler — CPU, memori, dan scheduler analysis untuk investigasi performa simulasi.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{CpuMetric, GuiState, MemoryMetric, SchedulerMetric};
use crate::theme;
use crate::ui::table;

pub struct ProfilerPanel;

impl ProfilerPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let prof = &state.profiler_result;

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
                    .child("Runtime Profiler")
                    .child(div().flex_1().child(""))
                    .child(format!(
                        "Total Runtime: {:.1} ms  ·  Total RSS: {:.1} MB",
                        prof.total_runtime_ms, prof.total_rss_mb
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
                        "CPU: {:.1}%  ·  Metrics: {} CPU, {} Memory, {} Scheduler  ·  Anomalies: {}",
                        prof.total_cpu_percent,
                        prof.cpu_metrics.len(),
                        prof.memory_metrics.len(),
                        prof.scheduler_metrics.len(),
                        prof.anomaly_flags.len()
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_cpu_table(&prof.cpu_metrics)),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_memory_table(&prof.memory_metrics)),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_scheduler_table(&prof.scheduler_metrics)),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .bg(theme::surface())
                    .text_color(theme::text())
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
                table::header_row()
                    .child("Module/Process")
                    .child("CPU %")
                    .child("Exec Time (ms)")
                    .child("Events"),
            )
            .child(div().flex().flex_col().children(metrics.iter().map(|m| {
                table::body_row()
                    .child(m.name.clone())
                    .child(format!("{:.1}", m.cpu_percent))
                    .child(format!("{:.1}", m.execution_time_ms))
                    .child(format!("{}", m.event_count))
            })))
    }

    fn render_memory_table(metrics: &[MemoryMetric]) -> impl IntoElement {
        if metrics.is_empty() {
            return div().child("Tidak ada data memori profiler");
        }

        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child("Module/Process")
                    .child("Current RSS (MB)")
                    .child("Peak RSS (MB)")
                    .child("Heap (MB)")
                    .child("Allocs"),
            )
            .child(div().flex().flex_col().children(metrics.iter().map(|m| {
                table::body_row()
                    .child(m.name.clone())
                    .child(format!("{:.1}", m.current_rss_mb))
                    .child(format!("{:.1}", m.peak_rss_mb))
                    .child(format!("{:.1}", m.heap_alloc_mb))
                    .child(format!("{}", m.allocation_count))
            })))
    }

    fn render_scheduler_table(metrics: &[SchedulerMetric]) -> impl IntoElement {
        if metrics.is_empty() {
            return div().child("Tidak ada data scheduler profiler");
        }

        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child("Scheduler/Module")
                    .child("Events")
                    .child("Event Rate")
                    .child("Delta Cycle")
                    .child("Queue Depth")
                    .child("Wakeups"),
            )
            .child(div().flex().flex_col().children(metrics.iter().map(|m| {
                table::body_row()
                    .child(m.name.clone())
                    .child(format!("{}", m.event_count))
                    .child(format!("{:.1}", m.event_rate))
                    .child(format!("{}", m.delta_cycle))
                    .child(format!("{}", m.queue_depth))
                    .child(format!("{}", m.wakeup_freq))
            })))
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
                    .bg(theme::card_alt())
                    .text_color(theme::warn())
                    .child("Anomaly Detection"),
            )
            .child(div().flex().flex_col().children(flags.iter().map(|flag| {
                div()
                    .flex()
                    .flex_row()
                    .px(px(4.0))
                    .py(px(2.0))
                    .bg(theme::surface())
                    .text_color(theme::warn())
                    .hover(|style| style.bg(theme::row_hover()))
                    .child(format!("⚠ {}", flag))
            })))
    }
}
