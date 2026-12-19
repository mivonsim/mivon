//! 40 — Bus & Interconnect: master–slave, transaksi nyata dari runtime.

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
        return no_design(PageId::VmBusInterconnect);
    }
    let rt = state.vm_active_runtime();
    let txs = rt.map(|r| r.transactions()).unwrap_or_default();
    let master = data
        .hardware
        .cpu
        .as_ref()
        .map(|c| c.name.clone())
        .unwrap_or_else(|| "cpu".to_string());
    let memories = crate::derive::vm::memory_rows_with_runtime(state);
    let slaves: Vec<&crate::derive::vm::VmMemoryRow> = memories
        .iter()
        .filter(|m| m.base.is_some() && m.size.is_some())
        .collect();

    let mut rows = div().flex().flex_col();
    if slaves.is_empty() {
        rows = rows.child(common::empty_state(
            "Tidak ada slave bus — belum ada memory map / device ber-alamat",
        ));
    } else {
        for s in &slaves {
            let base = s.base.unwrap_or(0);
            let size = s.size.unwrap_or(0);
            let count = txs
                .iter()
                .filter(|t| t.addr >= base && t.addr < base.saturating_add(size))
                .count();
            let selected = state.selected_row == Some(SelectedRow::VmBusSlave(s.name.clone()));
            let name = s.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::VmBusSlave(name.clone()));
                    cx.notify();
                }),
            );
            let proto = match s.kind.as_str() {
                "RAM" => "memory",
                "ROM" => "memory",
                _ => "MMIO",
            };
            rows = rows.child(
                row.child(common::col(master.clone(), 110.0))
                    .child(common::col(s.name.clone(), 120.0))
                    .child(common::col(proto, 64.0))
                    .child(common::col(crate::derive::vm::hex_addr(base), 110.0))
                    .child(common::col(crate::derive::vm::fmt_size(size), 80.0))
                    .child(common::col(count.to_string(), 64.0)),
            );
        }
    }

    let start = txs.len().saturating_sub(120);
    let mut tx_rows = div().flex().flex_col();
    if txs.is_empty() {
        tx_rows = tx_rows.child(
            div()
                .py(px(theme::SP3))
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Belum ada transaksi — jalankan VM (Start) untuk merekam akses bus"),
        );
    } else {
        for (idx, t) in txs.iter().enumerate().skip(start) {
            let selected = state.selected_row == Some(SelectedRow::VmBusTransaction(idx));
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::VmBusTransaction(idx));
                    cx.notify();
                }),
            );
            let kind = match t.kind {
                mivon_vm::transaction::TransactionKind::Read => "read",
                mivon_vm::transaction::TransactionKind::Write => "write",
            };
            tx_rows = tx_rows.child(
                row.child(common::col(format!("#{}", t.seq), 56.0))
                    .child(common::col(kind, 56.0))
                    .child(common::col(crate::derive::vm::hex_addr(t.addr), 110.0))
                    .child(common::col(format!("{} B", t.size), 48.0))
                    .child(common::col(format!("0x{:x}", t.value), 100.0)),
            );
        }
    }

    common::page(
        PageId::VmBusInterconnect,
        format!("{} slave · {} transaksi", slaves.len(), txs.len()),
    )
    .child(toolbar(
        "Transaksi nyata dari MemoryMap runtime (recording aktif saat VM dibangun)",
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child(format!("Master: {}", master)),
            ),
    ))
    .child(
        scroll_body("vm-bus-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Master–slave",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Master", 110.0))
                            .child(common::col("Slave", 120.0))
                            .child(common::col("Proto", 64.0))
                            .child(common::col("Base", 110.0))
                            .child(common::col("Size", 80.0))
                            .child(common::col("Trans", 64.0)),
                    )
                    .child(rows),
            ))
            .child(common::card(
                "Transactions",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Seq", 56.0))
                            .child(common::col("Type", 56.0))
                            .child(common::col("Addr", 110.0))
                            .child(common::col("Size", 48.0))
                            .child(common::col("Data", 100.0)),
                    )
                    .child(tx_rows),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Protokol bus (AXI/AHB/APB) belum diekstrak dari RTL; kolom Proto \
                         menampilkan jalur akses nyata (memory/MMIO).",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::VmBusTransaction(idx)) = &state.selected_row {
        if let Some(rt) = state.vm_active_runtime() {
            if let Some(t) = rt.transactions().get(*idx) {
                let kind = match t.kind {
                    mivon_vm::transaction::TransactionKind::Read => "read",
                    mivon_vm::transaction::TransactionKind::Write => "write",
                };
                return div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(
                        div()
                            .text_color(theme::text())
                            .text_size(px(theme::FONT_SM))
                            .child(format!("Transaction #{}", t.seq)),
                    )
                    .child(common::kv("type", kind))
                    .child(common::kv("addr", crate::derive::vm::hex_addr(t.addr)))
                    .child(common::kv("data", format!("0x{:x}", t.value)))
                    .child(common::kv("size", format!("{} byte", t.size)))
                    .child(common::kv(
                        "region",
                        rt.region_at(t.addr).unwrap_or_else(|| "—".to_string()),
                    ))
                    .into_any_element();
            }
        }
    }
    if let Some(SelectedRow::VmBusSlave(name)) = &state.selected_row {
        let memories = crate::derive::vm::memory_rows_with_runtime(state);
        if let Some(s) = memories.iter().find(|m| &m.name == name) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Slave: {}", s.name)),
                )
                .child(common::kv("type", s.kind.clone()))
                .child(common::kv(
                    "base",
                    s.base
                        .map(crate::derive::vm::hex_addr)
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv(
                    "size",
                    s.size
                        .map(crate::derive::vm::fmt_size)
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv("source", s.source.clone()))
                .into_any_element();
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
                .child("Bus & Interconnect"),
        )
        .child(common::kv(
            "master",
            state
                .vm_data
                .hardware
                .cpu
                .as_ref()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| "cpu".to_string()),
        ))
        .child(common::kv(
            "transaksi",
            state
                .vm_active_runtime()
                .map(|r| r.transactions().len().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}
