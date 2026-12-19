//! 16 — Process Monitor: monitoring always, initial, fork, process dari IR.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use mivon_ir::ir::{ClockEdge, Process};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;

struct ProcessRow {
    name: String,
    kind: &'static str,
    detail: String,
    events: u64,
}

fn process_rows(state: &GuiState) -> Vec<ProcessRow> {
    let Some(design) = &state.design else {
        return Vec::new();
    };
    let top = &design.top;
    let sig_name = |id: usize| -> String {
        top.signals
            .get(id)
            .map(|s| s.name.to_string())
            .unwrap_or_else(|| format!("sig#{}", id))
    };
    let mut rows = Vec::new();
    for (idx, p) in top.processes.iter().enumerate() {
        let (name, kind, detail) = match p {
            Process::Combinational {
                name, sensitivity, ..
            } => {
                let sens: Vec<String> =
                    sensitivity.iter().map(|s| sig_name(s.sig_id)).collect();
                (
                    name.to_string(),
                    "always_comb",
                    format!("sens: {}", sens.join(", ")),
                )
            }
            Process::CombReactive {
                name, sensitivity, ..
            } => {
                let sens: Vec<String> =
                    sensitivity.iter().map(|s| sig_name(s.sig_id)).collect();
                (
                    name.to_string(),
                    "comb_reactive",
                    format!("sens: {}", sens.join(", ")),
                )
            }
            Process::Sequential {
                name, clock, reset, ..
            } => {
                let clk = match clock {
                    ClockEdge::PosEdge(id) => format!("posedge {}", sig_name(*id)),
                    ClockEdge::NegEdge(id) => format!("negedge {}", sig_name(*id)),
                    ClockEdge::PosEdgeHier(sym) => format!("posedge {}", sym),
                    ClockEdge::NegEdgeHier(sym) => format!("negedge {}", sym),
                };
                let rst = reset
                    .as_ref()
                    .map(|r| format!(", reset {}", sig_name(r.signal)))
                    .unwrap_or_default();
                (name.to_string(), "always_ff", format!("{}{}", clk, rst))
            }
            Process::Initial { name, .. } => (
                name.to_string(),
                "initial",
                format!("process #{}", idx + 1),
            ),
            Process::Final { name, .. } => (
                name.to_string(),
                "final",
                format!("process #{}", idx + 1),
            ),
            Process::AlwaysWithDelay { name, delay, .. } => (
                name.to_string(),
                "always_delay",
                format!("delay {} ns", delay),
            ),
        };
        let events = state
            .debug_events
            .iter()
            .filter(|e| e.contains(&name))
            .count() as u64;
        rows.push(ProcessRow {
            name,
            kind,
            detail,
            events,
        });
    }
    rows
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let rows_data = process_rows(state);
    let mut rows = div().flex().flex_col();
    if rows_data.is_empty() {
        rows = rows.child(common::empty_state(if state.design.is_none() {
            "Belum ada design — compile dulu (F7)"
        } else {
            "Tidak ada process di top module"
        }));
    } else {
        for (idx, p) in rows_data.iter().enumerate() {
            let selected = state.selected_row == Some(SelectedRow::Process(idx));
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::Process(idx));
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::col(p.kind, 110.0))
                    .child(common::flex_cell(p.name.clone()))
                    .child(common::col(p.events.to_string(), 60.0))
                    .child(common::flex_cell(p.detail.clone())),
            );
        }
    }

    common::page(PageId::SimProcessMonitor, format!(
        "{} process · {} di top module",
        rows_data.len(),
        state
            .design
            .as_ref()
            .map(|d| d.top.processes.len())
            .unwrap_or(0)
    ))
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .id("process-scroll")
            .overflow_y_scroll()
            .px(px(theme::SP3))
            .child(
                table::header_row()
                    .child(common::col("Kind", 110.0))
                    .child(common::flex_cell("Name"))
                    .child(common::col("Events", 60.0))
                    .child(common::flex_cell("Detail")),
            )
            .child(rows),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let rows_data = process_rows(state);
    if let Some(SelectedRow::Process(idx)) = &state.selected_row {
        if let Some(p) = rows_data.get(*idx) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Process", p.name.clone()))
                .child(common::kv("Kind", p.kind))
                .child(common::kv("Detail", p.detail.clone()))
                .child(common::kv("Mentions in log", p.events.to_string()))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Processes", rows_data.len().to_string()))
        .into_any_element()
}
