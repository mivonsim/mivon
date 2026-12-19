//! 25 — Process Lowering: konversi behavioral process ke elemen hardware.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use mivon_ir::{ClockEdge, IrStmt, Process};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::scroll_body;

struct ProcRow {
    name: String,
    kind: &'static str,
    lowered: &'static str,
    detail: String,
    clock: String,
    reset: String,
    enable: String,
    statements: usize,
}

fn count_stmts(stmts: &[IrStmt]) -> usize {
    let mut n = 0usize;
    for stmt in stmts {
        n += 1;
        match stmt {
            IrStmt::Block { stmts } | IrStmt::NamedBlock { stmts, .. } => n += count_stmts(stmts),
            IrStmt::If {
                true_branch,
                false_branch,
                ..
            } => n += count_stmts(true_branch) + count_stmts(false_branch),
            IrStmt::Case { items, default, .. } => {
                for item in items {
                    n += count_stmts(&item.body);
                }
                n += count_stmts(default);
            }
            IrStmt::LoopFor { body, .. }
            | IrStmt::LoopWhile { body, .. }
            | IrStmt::LoopDoWhile { body, .. }
            | IrStmt::Repeat { body, .. }
            | IrStmt::Foreach { body, .. }
            | IrStmt::Delay { body, .. }
            | IrStmt::Wait { body, .. } => n += count_stmts(body),
            _ => {}
        }
    }
    n
}

fn clock_label(clock: &ClockEdge, state: &GuiState) -> String {
    let name = |id: &usize| {
        state
            .design
            .as_ref()
            .and_then(|d| d.top.signals.get(*id))
            .map(|s| s.name.as_str().to_string())
            .unwrap_or_else(|| format!("sig#{}", id))
    };
    match clock {
        ClockEdge::PosEdge(id) => format!("posedge {}", name(id)),
        ClockEdge::NegEdge(id) => format!("negedge {}", name(id)),
        ClockEdge::PosEdgeHier(sym) => format!("posedge {}", sym.as_str()),
        ClockEdge::NegEdgeHier(sym) => format!("negedge {}", sym.as_str()),
    }
}

fn process_rows(state: &GuiState) -> Vec<ProcRow> {
    let Some(design) = &state.design else {
        return Vec::new();
    };
    design
        .top
        .processes
        .iter()
        .map(|p| match p {
            Process::Sequential {
                name,
                clock,
                reset,
                body,
                iff,
            } => {
                let reset_label = match reset {
                    Some(r) => {
                        let sig = design
                            .top
                            .signals
                            .get(r.signal)
                            .map(|s| s.name.as_str().to_string())
                            .unwrap_or_else(|| format!("sig#{}", r.signal));
                        format!(
                            "{} ({}, {})",
                            sig,
                            if r.r#async { "async" } else { "sync" },
                            if r.polarity {
                                "active-high"
                            } else {
                                "active-low"
                            }
                        )
                    }
                    None => "—".to_string(),
                };
                ProcRow {
                    name: name.as_str().to_string(),
                    kind: "always_ff",
                    lowered: "✓",
                    detail: format!("{} stmt", count_stmts(body)),
                    clock: clock_label(clock, state),
                    reset: reset_label,
                    enable: if iff.is_some() { "iff" } else { "—" }.to_string(),
                    statements: count_stmts(body),
                }
            }
            Process::Combinational { name, body, .. } => ProcRow {
                name: name.as_str().to_string(),
                kind: "always_comb",
                lowered: "✓",
                detail: format!("{} stmt", count_stmts(body)),
                clock: "—".to_string(),
                reset: "—".to_string(),
                enable: "—".to_string(),
                statements: count_stmts(body),
            },
            Process::CombReactive { name, body, .. } => ProcRow {
                name: name.as_str().to_string(),
                kind: "always @(*)",
                lowered: "✓",
                detail: format!("{} stmt", count_stmts(body)),
                clock: "—".to_string(),
                reset: "—".to_string(),
                enable: "—".to_string(),
                statements: count_stmts(body),
            },
            Process::Initial { name, body } => ProcRow {
                name: name.as_str().to_string(),
                kind: "initial",
                lowered: "skip",
                detail: format!("{} stmt (belum didukung SIR)", count_stmts(body)),
                clock: "—".to_string(),
                reset: "—".to_string(),
                enable: "—".to_string(),
                statements: count_stmts(body),
            },
            Process::Final { name, body } => ProcRow {
                name: name.as_str().to_string(),
                kind: "final",
                lowered: "skip",
                detail: format!("{} stmt (non-synth)", count_stmts(body)),
                clock: "—".to_string(),
                reset: "—".to_string(),
                enable: "—".to_string(),
                statements: count_stmts(body),
            },
            Process::AlwaysWithDelay { name, delay, body } => ProcRow {
                name: name.as_str().to_string(),
                kind: "always #delay",
                lowered: "skip",
                detail: format!("delay {} · {} stmt", delay, count_stmts(body)),
                clock: "—".to_string(),
                reset: "—".to_string(),
                enable: "—".to_string(),
                statements: count_stmts(body),
            },
        })
        .collect()
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthProcessLowering);
    }
    let procs = process_rows(state);
    let lowered = procs.iter().filter(|p| p.lowered == "✓").count();
    let skipped = procs.len().saturating_sub(lowered);

    let mut rows = div().flex().flex_col();
    if procs.is_empty() {
        rows = rows.child(common::empty_state("Tidak ada process pada top module"));
    } else {
        for (idx, p) in procs.iter().enumerate() {
            let selected = state.selected_row == Some(SelectedRow::SynthProcess(idx));
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::SynthProcess(idx));
                    cx.notify();
                }),
            );
            let color = if p.lowered == "✓" {
                theme::success()
            } else {
                theme::warn()
            };
            rows = rows.child(
                row.child(common::flex_cell(p.name.clone()))
                    .child(common::col(p.kind, 96.0))
                    .child(
                        div()
                            .w(px(64.0))
                            .flex_shrink_0()
                            .text_color(color)
                            .child(p.lowered),
                    )
                    .child(common::flex_cell(p.detail.clone())),
            );
        }
    }

    common::page(
        PageId::SynthProcessLowering,
        format!(
            "{} process · {} lowered · {} skip",
            procs.len(),
            lowered,
            skipped
        ),
    )
    .child(
        scroll_body("synth-lowering-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Processes",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Process"))
                            .child(common::col("Kind", 96.0))
                            .child(common::col("Lowered", 64.0))
                            .child(common::flex_cell("Detail")),
                    )
                    .child(rows),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Lowered ✓ = diturunkan ke SIR (register + DAG logika). \
                         skip = belum didukung lowering SIR fase 1 (dicatat jujur).",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::SynthProcess(idx)) = &state.selected_row {
        let procs = process_rows(state);
        if let Some(p) = procs.get(*idx) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Process: {}", p.name)),
                )
                .child(common::kv("Kind", p.kind))
                .child(common::kv("Lowered", p.lowered))
                .child(common::kv("Clock", p.clock.clone()))
                .child(common::kv("Reset", p.reset.clone()))
                .child(common::kv("Enable", p.enable.clone()))
                .child(common::kv("Statements", p.statements.to_string()))
                .into_any_element();
        }
    }
    let procs = process_rows(state);
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Processes", procs.len().to_string()))
        .child(common::kv(
            "Lowered",
            procs
                .iter()
                .filter(|p| p.lowered == "✓")
                .count()
                .to_string(),
        ))
        .child(common::kv(
            "Skipped",
            procs
                .iter()
                .filter(|p| p.lowered != "✓")
                .count()
                .to_string(),
        ))
        .into_any_element()
}
