//! 34 — Synthesis Reports: ringkasan hasil synthesis, warning, dan ekspor.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::{ArtifactKind, DesignSession};
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;

use super::super::common;
use super::{run_button, scroll_body};

pub fn render(state: &GuiState, session: &DesignSession, cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthReports);
    }
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthReports, cx);
    };
    let rep = state.synth_report.as_ref();
    let ok = rep.map(|r| r.ok).unwrap_or(false);
    let cells = data.netlist_cells.len();
    let area = data.area.as_ref().map(|a| a.area_units).unwrap_or(0.0);
    let delay = data
        .timing
        .as_ref()
        .and_then(|t| t.critical_paths.first())
        .map(|p| p.delay_ns)
        .unwrap_or(0.0);
    let warnings = data.check_warnings;
    let net_rev = session
        .revision_of(ArtifactKind::Netlist)
        .map(|r| format!("r{}", r))
        .unwrap_or_else(|| "—".to_string());
    let stale = session.is_stale(ArtifactKind::Netlist);

    let summary = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Status",
            if ok { "done" } else { "failed / check error" },
        ))
        .child(common::kv("Cells", cells.to_string()))
        .child(common::kv("FFs", data.ff_count.to_string()))
        .child(common::kv(
            "Latches",
            format!(
                "{} (SYN-9)",
                data.issues.iter().filter(|i| i.code == "SYN-9").count()
            ),
        ))
        .child(common::kv("FSMs", data.fsms.len().to_string()))
        .child(common::kv("Area", format!("{:.2} u (EST)", area)))
        .child(common::kv("Delay", format!("{:.2} ns (EST)", delay)))
        .child(common::kv("Power", "—"))
        .child(common::kv("Warnings", warnings.to_string()))
        .child(common::kv(
            "Check score",
            format!("{:.1}/100", data.check_score),
        ))
        .child(common::kv(
            "DAG",
            if data.dag_ok { "ok" } else { "violation" },
        ));

    let mut warn_rows = div().flex().flex_col();
    let warn_issues: Vec<&crate::state::SynthIssueRow> = data
        .issues
        .iter()
        .filter(|i| i.severity != "error")
        .collect();
    if warn_issues.is_empty() && data.skipped.is_empty() {
        warn_rows = warn_rows.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Tidak ada warning synthesis"),
        );
    } else {
        for issue in warn_issues.iter().take(60) {
            warn_rows = warn_rows.child(common::mono(format!(
                "WARN {} [{}] {} — {}",
                issue.code, issue.severity, issue.module, issue.message
            )));
        }
        for skipped in data.skipped.iter().take(60) {
            warn_rows = warn_rows.child(common::mono(format!("WARN skipped — {}", skipped)));
        }
    }

    common::page(
        PageId::SynthReports,
        format!("rev {} · {} sel · EST", net_rev, cells),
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
                    .flex_shrink_0()
                    .px(px(theme::SP3))
                    .py(px(5.0))
                    .rounded_lg()
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::border())
                    .hover(|style| style.bg(theme::row_hover()))
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_SM))
                    .child("Export synth_report.txt")
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let Err(error) = this.export_synth_report() {
                                this.log(format!("❌ {}", error));
                            }
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!(
                        "Run: synthesis · rev {} · library default{}",
                        net_rev,
                        if stale { " · STALE" } else { "" }
                    )),
            ),
    )
    .child(
        scroll_body("synth-reports-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card("Summary", summary))
            .child(common::card("Warnings", warn_rows))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Metrik area/timing berlabel EST (model deterministik). \
                         Power belum tersedia (`—`).",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, session: &DesignSession) -> AnyElement {
    let data = state.synth_data.as_ref();
    let ok = state.synth_report.as_ref().map(|r| r.ok).unwrap_or(false);
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Report"),
        )
        .child(common::kv(
            "status",
            if data.is_some() {
                if ok {
                    "done"
                } else {
                    "failed"
                }
            } else {
                "not run"
            },
        ))
        .child(common::kv(
            "cells",
            data.map(|d| d.netlist_cells.len().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "FFs",
            data.map(|d| d.ff_count.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "FSM",
            data.map(|d| d.fsms.len().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "area",
            data.and_then(|d| d.area.as_ref())
                .map(|a| format!("{:.2} u (EST)", a.area_units))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "delay",
            data.and_then(|d| d.timing.as_ref())
                .and_then(|t| t.critical_paths.first())
                .map(|p| format!("{:.2} ns (EST)", p.delay_ns))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("power", "—"))
        .child(common::kv(
            "warnings",
            data.map(|d| d.check_warnings.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "netlist rev",
            session
                .revision_of(ArtifactKind::Netlist)
                .map(|r| format!("r{}", r))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}
