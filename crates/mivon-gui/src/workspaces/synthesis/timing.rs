//! 31 — Timing Analysis: STA (WNS/TNS/critical path) — label EST.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{run_button, scroll_body};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthTimingAnalysis);
    }
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthTimingAnalysis, cx);
    };
    let Some(timing) = &data.timing else {
        return super::no_synth(PageId::SynthTimingAnalysis, cx);
    };

    let critical_body = if let Some(path) = timing.critical_paths.first() {
        let mut chain = vec![path.from.clone()];
        for cell in path.cells.iter().rev() {
            chain.push(cell.clone());
        }
        chain.push(path.to.clone());
        div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(
                div()
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_SM))
                    .child(chain.join(" → ")),
            )
            .child(common::kv(
                "Path delay",
                format!("{:.2} ns (EST)", path.delay_ns),
            ))
            .child(common::kv(
                "WNS",
                format!("{:+.2} ns (EST)", timing.wns_ns),
            ))
            .child(common::kv(
                "TNS",
                format!("{:+.2} ns (EST)", timing.tns_ns),
            ))
            .child(common::kv("Constraint", timing.constraint_name.clone()))
            .child(common::kv("Period", format!("{:.2} ns", timing.period_ns)))
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(common::kv("Critical path", "—"))
            .child(common::kv(
                "WNS",
                format!("{:+.2} ns (EST)", timing.wns_ns),
            ))
            .child(common::kv("Constraint", timing.constraint_name.clone()))
    };

    let mut path_rows = div().flex().flex_col();
    if timing.critical_paths.is_empty() {
        path_rows = path_rows.child(common::empty_state(
            "Tidak ada path kombinasional (design hanya FF?)",
        ));
    } else {
        for (idx, p) in timing.critical_paths.iter().enumerate() {
            let selected = state.selected_row == Some(SelectedRow::TimingPath(idx));
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::TimingPath(idx));
                    cx.notify();
                }),
            );
            let slack = timing
                .endpoints
                .iter()
                .filter(|e| e.name == p.to && !e.false_path)
                .map(|e| e.slack_ns)
                .fold(f64::INFINITY, f64::min);
            let slack_label = if slack.is_finite() {
                format!("{:+.2} ns", slack)
            } else {
                "—".to_string()
            };
            path_rows = path_rows.child(
                row.child(common::col(format!("{:02}", idx + 1), 36.0))
                    .child(common::col(format!("{} → {}", p.from, p.to), 200.0))
                    .child(common::col(format!("{:.2} ns", p.delay_ns), 88.0))
                    .child(common::col(slack_label, 88.0))
                    .child(common::col("EST", 56.0)),
            );
        }
    }

    let mut ep_rows = div().flex().flex_col();
    for e in timing.endpoints.iter().take(100) {
        ep_rows = ep_rows.child(
            table::body_row()
                .child(common::flex_cell(e.name.clone()))
                .child(common::col(e.kind.clone(), 40.0))
                .child(common::flex_cell(e.from.clone()))
                .child(common::col(format!("{:.2}", e.arrival_ns), 64.0))
                .child(common::col(format!("{:.2}", e.required_ns), 64.0))
                .child(common::col(
                    if e.false_path {
                        "false".to_string()
                    } else {
                        format!("{:+.2}", e.slack_ns)
                    },
                    72.0,
                )),
        );
    }
    if timing.endpoints.len() > 100 {
        ep_rows = ep_rows.child(
            div()
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(2.0))
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(format!(
                    "… {} endpoint lainnya",
                    timing.endpoints.len() - 100
                )),
        );
    }

    common::page(
        PageId::SynthTimingAnalysis,
        format!(
            "Mode EST · constraint {} · WNS {:+.2} ns",
            timing.constraint_name, timing.wns_ns
        ),
    )
    .child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .flex_shrink_0()
            .px(px(theme::SP3))
            .py(px(theme::SP2))
            .child(run_button(cx))
            .child(
                div()
                    .px(px(theme::SP1))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme::border())
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child("Mode: EST"),
            )
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child(format!("Constraint: {}", timing.constraint_name)),
            ),
    )
    .child(
        scroll_body("synth-timing-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card("Critical path", critical_body))
            .child(common::card(
                "Paths",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("#", 36.0))
                            .child(common::col("Path", 200.0))
                            .child(common::col("Delay", 88.0))
                            .child(common::col("Slack", 88.0))
                            .child(common::col("Source", 56.0)),
                    )
                    .child(path_rows),
            ))
            .child(common::card(
                "Endpoints",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Endpoint"))
                            .child(common::col("Kind", 40.0))
                            .child(common::flex_cell("From"))
                            .child(common::col("Arrival", 64.0))
                            .child(common::col("Required", 64.0))
                            .child(common::col("Slack", 72.0)),
                    )
                    .child(ep_rows),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "EST = estimasi dari model delay deterministik mivon-timing \
                         (bukan sign-off library/LIB).",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let Some(data) = &state.synth_data else {
        return div()
            .flex()
            .flex_col()
            .child(common::kv("Status", "belum synth"))
            .into_any_element();
    };
    let Some(timing) = &data.timing else {
        return div()
            .flex()
            .flex_col()
            .child(common::kv("Timing", "—"))
            .into_any_element();
    };
    if let Some(SelectedRow::TimingPath(idx)) = &state.selected_row {
        if let Some(p) = timing.critical_paths.get(*idx) {
            let slack = timing
                .endpoints
                .iter()
                .filter(|e| e.name == p.to && !e.false_path)
                .map(|e| e.slack_ns)
                .fold(f64::INFINITY, f64::min);
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child("Critical path"),
                )
                .child(common::kv("Start", p.from.clone()))
                .child(common::kv("End", p.to.clone()))
                .child(common::kv("Cells", p.cells.len().to_string()))
                .child(common::kv(
                    "Delay",
                    format!("{:.2} ns (EST)", p.delay_ns),
                ))
                .child(common::kv(
                    "Slack",
                    if slack.is_finite() {
                        format!("{:+.2} ns (EST)", slack)
                    } else {
                        "—".to_string()
                    },
                ))
                .child(common::kv(
                    "Constraint",
                    timing.constraint_name.clone(),
                ))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Critical path"),
        )
        .child(common::kv("WNS", format!("{:+.2} ns (EST)", timing.wns_ns)))
        .child(common::kv("TNS", format!("{:+.2} ns (EST)", timing.tns_ns)))
        .child(common::kv("Period", format!("{:.2} ns", timing.period_ns)))
        .child(common::kv("Max fanout", timing.max_fanout.to_string()))
        .child(common::kv("Endpoints", timing.endpoints.len().to_string()))
        .child(common::kv("Constraint", timing.constraint_name.clone()))
        .child(common::kv("Source", "EST (delay model)"))
        .into_any_element()
}
