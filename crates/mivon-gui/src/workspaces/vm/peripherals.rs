//! 41 — Peripheral Manager: device dari MHIR + override machine.toml.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_design, scroll_body, toolbar};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    if !data.hardware.has_design {
        return no_design(PageId::VmPeripheralManager);
    }
    let devices = &data.hardware.devices;
    let rt_devices = state
        .vm_active_runtime()
        .map(|r| r.runtime_devices.as_slice())
        .unwrap_or(&[]);
    let mut rows = div().flex().flex_col();
    if devices.is_empty() {
        rows = rows.child(common::empty_state(
            "Tidak ada device terdeteksi di MHIR — instance/sub-module RTL belum ada",
        ));
    } else {
        for d in devices {
            let live = crate::derive::vm_devices::find_runtime_device(rt_devices, d.base, &d.kind);
            let live_state = live
                .map(|l| l.state.clone())
                .unwrap_or_else(|| d.state.clone());
            let selected = state.selected_row == Some(SelectedRow::VmDevice(d.name.clone()));
            let name = d.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::VmDevice(name.clone()));
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::col(d.name.clone(), 120.0))
                    .child(common::col(d.kind.clone(), 100.0))
                    .child(common::col(
                        d.base
                            .map(crate::derive::vm::hex_addr)
                            .unwrap_or_else(|| "—".to_string()),
                        110.0,
                    ))
                    .child(common::col(
                        d.irq
                            .map(|i| i.to_string())
                            .unwrap_or_else(|| "—".to_string()),
                        52.0,
                    ))
                    .child(common::col(live_state, 76.0))
                    .child(common::flex_cell(d.module.clone())),
            );
        }
    }

    common::page(
        PageId::VmPeripheralManager,
        format!("{} device · {}", devices.len(), super::selected_name(state)),
    )
    .child(toolbar(
        "Sumber: MHIR + machine.toml; state live dari device MMIO interpreter RISC-V (UART 0x10000000 · CLINT 0x02000000 · PLIC 0x0C000000 · block 0x10010000)",
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child("Peripheral Manager"),
            ),
    ))
    .child(
        scroll_body("vm-periph-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Devices",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Device", 120.0))
                            .child(common::col("Type", 100.0))
                            .child(common::col("Base", 110.0))
                            .child(common::col("IRQ", 52.0))
                            .child(common::col("State", 76.0))
                            .child(common::flex_cell("Module")),
                    )
                    .child(rows),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Tambah/hapus device dilakukan lewat RTL (instance + anotasi mivon_region/irq) \
                         atau [[devices]] di machine.toml.",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::VmDevice(name)) = &state.selected_row {
        if let Some(d) = state
            .vm_data
            .hardware
            .devices
            .iter()
            .find(|d| &d.name == name)
        {
            let ports = if d.ports.is_empty() {
                "—".to_string()
            } else {
                d.ports
                    .iter()
                    .take(12)
                    .map(|(n, dir, w)| format!("{} [{} {}]", n, dir, w))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let rt_devices = state
                .vm_active_runtime()
                .map(|r| r.runtime_devices.as_slice())
                .unwrap_or(&[]);
            let live = crate::derive::vm_devices::find_runtime_device(rt_devices, d.base, &d.kind);
            let mut col = div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Device: {}", d.name)),
                )
                .child(common::kv("type", d.kind.clone()))
                .child(common::kv("module", d.module.clone()))
                .child(common::kv(
                    "base",
                    d.base
                        .map(crate::derive::vm::hex_addr)
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv(
                    "size",
                    d.size
                        .map(crate::derive::vm::fmt_size)
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv(
                    "irq",
                    d.irq
                        .map(|i| i.to_string())
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv("state", d.state.clone()))
                .child(common::kv("source", d.source.clone()))
                .child(common::kv("back-pointer", d.back.clone()))
                .child(common::kv("ports", ports));
            match live {
                Some(l) => {
                    col = col
                        .child(common::kv("runtime", "live"))
                        .child(common::kv("runtime kind", l.kind.clone()))
                        .child(common::kv("runtime state", l.state.clone()))
                        .child(common::kv(
                            "irq pending",
                            if l.irq_pending { "yes" } else { "no" },
                        ))
                        .child(common::kv(
                            "reads / writes",
                            format!("{} / {}", l.reads, l.writes),
                        ))
                        .child(common::kv("detail", l.detail.clone()));
                }
                None => {
                    col = col.child(
                        div()
                            .text_color(theme::text_dim())
                            .text_size(px(theme::FONT_XS))
                            .child(
                                "Device ini belum punya model MMIO di interpreter \
                                 (model standar: UART 16550, CLINT, PLIC, block).",
                            ),
                    );
                }
            }
            return col.into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Peripherals"),
        )
        .child(common::kv(
            "devices",
            state.vm_data.hardware.devices.len().to_string(),
        ))
        .child(common::kv(
            "mapped",
            state
                .vm_data
                .hardware
                .devices
                .iter()
                .filter(|d| d.base.is_some())
                .count()
                .to_string(),
        ))
        .into_any_element()
}
