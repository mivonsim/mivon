//! 09 — Simulation Overview: status simulasi dan ringkasan project.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::{ArtifactKind, DesignSession};
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;

use super::super::common;

pub fn render(state: &GuiState, session: &DesignSession, cx: &mut Context<MivonApp>) -> AnyElement {
    let modules = state
        .compile_info
        .as_ref()
        .map(|c| c.modules.len())
        .unwrap_or(0);
    let packages = state
        .compile_info
        .as_ref()
        .map(|c| c.packages.len())
        .unwrap_or(0);
    let interfaces = state
        .compile_info
        .as_ref()
        .map(|c| c.interfaces.len())
        .unwrap_or(0);
    let top = state
        .design
        .as_ref()
        .map(|d| d.top.name.to_string())
        .unwrap_or_else(|| "—".to_string());
    let run_state = if state.is_paused {
        "PAUSED"
    } else if state.is_running {
        "RUNNING"
    } else {
        "IDLE"
    };
    let pass = state.assertions.iter().map(|a| a.pass).sum::<u64>();
    let fail = state.assertions.iter().map(|a| a.fail).sum::<u64>();

    let card_row = |cards: Vec<(&'static str, gpui::Div)>| {
        let mut row = div().flex().flex_row().gap(px(theme::SP3));
        for (title, body) in cards {
            row = row.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(common::card(title, body)),
            );
        }
        row
    };

    let design_body = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Top module", top))
        .child(common::kv("Modules", modules.to_string()))
        .child(common::kv("Packages", packages.to_string()))
        .child(common::kv("Interfaces", interfaces.to_string()));

    let sim_body = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("State", run_state))
        .child(common::kv("Cycles", state.cycles.to_string()))
        .child(common::kv(
            "Sim time",
            format!("{:.2} ms", state.sim_time_ms),
        ))
        .child(common::kv("Signals", state.signals.len().to_string()))
        .child(common::kv("Events", state.events.len().to_string()));

    let health_body = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Diagnostics",
            state.diagnostics.len().to_string(),
        ))
        .child(common::kv(
            "Assertions",
            format!("{} pass / {} fail", pass, fail),
        ))
        .child(common::kv(
            "Coverage",
            format!("{:.1}%", state.coverage.line_percent()),
        ));

    let art_body = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Source rev", format!("r{}", session.source_rev)))
        .child(common::kv(
            "Elaborated",
            artifact(session, ArtifactKind::Elaborated),
        ))
        .child(common::kv(
            "Simulation",
            artifact(session, ArtifactKind::Simulation),
        ))
        .child(common::kv(
            "Netlist",
            artifact(session, ArtifactKind::Netlist),
        ))
        .child(common::kv("VM", artifact(session, ArtifactKind::Vm)));

    common::page(PageId::SimOverview, format!("state {}", run_state))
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
                    "Compile",
                    "F7",
                    crate::state::GuiEvent::CompileRequested,
                    cx,
                ))
                .child(common::action_button(
                    "Run",
                    "F5",
                    crate::state::GuiEvent::RunRequested,
                    cx,
                ))
                .child(common::action_button(
                    "Pause",
                    "F8",
                    crate::state::GuiEvent::PauseRequested,
                    cx,
                ))
                .child(common::action_button(
                    "Stop",
                    "F9",
                    crate::state::GuiEvent::StopRequested,
                    cx,
                ))
                .child(common::action_button(
                    "Restart",
                    "F10",
                    crate::state::GuiEvent::RestartRequested,
                    cx,
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(theme::SP3))
                .p(px(theme::SP3))
                .child(card_row(vec![
                    ("Design", design_body),
                    ("Simulation", sim_body),
                ]))
                .child(card_row(vec![
                    ("Health", health_body),
                    ("Artifacts", art_body),
                ])),
        )
        .into_any_element()
}

fn artifact(session: &DesignSession, kind: ArtifactKind) -> String {
    match session.revision_of(kind) {
        Some(rev) => format!(
            "r{}{}",
            rev,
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
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Run state", format!("{}", state.is_running)))
        .child(common::kv("Paused", format!("{}", state.is_paused)))
        .child(common::kv("Max time", format!("{} ns", state.max_time)))
        .child(common::kv("Signals", state.signals.len().to_string()))
        .child(common::kv("Events", state.events.len().to_string()))
        .child(common::kv("Project", session.project_id.clone()))
        .into_any_element()
}
