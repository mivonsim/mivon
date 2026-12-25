//! 20 — Simulation Reports: ringkasan hasil simulasi, error, statistik,
//! dan ekspor laporan.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, Div, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;

use super::super::common;

pub fn render(state: &GuiState, session: &DesignSession, cx: &mut Context<MivonApp>) -> AnyElement {
    let pass: u64 = state.assertions.iter().map(|a| a.pass).sum();
    let fail: u64 = state.assertions.iter().map(|a| a.fail).sum();
    let errors = state
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.level,
                crate::state::DiagLevel::Fatal
                    | crate::state::DiagLevel::Bug
                    | crate::state::DiagLevel::Error
            )
        })
        .count();
    let warnings = state.diagnostics.len().saturating_sub(errors);
    let has_run = !state.signals.is_empty() || !state.waveform.is_empty();

    let mut diag_col = div().flex().flex_col();
    if state.diagnostics.is_empty() {
        diag_col = diag_col.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Tidak ada diagnostik"),
        );
    } else {
        for (idx, d) in state.diagnostics.iter().take(60).enumerate() {
            let selected = state.selected_row == Some(SelectedRow::Diagnostic(idx));
            let mut row = div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .gap(px(theme::SP2))
                .px(px(theme::SP2))
                .py(px(1.0))
                .rounded_lg()
                .bg(if selected {
                    theme::accent_soft()
                } else {
                    theme::bg()
                })
                .text_color(if selected {
                    theme::accent()
                } else {
                    theme::text_muted()
                })
                .text_size(px(theme::FONT_SM))
                .child(common::col(format!("{:?}", d.level), 56.0))
                .child(common::col(format!("{}:{}", d.file, d.line), 140.0))
                .child(common::flex_cell(d.message.clone()));
            if !selected {
                row = row.hover(|style| style.bg(theme::row_hover()));
            }
            diag_col = diag_col.child(row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::Diagnostic(idx));
                    cx.notify();
                }),
            ));
        }
    }

    common::page(
        PageId::SimReports,
        if has_run {
            format!(
                "rev r{} · {} diagnostics",
                session.source_rev,
                state.diagnostics.len()
            )
        } else {
            "belum ada run".to_string()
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
            .child(common::action_button(
                "Formal",
                "Ctrl+Shift+V",
                crate::state::GuiEvent::FormalRequested,
                cx,
            ))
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
                    .child("Export sim_report.txt")
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let Err(error) = this.export_sim_report() {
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
                        "Project: {} · max_time {} ns",
                        state.project_name, state.max_time
                    )),
            ),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(theme::SP3))
            .p(px(theme::SP3))
            .id("reports-scroll")
            .overflow_y_scroll()
            .child(if !has_run {
                common::empty_state("Belum ada laporan simulasi — jalankan simulasi (F5)")
            } else {
                div().flex().flex_col().gap(px(theme::SP1))
            })
            .child(common::card(
                "Summary",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(common::kv(
                        "Status",
                        if state.is_running {
                            "running"
                        } else {
                            "completed/idle"
                        },
                    ))
                    .child(common::kv("Cycles", state.cycles.to_string()))
                    .child(common::kv("Events", state.events.len().to_string()))
                    .child(common::kv(
                        "Sim time",
                        format!("{:.3} ms", state.sim_time_ms),
                    ))
                    .child(common::kv("Signals", state.signals.len().to_string()))
                    .child(common::kv(
                        "Assertions",
                        format!("{} pass / {} fail", pass, fail),
                    ))
                    .child(common::kv(
                        "Coverage line",
                        format!("{:.1}%", state.coverage.line_percent()),
                    ))
                    .child(common::kv(
                        "Diagnostics",
                        format!("{} error · {} warning", errors, warnings),
                    ))
                    .child(common::kv(
                        "Artifact",
                        format!(
                            "elab {} · sim {}",
                            session
                                .revision_of(crate::app::session::ArtifactKind::Elaborated)
                                .map(|r| format!("r{}", r))
                                .unwrap_or_else(|| "—".into()),
                            session
                                .revision_of(crate::app::session::ArtifactKind::Simulation)
                                .map(|r| format!("r{}", r))
                                .unwrap_or_else(|| "—".into())
                        ),
                    )),
            ))
            .child(common::card("Diagnostics", diag_col))
            .child(formal_card(state)),
    )
    .into_any_element()
}

fn formal_card(state: &GuiState) -> Div {
    let body = if let Some(fr) = &state.formal_report {
        let mut col = div().flex().flex_col().gap(px(theme::SP1));
        col = col
            .child(common::kv("Status", if fr.ok { "ok" } else { "failed" }))
            .child(common::kv("Passed", format!("{}/{}", fr.passed, fr.total)));
        if fr.results.is_empty() {
            col = col.child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_SM))
                    .child("Tidak ada hasil assertion"),
            );
        } else {
            for (name, status) in &fr.results {
                col = col.child(common::mono(format!("{} — {}", name, status)));
            }
        }
        if !fr.connectivity.is_empty() {
            col = col.child(
                div()
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_SM))
                    .child("Connectivity"),
            );
            for (a, b, status) in &fr.connectivity {
                col = col.child(common::mono(format!("{} → {} — {}", a, b, status)));
            }
        }
        col
    } else {
        div().flex().flex_col().child(common::empty_state(
            "Belum ada hasil formal — jalankan Formal Verification (Ctrl+Shift+V)",
        ))
    };
    common::card("Formal Verification", body)
}

pub fn inspector(state: &GuiState) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Signals", state.signals.len().to_string()))
        .child(common::kv("Events", state.events.len().to_string()))
        .child(common::kv(
            "Diagnostics",
            state.diagnostics.len().to_string(),
        ))
        .child(common::kv("Cycles", state.cycles.to_string()))
        .into_any_element()
}
