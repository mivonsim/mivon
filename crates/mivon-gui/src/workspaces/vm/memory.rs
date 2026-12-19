//! 39 — Memory Manager: RAM, ROM, MMIO, dan hex dump region.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_design, scroll_body, small_button, toolbar};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    let rows = crate::derive::vm::memory_rows_with_runtime(state);
    if rows.is_empty() {
        if !data.hardware.has_design {
            return no_design(PageId::VmMemoryManager);
        }
        return common::page(PageId::VmMemoryManager, "tidak ada region")
            .child(common::empty_state(
                "Belum ada region memori — tambahkan memory di RTL atau machine.toml",
            ))
            .into_any_element();
    }
    let rt = state.vm_active_runtime();
    let selected_name = match &state.selected_row {
        Some(SelectedRow::VmMemory(name)) => Some(name.clone()),
        _ => None,
    };
    let selected = selected_name
        .as_ref()
        .and_then(|n| rows.iter().find(|r| &r.name == n))
        .or_else(|| rows.iter().find(|r| r.kind == "RAM"))
        .or_else(|| rows.first());

    let mut body_rows = div().flex().flex_col();
    for r in &rows {
        let selected_row = selected_name.as_deref() == Some(r.name.as_str());
        let name = r.name.clone();
        let mut row = if selected_row {
            table::selected_row()
        } else {
            table::body_row()
        };
        row = row.on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.select_row(SelectedRow::VmMemory(name.clone()));
                cx.notify();
            }),
        );
        body_rows = body_rows.child(
            row.child(common::col(r.name.clone(), 120.0))
                .child(common::col(r.kind.clone(), 56.0))
                .child(common::col(
                    r.base
                        .map(crate::derive::vm::hex_addr)
                        .unwrap_or_else(|| "—".to_string()),
                    110.0,
                ))
                .child(common::col(
                    r.size
                        .map(crate::derive::vm::fmt_size)
                        .unwrap_or_else(|| "—".to_string()),
                    84.0,
                ))
                .child(common::col(
                    r.used
                        .map(crate::derive::vm::fmt_size)
                        .unwrap_or_else(|| "—".to_string()),
                    84.0,
                ))
                .child(common::flex_cell(r.source.clone())),
        );
    }

    let (hex_title, hex_lines) = match selected {
        Some(r) => {
            let title = format!(
                "Hex view — {} @ {}",
                r.name,
                r.base
                    .map(crate::derive::vm::hex_addr)
                    .unwrap_or_else(|| "—".to_string())
            );
            let lines = match (rt, r.base, r.kind.as_str()) {
                (Some(rt), Some(base), kind) if kind != "MMIO" => rt.hex_dump(base, 12),
                (Some(_), Some(_), _) => vec![
                    "MMIO region — tidak ada backing memori (device model belum terhubung)"
                        .to_string(),
                ],
                (None, _, _) => vec![
                    "Jalankan VM dulu (Start di Runtime Monitor) untuk melihat isi memori"
                        .to_string(),
                ],
                (_, None, _) => vec!["Region belum memiliki base address".to_string()],
            };
            (title, lines)
        }
        None => (
            "Hex view".to_string(),
            vec!["Tidak ada region terpilih".to_string()],
        ),
    };
    let mut hex_body = div().flex().flex_col().gap(px(1.0));
    for line in hex_lines {
        hex_body = hex_body.child(common::mono(line));
    }

    let open_debugger = selected.and_then(|r| r.base).map(|base| {
        small_button("Open in Debugger".to_string()).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                let s = this.state_mut();
                s.vm_debug_tab = crate::derive::vm::VmDebugTab::Memory;
                s.vm_mem_addr = Some(base);
                this.navigate(PageId::VmHardwareDebugger);
                cx.notify();
            }),
        )
    });

    let mut extra = div().flex().flex_row().items_center().gap(px(theme::SP2));
    if let Some(btn) = open_debugger {
        extra = extra.child(btn);
    }

    common::page(
        PageId::VmMemoryManager,
        format!("{} region · {}", rows.len(), super::selected_name(state)),
    )
    .child(toolbar(
        "Sumber: machine.toml + MHIR address_map/device",
        extra,
    ))
    .child(
        scroll_body("vm-memory-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Memory map",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Region", 120.0))
                            .child(common::col("Type", 56.0))
                            .child(common::col("Base", 110.0))
                            .child(common::col("Size", 84.0))
                            .child(common::col("Used", 84.0))
                            .child(common::flex_cell("Source")),
                    )
                    .child(body_rows),
            ))
            .child(common::card(hex_title, hex_body)),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let rows = crate::derive::vm::memory_rows_with_runtime(state);
    let selected = match &state.selected_row {
        Some(SelectedRow::VmMemory(name)) => rows.iter().find(|r| &r.name == name),
        _ => rows
            .iter()
            .find(|r| r.kind == "RAM")
            .or_else(|| rows.first()),
    };
    let Some(r) = selected else {
        return div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(common::kv("Region", "—"))
            .into_any_element();
    };
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(format!("Region: {}", r.name)),
        )
        .child(common::kv(
            "base",
            r.base
                .map(crate::derive::vm::hex_addr)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "size",
            r.size
                .map(crate::derive::vm::fmt_size)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("type", r.kind.clone()))
        .child(common::kv(
            "used",
            r.used
                .map(crate::derive::vm::fmt_size)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("attributes", r.attr.clone()))
        .child(common::kv("source", r.source.clone()))
        .child(common::kv("back-pointer", r.back.clone()))
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child("Dump hex ditampilkan di canvas; ganti VM/boot lewat halaman terkait."),
        )
        .into_any_element()
}
