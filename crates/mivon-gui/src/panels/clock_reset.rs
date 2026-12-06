//! Clock, Reset & Timing Investigation — clock domain, reset, dan CDC analysis.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{ClockInfo, ClockResetInfo, CdcInfo, GuiState, ResetInfo};

pub struct ClockResetPanel;

impl ClockResetPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let info = &state.clock_reset_info;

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
                    .child("Clock, Reset & Timing Investigation")
                    .child(div().flex_1().child(""))
                    .child(format!("Clocks: {} | Resets: {}", info.total_clocks, info.total_resets))
                    .child(format!("Unstable: {} | Asserted: {}", info.unstable_clocks, info.asserted_resets))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_clocks(&info.clocks))
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_resets(&info.resets))
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_cdc(&info.cdc_paths))
            )
    }

    fn render_clocks(clocks: &[ClockInfo]) -> impl IntoElement {
        if clocks.is_empty() {
            return div().child("Tidak ada data clock");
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
                    .child("Name")
                    .child("Path")
                    .child("Freq (MHz)")
                    .child("Period (ns)")
                    .child("Duty %")
                    .child("Activity")
                    .child("Stable")
                    .child("Missing Edges")
                    .child("Gating")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        clocks.iter().map(|c| {
                            let stable_color = if c.is_stable { rgb(0x4ade80) } else { rgb(0xef4444) };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(c.name.clone())
                                .child(c.path.clone())
                                .child(format!("{:.1}", c.frequency_mhz))
                                .child(format!("{:.1}", c.period_ns))
                                .child(format!("{:.1}", c.duty_cycle_percent))
                                .child(format!("{:.0}%", c.activity_level * 100.0))
                                .child(if c.is_stable { "Yes" } else { "No" })
                                .text_color(stable_color)
                                .child(format!("{}", c.missing_edges))
                                .child(if c.gating_active { "Active" } else { "Inactive" })
                        })
                    ),
            )
    }

    fn render_resets(resets: &[ResetInfo]) -> impl IntoElement {
        if resets.is_empty() {
            return div().child("Tidak ada data reset");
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
                    .child("Name")
                    .child("Path")
                    .child("Polarity")
                    .child("Source")
                    .child("Asserted")
                    .child("Domain")
                    .child("Affected Signals")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        resets.iter().map(|r| {
                            let asserted_color = if r.is_asserted { rgb(0xef4444) } else { rgb(0x4ade80) };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(r.name.clone())
                                .child(r.path.clone())
                                .child(r.polarity.clone())
                                .child(r.source.clone())
                                .child(if r.is_asserted { "Yes" } else { "No" })
                                .text_color(asserted_color)
                                .child(r.reset_domain.clone())
                                .child(format!("{}", r.affected_signals.len()))
                        })
                    ),
            )
    }

    fn render_cdc(cdc_paths: &[CdcInfo]) -> impl IntoElement {
        if cdc_paths.is_empty() {
            return div().child("Tidak ada data CDC");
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
                    .child("Source Domain")
                    .child("Dest Domain")
                    .child("Crossing Path")
                    .child("Synchronizer")
                    .child("Risk")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        cdc_paths.iter().map(|c| {
                            let risk_color = match c.risk_level.as_str() {
                                "high" => rgb(0xef4444),
                                "medium" => rgb(0xf59e0b),
                                _ => rgb(0x4ade80),
                            };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(c.source_domain.clone())
                                .child(c.dest_domain.clone())
                                .child(c.crossing_path.clone())
                                .child(if c.has_synchronizer { "Yes" } else { "No" })
                                .child(c.risk_level.clone())
                                .text_color(risk_color)
                        })
                    ),
            )
    }
}
