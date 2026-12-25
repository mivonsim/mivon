//! 37 — Hardware Profile: konfigurasi hardware virtual + provenance.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_design, scroll_body, toolbar};

pub fn render(state: &GuiState, _cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    if !data.hardware.has_design {
        return no_design(PageId::VmHardwareProfile);
    }
    let hw = &data.hardware;
    let sel = data.selected.as_ref();

    let cpu_val = hw
        .cpu
        .as_ref()
        .map(|c| format!("{} ({})", c.isa, c.width))
        .or_else(|| sel.map(|m| m.architecture.clone()))
        .unwrap_or_else(|| "—".to_string());
    let cpu_src = if hw.cpu.is_some() {
        format!(
            "RTL: {}",
            hw.cpu
                .as_ref()
                .map(|c| c.module.clone())
                .unwrap_or_default()
        )
    } else if sel.is_some() {
        "machine.toml".to_string()
    } else {
        "—".to_string()
    };

    let ram_mhir = hw.memories.iter().find(|m| m.kind == "RAM");
    let (ram_val, ram_src) = if let Some(m) = sel {
        if let (Some(b), Some(s)) = (m.ram_base, m.ram_size) {
            (
                format!(
                    "{} @ {}",
                    crate::derive::vm::fmt_size(s),
                    crate::derive::vm::hex_addr(b)
                ),
                "machine.toml".to_string(),
            )
        } else if let Some(mem) = ram_mhir {
            (
                format!(
                    "{} @ {}",
                    mem.size
                        .map(crate::derive::vm::fmt_size)
                        .unwrap_or_else(|| "—".into()),
                    mem.base
                        .map(crate::derive::vm::hex_addr)
                        .unwrap_or_else(|| "—".into())
                ),
                "RTL (MHIR)".to_string(),
            )
        } else {
            ("—".to_string(), "—".to_string())
        }
    } else if let Some(mem) = ram_mhir {
        (
            format!(
                "{} @ {}",
                mem.size
                    .map(crate::derive::vm::fmt_size)
                    .unwrap_or_else(|| "—".into()),
                mem.base
                    .map(crate::derive::vm::hex_addr)
                    .unwrap_or_else(|| "—".into())
            ),
            "RTL (MHIR)".to_string(),
        )
    } else {
        ("—".to_string(), "—".to_string())
    };

    let rom_val = sel
        .and_then(|m| m.rom_size)
        .map(crate::derive::vm::fmt_size)
        .or_else(|| {
            hw.memories
                .iter()
                .find(|m| m.kind == "ROM")
                .and_then(|m| m.size)
                .map(crate::derive::vm::fmt_size)
        })
        .unwrap_or_else(|| "—".to_string());
    let rom_src = if sel.and_then(|m| m.rom_size).is_some() {
        "machine.toml"
    } else if hw.memories.iter().any(|m| m.kind == "ROM") {
        "RTL (MHIR)"
    } else {
        "—"
    };
    let devices_val = if hw.devices.is_empty() {
        "—".to_string()
    } else {
        hw.devices
            .iter()
            .take(6)
            .map(|d| d.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let clock_val = hw
        .clocks
        .first()
        .map(|c| format!("{} · {}", c.name, c.freq))
        .unwrap_or_else(|| "—".to_string());
    let reset_val = hw
        .resets
        .first()
        .map(|r| format!("{} ({})", r.signal, r.polarity))
        .unwrap_or_else(|| "—".to_string());

    let fields: Vec<(&str, String, String)> = vec![
        ("CPU", cpu_val, cpu_src),
        ("RAM", ram_val, ram_src),
        ("ROM", rom_val, rom_src.to_string()),
        (
            "Bus",
            if hw.memories.iter().any(|m| m.kind == "MMIO") {
                "memory + MMIO".to_string()
            } else if !hw.memories.is_empty() {
                "memory".to_string()
            } else {
                "—".to_string()
            },
            "dari memory map RTL".to_string(),
        ),
        ("Devices", devices_val, "RTL (MHIR)".to_string()),
        ("Clock", clock_val, "RTL (MHIR)".to_string()),
        ("Reset", reset_val, "RTL (MHIR)".to_string()),
    ];

    let mut rows = div().flex().flex_col();
    for (idx, (field, value, source)) in fields.iter().enumerate() {
        let mut row = table::body_row();
        if idx % 2 == 0 {
            row = row.bg(theme::bg());
        }
        rows = rows.child(
            row.child(common::col(*field, 90.0))
                .child(common::flex_cell(value.clone()))
                .child(common::col(source.clone(), 180.0)),
        );
    }

    common::page(
        PageId::VmHardwareProfile,
        format!("top {} · sumber RTL elaborate", hw.top),
    )
    .child(toolbar(
        if let Some(sel) = sel {
            format!("Profile: {} · {}", sel.profile, sel.architecture)
        } else {
            "Profile: RTL-derived (belum ada instance VM)".to_string()
        },
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child(format!(
                        "Profile: {}",
                        sel.map(|m| m.profile.clone())
                            .unwrap_or_else(|| "riscv32-generic (RTL)".to_string())
                    )),
            ),
    ))
    .child(
        scroll_body("vm-hwprofile-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Hardware configuration",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Field", 90.0))
                            .child(common::flex_cell("Value"))
                            .child(common::col("Provenance", 180.0)),
                    )
                    .child(rows),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Setiap field menampilkan asal (RTL / machine.toml). \
                         Override dilakukan lewat machine.toml instance VM.",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let data = &state.vm_data;
    let hw = &data.hardware;
    let sel = data.selected.as_ref();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Profile summary"),
        )
        .child(common::kv(
            "source",
            format!(
                "RTL elaborate {}",
                if hw.top.is_empty() { "—" } else { &hw.top }
            ),
        ))
        .child(common::kv(
            "cpu",
            hw.cpu
                .as_ref()
                .map(|c| format!("{} ({})", c.isa, c.arch))
                .or_else(|| sel.map(|m| m.architecture.clone()))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "ram",
            sel.and_then(|m| m.ram_size)
                .or_else(|| {
                    hw.memories
                        .iter()
                        .find(|m| m.kind == "RAM")
                        .and_then(|m| m.size)
                })
                .map(crate::derive::vm::fmt_size)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "rom",
            sel.and_then(|m| m.rom_size)
                .or_else(|| {
                    hw.memories
                        .iter()
                        .find(|m| m.kind == "ROM")
                        .and_then(|m| m.size)
                })
                .map(crate::derive::vm::fmt_size)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("bus", "—"))
        .child(common::kv(
            "devices",
            hw.devices
                .iter()
                .map(|d| d.kind.clone())
                .collect::<Vec<_>>()
                .join(", "),
        ))
        .child(common::kv(
            "clock",
            hw.clocks
                .first()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "reset",
            hw.resets
                .first()
                .map(|r| r.signal.clone())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}
