//! 47 — Runtime Monitor: kontrol runtime + badge mode/akurasi + register live.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;

use super::super::common;
use super::{accuracy_label, badge, button, no_machine, scroll_body, toolbar};

fn controls(mode: crate::derive::vm::VmExecMode, cx: &mut Context<MivonApp>) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .child(button("▶ Start", cx, |app| app.vm_start()))
        .child(button("⏸ Pause", cx, |app| app.vm_pause()))
        .child(button("⏭ Step", cx, |app| app.vm_step()))
        .child(button("⟲ Reset", cx, |app| app.vm_reset()))
        .child(badge(mode))
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    let Some(sel) = &data.selected else {
        return no_machine(PageId::VmRuntimeMonitor);
    };
    let rt = state.vm_active_runtime();
    let mode = rt.map(|r| r.mode_effective).unwrap_or(sel.mode_effective);

    let body: AnyElement = if let Some(rt) = rt {
        let mut reg_grid = div().flex().flex_col().gap(px(2.0));
        for row_idx in 0..8 {
            let mut line = div().flex().flex_row().gap(px(theme::SP3));
            for col in 0..4 {
                let i = row_idx * 4 + col;
                line = line.child(
                    div()
                        .w(px(120.0))
                        .flex_shrink_0()
                        .text_color(theme::text_muted())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("x{:<2} = 0x{:08x}", i, rt.regs[i])),
                );
            }
            reg_grid = reg_grid.child(line);
        }
        let console_body = if rt.console.is_empty() {
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("(tidak ada output console)")
        } else {
            let mut c = div().flex().flex_col().gap(px(1.0));
            for line in rt.console.lines().take(60) {
                c = c.child(common::mono(line.to_string()));
            }
            c
        };
        let mut events = div().flex().flex_col().gap(px(1.0));
        if rt.events.is_empty() {
            events = events.child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_SM))
                    .child("Belum ada event runtime"),
            );
        } else {
            for ev in rt.events.iter().rev().take(12) {
                events = events.child(common::mono(format!("• {}", ev)));
            }
        }
        scroll_body("vm-runtime-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "CPU register",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(theme::SP3))
                            .text_color(theme::text_dim())
                            .text_size(px(theme::FONT_XS))
                            .child(format!("PC = {}", crate::derive::vm::hex_addr(rt.pc)))
                            .child(format!("SP = {}", crate::derive::vm::hex_addr(rt.regs[2])))
                            .child(format!("isa = {}", rt.isa)),
                    )
                    .child(reg_grid),
            ))
            .child(common::card("Console", console_body))
            .child(common::card("Recent events", events))
            .into_any_element()
    } else {
        common::page(
            PageId::VmRuntimeMonitor,
            format!("{} · belum berjalan", sel.name),
        )
        .child(toolbar(accuracy_label(mode), controls(mode, cx)))
        .child(common::empty_state("VM berhenti — Start untuk menjalankan"))
        .into_any_element()
    };

    if rt.is_some() {
        let note = if sel.mode_config != mode {
            format!(
                "Konfigurasi meminta {}; runtime interpreter = {} (tidak diklaim cycle-accurate).",
                sel.mode_config.badge(),
                mode.badge()
            )
        } else {
            format!("Kontrak akurasi: {}", mode.accuracy())
        };
        common::page(
            PageId::VmRuntimeMonitor,
            format!("{} · {} cyc", sel.name, rt.map(|r| r.cycles).unwrap_or(0)),
        )
        .child(toolbar(accuracy_label(mode), controls(mode, cx)))
        .child(
            div()
                .flex_shrink_0()
                .px(px(theme::SP3))
                .pb(px(theme::SP2))
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(note),
        )
        .child(body)
        .into_any_element()
    } else {
        body
    }
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let data = &state.vm_data;
    let Some(sel) = &data.selected else {
        return div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(common::kv("VM", "—"))
            .into_any_element();
    };
    let rt = state.vm_active_runtime();
    let mode = rt.map(|r| r.mode_effective).unwrap_or(sel.mode_effective);
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(format!("VM: {}", sel.name)),
        )
        .child(common::kv(
            "pc",
            rt.map(|r| crate::derive::vm::hex_addr(r.pc))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "sp",
            rt.map(|r| crate::derive::vm::hex_addr(r.regs[2]))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "cycles",
            rt.map(|r| r.cycles.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "instructions",
            rt.map(|r| r.instructions.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "interrupts",
            rt.map(|r| r.interrupts.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "state",
            rt.map(|r| r.state.label().to_string())
                .unwrap_or_else(|| "stopped".to_string()),
        ))
        .child(common::kv("mode", mode.badge()))
        .child(common::kv("akurasi", mode.accuracy()))
        .child(common::kv("configured", sel.mode_config.badge()))
        .child(common::kv(
            "boot",
            rt.and_then(|r| r.boot_path.as_ref())
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "halting",
            if rt.map(|r| r.halted).unwrap_or(false) {
                rt.and_then(|r| r.halt_reason.clone())
                    .unwrap_or_else(|| "yes".into())
            } else {
                "no".to_string()
            },
        ))
        .into_any_element()
}
