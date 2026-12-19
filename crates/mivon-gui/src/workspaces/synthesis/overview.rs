//! 21 — Synthesis Overview: ringkasan pipeline synthesis.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::{ArtifactKind, DesignSession};
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{run_button, scroll_body};

struct Stage {
    name: &'static str,
    status: &'static str,
    detail: String,
}

pub fn render(state: &GuiState, session: &DesignSession, cx: &mut Context<MivonApp>) -> AnyElement {
    let has_design = state.design.is_some();
    let data = state.synth_data.as_ref();
    let stale = session.is_stale(ArtifactKind::Netlist);
    let done = |ok: bool| -> &'static str {
        if !ok {
            "pending"
        } else if stale {
            "stale"
        } else {
            "done"
        }
    };
    let synth_done = data.is_some();

    let stages = vec![
        Stage {
            name: "22 Source Analysis",
            status: done(synth_done),
            detail: data
                .map(|d| {
                    format!(
                        "{} error · {} warning · skor {:.1}",
                        d.check_errors, d.check_warnings, d.check_score
                    )
                })
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "23 Elaboration",
            status: done(has_design),
            detail: state
                .design
                .as_ref()
                .map(|d| format!("{} instance", d.top.sub_instances.len()))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "24 Design Hierarchy",
            status: done(has_design),
            detail: state
                .design
                .as_ref()
                .map(|d| format!("{} module", 1 + d.modules.len()))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "25 Process Lowering",
            status: done(synth_done),
            detail: state
                .design
                .as_ref()
                .map(|d| format!("{} proses", d.top.processes.len()))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "26 Logic Optimization",
            status: done(synth_done),
            detail: data
                .map(|d| format!("{} → {} node SIR", d.sir_nodes_before, d.sir_nodes_after))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "27 Boolean Analysis",
            status: done(synth_done),
            detail: data
                .map(|d| format!("{} net", d.boolean_rows.len()))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "28 FSM Extraction",
            status: done(synth_done),
            detail: data
                .map(|d| format!("{} FSM", d.fsms.len()))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "29 Technology Mapping",
            status: done(synth_done && data.map(|d| !d.tech_cells.is_empty()).unwrap_or(false)),
            detail: data
                .map(|d| format!("{} tipe sel · EST", d.tech_cells.len()))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "30 Netlist",
            status: done(synth_done && data.map(|d| !d.netlist_cells.is_empty()).unwrap_or(false)),
            detail: data
                .map(|d| {
                    format!(
                        "{} sel · {} net",
                        d.netlist_cells.len(),
                        d.netlist_nets.len()
                    )
                })
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "31 Timing",
            status: done(synth_done && data.and_then(|d| d.timing.as_ref()).is_some()),
            detail: data
                .and_then(|d| d.timing.as_ref())
                .map(|t| format!("EST · WNS {:+.2} ns", t.wns_ns))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "32 Area",
            status: done(synth_done && data.and_then(|d| d.area.as_ref()).is_some()),
            detail: data
                .and_then(|d| d.area.as_ref())
                .map(|a| format!("EST · {:.2} u", a.area_units))
                .unwrap_or_else(|| "—".to_string()),
        },
        Stage {
            name: "33 Power",
            status: "pending",
            detail: "— (belum ada model daya)".to_string(),
        },
    ];

    let mut pipeline_rows = div().flex().flex_col();
    for (idx, stage) in stages.iter().enumerate() {
        let mut row = table::body_row();
        if idx % 2 == 0 {
            row = row.bg(theme::bg());
        }
        let color = match stage.status {
            "done" => theme::success(),
            "stale" => theme::warn(),
            "failed" => theme::danger(),
            _ => theme::text_dim(),
        };
        pipeline_rows = pipeline_rows.child(
            row.child(common::col(stage.name, 190.0))
                .child(
                    div()
                        .w(px(72.0))
                        .flex_shrink_0()
                        .text_color(color)
                        .child(stage.status),
                )
                .child(common::flex_cell(stage.detail.clone())),
        );
    }

    let top = state
        .design
        .as_ref()
        .map(|d| d.top.name.as_str().to_string())
        .unwrap_or_else(|| "—".to_string());
    let cells = data.map(|d| d.netlist_cells.len()).unwrap_or(0);
    let ffs = data.map(|d| d.ff_count).unwrap_or(0);
    let fsms = data.map(|d| d.fsms.len()).unwrap_or(0);

    let summary = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Top module", top))
        .child(common::kv("Cells (mapped)", cells.to_string()))
        .child(common::kv("FFs", ffs.to_string()))
        .child(common::kv("FSMs", fsms.to_string()))
        .child(common::kv("Target library", "fpga-x7 (default, EST)"))
        .child(common::kv(
            "Check score",
            data.map(|d| format!("{:.1}/100", d.check_score))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "DAG",
            data.map(|d| if d.dag_ok { "ok" } else { "violation" })
                .unwrap_or("—"),
        ));

    let artifacts = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Project", session.project_id.clone()))
        .child(common::kv("Source rev", format!("r{}", session.source_rev)))
        .child(common::kv(
            "Elaborated",
            rev(session, ArtifactKind::Elaborated),
        ))
        .child(common::kv("Netlist", rev(session, ArtifactKind::Netlist)))
        .child(common::kv(
            "Netlist stale",
            if stale { "yes" } else { "no" },
        ));

    common::page(
        PageId::SynthOverview,
        if synth_done {
            format!(
                "cells {} · {} FSM · rev r{}",
                cells, fsms, session.source_rev
            )
        } else {
            "belum ada hasil sintesis".to_string()
        },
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
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child("Pipeline: RTL → SIR → optimasi → netlist → mapping → timing/area"),
            ),
    )
    .child(
        scroll_body("synth-overview-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(theme::SP3))
                    .child(
                        div().flex_1().min_w(px(0.0)).child(common::card(
                            "Pipeline",
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    table::header_row()
                                        .child(common::col("Stage", 190.0))
                                        .child(common::col("Status", 72.0))
                                        .child(common::flex_cell("Detail")),
                                )
                                .child(pipeline_rows),
                        )),
                    )
                    .child(
                        div()
                            .w(px(260.0))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(px(theme::SP3))
                            .child(common::card("Summary", summary))
                            .child(common::card("Artifacts", artifacts)),
                    ),
            ),
    )
    .into_any_element()
}

fn rev(session: &DesignSession, kind: ArtifactKind) -> String {
    match session.revision_of(kind) {
        Some(r) => format!(
            "r{}{}",
            r,
            if session.is_stale(kind) {
                " (stale)"
            } else {
                ""
            }
        ),
        None => "—".to_string(),
    }
}

pub fn inspector(state: &GuiState, session: &DesignSession) -> AnyElement {
    let stale = session.is_stale(ArtifactKind::Netlist);
    let data = state.synth_data.as_ref();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Pipeline status"),
        )
        .child(common::kv("Source rev", format!("r{}", session.source_rev)))
        .child(common::kv(
            "Netlist rev",
            session
                .revision_of(ArtifactKind::Netlist)
                .map(|r| format!("r{}", r))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("Stale", if stale { "yes" } else { "no" }))
        .child(common::kv(
            "Cells",
            data.map(|d| d.netlist_cells.len().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "FFs",
            data.map(|d| d.ff_count.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "FSMs",
            data.map(|d| d.fsms.len().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("Target library", "default (fpga-x7, EST)"))
        .child(common::kv(
            "Check score",
            data.map(|d| format!("{:.1}/100", d.check_score))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}
