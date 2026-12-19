//! 50 — VM Reports: ringkasan run, boot stages, diagnostics, export.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{accuracy_label, boot_stages, no_machine, scroll_body, small_button, toolbar};

pub fn render(state: &GuiState, session: &DesignSession, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    let Some(sel) = &data.selected else {
        return no_machine(PageId::VmReports);
    };
    let rt = state.vm_active_runtime();
    let mode = rt.map(|r| r.mode_effective).unwrap_or(sel.mode_effective);

    let export_btn = small_button("Export vm_report.txt".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            if let Err(e) = this.vm_export_report() {
                this.log(format!("❌ {}", e));
            }
            cx.notify();
        }),
    );

    let summary = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("machine", sel.name.clone()))
        .child(common::kv(
            "state",
            rt.map(|r| r.state.label().to_string())
                .unwrap_or_else(|| sel.status.clone()),
        ))
        .child(common::kv(
            "cycles",
            rt.map(|r| r.cycles.to_string())
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "instructions",
            rt.map(|r| r.instructions.to_string())
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "interrupts",
            rt.map(|r| r.interrupts.to_string())
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv("mode", mode.badge()))
        .child(common::kv("configured", sel.mode_config.badge()))
        .child(common::kv(
            "pc",
            rt.map(|r| crate::derive::vm::hex_addr(r.pc))
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "boot",
            rt.and_then(|r| r.boot_path.as_ref())
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "halted",
            if rt.map(|r| r.halted).unwrap_or(false) {
                rt.and_then(|r| r.halt_reason.clone())
                    .unwrap_or_else(|| "yes".into())
            } else {
                "no".to_string()
            },
        ))
        .child(common::kv(
            "console bytes",
            rt.map(|r| r.console.len().to_string())
                .unwrap_or_else(|| "—".into()),
        ));

    let mut stage_rows = div().flex().flex_col();
    for (i, (name, status)) in boot_stages(state).iter().enumerate() {
        let color = match status.as_str() {
            "done" | "running" => theme::success(),
            "ready" | "loaded" | "paused" => theme::warn(),
            "invalid" | "halted" => theme::danger(),
            _ => theme::text_dim(),
        };
        stage_rows = stage_rows.child(
            table::body_row()
                .child(common::col(format!("{}", i + 1), 32.0))
                .child(common::col(*name, 180.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_color(color)
                        .child(status.clone()),
                ),
        );
    }

    let mut diag = div().flex().flex_col().gap(px(1.0));
    let mut any = false;
    if let Some(rt) = rt {
        for ev in rt.events.iter().rev().take(20) {
            if ev.contains("fault") || ev.contains("halted") || ev.contains("error") {
                diag = diag.child(common::mono(format!("• {}", ev)));
                any = true;
            }
        }
        if let Some(err) = &rt.last_error {
            diag = diag.child(common::mono(format!("ERROR {}", err)));
            any = true;
        }
    }
    if !any {
        diag = diag.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Tidak ada error/warning runtime"),
        );
    }

    common::page(
        PageId::VmReports,
        format!(
            "rev r{} · mode {} · {}",
            session.source_rev,
            mode.badge(),
            sel.name
        ),
    )
    .child(toolbar(
        accuracy_label(mode),
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(export_btn),
    ))
    .child(
        scroll_body("vm-reports-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card("Summary", summary))
            .child(common::card(
                "Boot stages",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("#", 32.0))
                            .child(common::col("Stage", 180.0))
                            .child(common::flex_cell("Status")),
                    )
                    .child(stage_rows),
            ))
            .child(common::card("Diagnostics", diag)),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, session: &DesignSession) -> AnyElement {
    let data = &state.vm_data;
    let rt = state.vm_active_runtime();
    let mode = rt
        .map(|r| r.mode_effective)
        .or_else(|| data.selected.as_ref().map(|m| m.mode_effective))
        .unwrap_or(crate::derive::vm::VmExecMode::Functional);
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
            rt.map(|r| r.state.label().to_string())
                .or_else(|| data.selected.as_ref().map(|m| m.status.clone()))
                .unwrap_or_else(|| "not started".to_string()),
        ))
        .child(common::kv(
            "cycles",
            rt.map(|r| r.cycles.to_string())
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "instructions",
            rt.map(|r| r.instructions.to_string())
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv("mode", mode.badge()))
        .child(common::kv("akurasi", mode.accuracy()))
        .child(common::kv(
            "warnings",
            rt.map(|r| {
                r.events
                    .iter()
                    .filter(|e| e.contains("fault") || e.contains("error"))
                    .count()
                    .to_string()
            })
            .unwrap_or_else(|| "0".to_string()),
        ))
        .child(common::kv("uptime", "— (frekuensi clock tidak diketahui)"))
        .child(common::kv("source rev", format!("r{}", session.source_rev)))
        .into_any_element()
}
