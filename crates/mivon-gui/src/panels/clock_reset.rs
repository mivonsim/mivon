//! Clock, Reset & Timing Investigation — clock domain, reset, dan CDC analysis.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{CdcInfo, ClockInfo, GuiState, ResetInfo};
use crate::theme;
use crate::ui::table;

pub struct ClockResetPanel;

impl ClockResetPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let info = &state.clock_reset_info;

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
                    .child("Clock, Reset & Timing Investigation")
                    .child(div().flex_1().child(""))
                    .child(format!(
                        "Clocks: {}  ·  Resets: {}  ·  Unstable: {}  ·  Asserted: {}",
                        info.total_clocks,
                        info.total_resets,
                        info.unstable_clocks,
                        info.asserted_resets
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_clocks(&info.clocks)),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_resets(&info.resets)),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_cdc(&info.cdc_paths)),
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
                table::header_row()
                    .child("Name")
                    .child("Path")
                    .child("Freq (MHz)")
                    .child("Period (ns)")
                    .child("Duty %")
                    .child("Activity")
                    .child("Stable")
                    .child("Missing Edges")
                    .child("Gating"),
            )
            .child(div().flex().flex_col().children(clocks.iter().map(|c| {
                let stable_color = if c.is_stable {
                    theme::success()
                } else {
                    theme::danger()
                };
                table::body_row()
                    .child(c.name.clone())
                    .child(c.path.clone())
                    .child(format!("{:.1}", c.frequency_mhz))
                    .child(format!("{:.1}", c.period_ns))
                    .child(format!("{:.1}", c.duty_cycle_percent))
                    .child(format!("{:.0}%", c.activity_level * 100.0))
                    .child(if c.is_stable { "Yes" } else { "No" })
                    .text_color(stable_color)
                    .child(format!("{}", c.missing_edges))
                    .child(if c.gating_active {
                        "Active"
                    } else {
                        "Inactive"
                    })
            })))
    }

    fn render_resets(resets: &[ResetInfo]) -> impl IntoElement {
        if resets.is_empty() {
            return div().child("Tidak ada data reset");
        }

        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child("Name")
                    .child("Path")
                    .child("Polarity")
                    .child("Source")
                    .child("Asserted")
                    .child("Domain")
                    .child("Affected Signals"),
            )
            .child(div().flex().flex_col().children(resets.iter().map(|r| {
                let asserted_color = if r.is_asserted {
                    theme::danger()
                } else {
                    theme::success()
                };
                table::body_row()
                    .child(r.name.clone())
                    .child(r.path.clone())
                    .child(r.polarity.clone())
                    .child(r.source.clone())
                    .child(if r.is_asserted { "Yes" } else { "No" })
                    .text_color(asserted_color)
                    .child(r.reset_domain.clone())
                    .child(format!("{}", r.affected_signals.len()))
            })))
    }

    fn render_cdc(cdc_paths: &[CdcInfo]) -> impl IntoElement {
        if cdc_paths.is_empty() {
            return div().child("Tidak ada data CDC");
        }

        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child("Source Domain")
                    .child("Dest Domain")
                    .child("Crossing Path")
                    .child("Synchronizer")
                    .child("Risk"),
            )
            .child(div().flex().flex_col().children(cdc_paths.iter().map(|c| {
                let risk_color = match c.risk_level.as_str() {
                    "high" => theme::danger(),
                    "medium" => theme::warn(),
                    _ => theme::success(),
                };
                table::body_row()
                    .child(c.source_domain.clone())
                    .child(c.dest_domain.clone())
                    .child(c.crossing_path.clone())
                    .child(if c.has_synchronizer { "Yes" } else { "No" })
                    .child(c.risk_level.clone())
                    .text_color(risk_color)
            })))
    }
}
