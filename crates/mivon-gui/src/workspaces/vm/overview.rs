//! 35 — VM Overview: status virtual machine, runtime, hardware model, artifacts.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::{ArtifactKind, DesignSession};
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;

use super::super::common;
use super::{accuracy_label, badge, button, scroll_body, toolbar};

fn artifact_label(session: &DesignSession, kind: ArtifactKind) -> String {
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

pub fn render(state: &GuiState, session: &DesignSession, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    if !data.hardware.has_design && data.machines.is_empty() {
        return common::page(PageId::VmOverview, "belum ada hardware model")
            .child(common::empty_state(
                "Belum ada hardware model — compile/elaborate dulu",
            ))
            .into_any_element();
    }

    let rt = state.vm_active_runtime();
    let selected = data.selected.as_ref();
    let total = data.machines.len();
    let running = data.machines.iter().filter(|m| m.status_running).count();
    let stopped = total.saturating_sub(running);
    let mode = rt
        .map(|r| r.mode_effective)
        .or_else(|| selected.map(|m| m.mode_effective))
        .unwrap_or(crate::derive::vm::VmExecMode::Functional);

    let vm_body = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Instances", total.to_string()))
        .child(common::kv("Running", running.to_string()))
        .child(common::kv("Stopped", stopped.to_string()))
        .child(common::kv(
            "Selected",
            selected
                .map(|m| m.name.clone())
                .unwrap_or_else(|| "—".to_string()),
        ));

    let runtime_body = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "State",
            rt.map(|r| r.state.label().to_string())
                .or_else(|| selected.map(|m| m.status.clone()))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("Mode", mode.badge()))
        .child(common::kv(
            "Cycles",
            rt.map(|r| r.cycles.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "Instructions",
            rt.map(|r| r.instructions.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("Accuracy", mode.accuracy()));

    let cpu_label = data
        .hardware
        .cpu
        .as_ref()
        .map(|c| format!("{} ({})", c.name, c.isa))
        .or_else(|| selected.map(|m| m.architecture.clone()))
        .unwrap_or_else(|| "—".to_string());
    let ram_label = selected
        .and_then(|m| m.ram_base.zip(m.ram_size))
        .map(|(b, s)| {
            format!(
                "{} @ {}",
                crate::derive::vm::fmt_size(s),
                crate::derive::vm::hex_addr(b)
            )
        })
        .or_else(|| {
            data.hardware
                .memories
                .iter()
                .find(|m| m.kind == "RAM")
                .map(|m| {
                    format!(
                        "{} @ {}",
                        m.size
                            .map(crate::derive::vm::fmt_size)
                            .unwrap_or_else(|| "—".into()),
                        m.base
                            .map(crate::derive::vm::hex_addr)
                            .unwrap_or_else(|| "—".into())
                    )
                })
        })
        .unwrap_or_else(|| "—".to_string());
    let hw_body = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("CPU", cpu_label))
        .child(common::kv("RAM", ram_label))
        .child(common::kv(
            "Bus",
            if data.hardware.memories.iter().any(|m| m.kind == "MMIO") {
                "memory + MMIO".to_string()
            } else if !data.hardware.memories.is_empty() {
                "memory".to_string()
            } else {
                "—".to_string()
            },
        ))
        .child(common::kv(
            "Devices",
            data.hardware.devices.len().to_string(),
        ))
        .child(common::kv("Clocks", data.hardware.clocks.len().to_string()))
        .child(common::kv("Resets", data.hardware.resets.len().to_string()));

    let netlist_stale = session.is_stale(ArtifactKind::Netlist);
    let art_body = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "HW model",
            artifact_label(session, ArtifactKind::Elaborated),
        ))
        .child(common::kv(
            "Netlist",
            artifact_label(session, ArtifactKind::Netlist),
        ))
        .child(common::kv(
            "Netlist stale",
            if netlist_stale { "yes" } else { "no" },
        ))
        .child(common::kv("Snapshots", data.snapshots.len().to_string()))
        .child(common::kv("VM", artifact_label(session, ArtifactKind::Vm)));

    common::page(
        PageId::VmOverview,
        format!(
            "{} VM · {} snapshot · rev r{}",
            total,
            data.snapshots.len(),
            session.source_rev
        ),
    )
    .child(toolbar(
        format!("Mode efektif runtime: {}", accuracy_label(mode)),
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(button("Start", cx, |app| app.vm_start()))
            .child(button("Pause", cx, |app| app.vm_pause()))
            .child(button("Reset", cx, |app| app.vm_reset()))
            .child(badge(mode)),
    ))
    .child(
        scroll_body("vm-overview-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(theme::SP3))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(common::card("VM", vm_body)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(common::card("Runtime", runtime_body)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(common::card("Hardware Model", hw_body)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(common::card("Artifacts", art_body)),
                    ),
            )
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Runtime GUI memakai interpreter RV32/RV64 (mode efektif FUNCTIONAL). \
                         Mode RTL-Accurate di konfigurasi tidak diklaim cycle-accurate tanpa \
                         model RTL-linked.",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, session: &DesignSession) -> AnyElement {
    let data = &state.vm_data;
    let rt = state.vm_active_runtime();
    let selected = data.selected.as_ref();
    let mode = rt
        .map(|r| r.mode_effective)
        .or_else(|| selected.map(|m| m.mode_effective))
        .unwrap_or(crate::derive::vm::VmExecMode::Functional);
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(format!("Active VM: {}", super::selected_name(state))),
        )
        .child(common::kv("mode", mode.badge()))
        .child(common::kv("akurasi", mode.accuracy()))
        .child(common::kv(
            "state",
            rt.map(|r| r.state.label().to_string())
                .or_else(|| selected.map(|m| m.status.clone()))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "cycles",
            rt.map(|r| r.cycles.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "memory",
            selected
                .and_then(|m| m.ram_size)
                .map(crate::derive::vm::fmt_size)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "devices",
            data.hardware.devices.len().to_string(),
        ))
        .child(common::kv("source rev", format!("r{}", session.source_rev)))
        .into_any_element()
}
