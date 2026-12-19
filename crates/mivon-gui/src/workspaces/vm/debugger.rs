//! 48 — Hardware Debugger: register, memory hex, interrupt, bus trace.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_machine, scroll_body, small_button, toolbar};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    let Some(sel) = &data.selected else {
        return no_machine(PageId::VmHardwareDebugger);
    };
    let rt = state.vm_active_runtime();
    let tab = state.vm_debug_tab;

    let mut tabs = div().flex().flex_row().items_center().gap(px(theme::SP1));
    for t in crate::derive::vm::VmDebugTab::ALL {
        let active = t == tab;
        tabs = tabs.child(
            div()
                .px(px(theme::SP2))
                .py(px(3.0))
                .rounded_lg()
                .bg(if active {
                    theme::accent_soft()
                } else {
                    theme::card()
                })
                .border_1()
                .border_color(if active {
                    theme::accent()
                } else {
                    theme::border()
                })
                .text_color(if active {
                    theme::accent()
                } else {
                    theme::text_muted()
                })
                .text_size(px(theme::FONT_XS))
                .child(t.label())
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.state_mut().vm_debug_tab = t;
                        cx.notify();
                    }),
                ),
        );
    }

    let mem_addr = state
        .vm_mem_addr
        .or_else(|| rt.map(|r| r.pc))
        .or(sel.ram_base)
        .unwrap_or(0);
    let go_pc = small_button("Go to PC".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(move |this, _, _, cx| {
            let pc = this.state_mut().vm_active_runtime().map(|r| r.pc);
            if let Some(pc) = pc {
                let s = this.state_mut();
                s.vm_debug_tab = crate::derive::vm::VmDebugTab::Memory;
                s.vm_mem_addr = Some(pc);
            }
            cx.notify();
        }),
    );
    let set_bp = small_button(format!(
        "Set breakpoint @ {}",
        crate::derive::vm::hex_addr(rt.map(|r| r.pc).unwrap_or(mem_addr))
    ))
    .on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(move |this, _, _, cx| {
            let pc = this
                .state_mut()
                .vm_active_runtime()
                .map(|r| r.pc)
                .unwrap_or(mem_addr);
            let spec = format!("0x{:x}", pc);
            {
                let s = this.state_mut();
                s.add_breakpoint(&spec);
            }
            this.log(format!("🔖 Breakpoint ditambahkan @ {}", spec));
            cx.notify();
        }),
    );

    let content: AnyElement = match tab {
        crate::derive::vm::VmDebugTab::Registers => {
            let mut rows = div().flex().flex_col();
            for i in 0..32 {
                let name = format!("x{}", i);
                let selected = state.selected_row == Some(SelectedRow::VmRegister(name.clone()));
                let n = name.clone();
                let mut row = if selected {
                    table::selected_row()
                } else {
                    table::body_row()
                };
                row = row.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.select_row(SelectedRow::VmRegister(n.clone()));
                        cx.notify();
                    }),
                );
                let val = rt
                    .map(|r| format!("0x{:08x}", r.regs[i]))
                    .unwrap_or_else(|| "—".to_string());
                rows = rows.child(
                    row.child(common::col(name, 80.0))
                        .child(common::col(val, 140.0))
                        .child(common::col(format!("x{}", i), 60.0)),
                );
            }
            div()
                .flex()
                .flex_col()
                .child(
                    table::header_row()
                        .child(common::col("Reg", 80.0))
                        .child(common::col("Value", 140.0))
                        .child(common::col("Alias", 60.0)),
                )
                .child(rows)
                .into_any_element()
        }
        crate::derive::vm::VmDebugTab::Memory => {
            let lines = match rt {
                Some(rt) => {
                    let dump = rt.hex_dump(mem_addr, 16);
                    if dump.is_empty() {
                        vec![format!(
                            "Alamat {} tidak berada di region memori yang termap",
                            crate::derive::vm::hex_addr(mem_addr)
                        )]
                    } else {
                        dump
                    }
                }
                None => vec!["VM belum berjalan — Start dulu untuk membaca memori".to_string()],
            };
            let mut body = div().flex().flex_col().gap(px(theme::SP1)).child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child(format!(
                        "Memory @ {}",
                        crate::derive::vm::hex_addr(mem_addr)
                    )),
            );
            for line in lines {
                body = body.child(common::mono(line));
            }
            body.into_any_element()
        }
        crate::derive::vm::VmDebugTab::Interrupts => {
            let rt_devices = rt.map(|r| r.runtime_devices.as_slice()).unwrap_or(&[]);
            let irq_devices: Vec<&crate::derive::vm::VmDeviceRow> = data
                .hardware
                .devices
                .iter()
                .filter(|d| d.irq.is_some())
                .collect();
            if !rt_devices.is_empty() {
                let mut rows = div().flex().flex_col();
                for d in rt_devices {
                    rows = rows.child(
                        table::body_row()
                            .child(common::col(
                                d.irq.map(|i| i.to_string()).unwrap_or_else(|| "—".into()),
                                48.0,
                            ))
                            .child(common::col(d.name.clone(), 100.0))
                            .child(common::col(d.kind.clone(), 90.0))
                            .child(common::col(if d.irq_pending { "yes" } else { "no" }, 64.0))
                            .child(common::col(format!("{} / {}", d.reads, d.writes), 88.0))
                            .child(common::flex_cell(d.detail.clone())),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("IRQ", 48.0))
                            .child(common::col("Device", 100.0))
                            .child(common::col("Type", 90.0))
                            .child(common::col("Pending", 64.0))
                            .child(common::col("R / W", 88.0))
                            .child(common::flex_cell("Detail")),
                    )
                    .child(rows)
                    .child(
                        div()
                            .pt(px(theme::SP2))
                            .text_color(theme::text_dim())
                            .text_size(px(theme::FONT_XS))
                            .child(format!(
                                "Garis IRQ device MMIO: CLINT timer=7/soft=3; UART→PLIC src 10, \
                                 block→PLIC src 1, PLIC→external=11 · rising-edge total: {}",
                                rt.map(|r| r.interrupts).unwrap_or(0)
                            )),
                    )
                    .into_any_element()
            } else if irq_devices.is_empty() {
                common::empty_state(
                    "Tidak ada device MMIO runtime / IRQ teranotasi di MHIR — Start VM dulu",
                )
                .into_any_element()
            } else {
                let mut rows = div().flex().flex_col();
                for d in irq_devices {
                    rows = rows.child(
                        table::body_row()
                            .child(common::col(
                                d.irq.map(|i| i.to_string()).unwrap_or_else(|| "—".into()),
                                48.0,
                            ))
                            .child(common::col(d.name.clone(), 120.0))
                            .child(common::col(d.kind.clone(), 100.0))
                            .child(common::col("—", 72.0))
                            .child(common::col("—", 56.0)),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("IRQ", 48.0))
                            .child(common::col("Device", 120.0))
                            .child(common::col("Type", 100.0))
                            .child(common::col("Pending", 72.0))
                            .child(common::col("Count", 56.0)),
                    )
                    .child(rows)
                    .child(
                        div()
                            .pt(px(theme::SP2))
                            .text_color(theme::text_dim())
                            .text_size(px(theme::FONT_XS))
                            .child("VM belum berjalan — level IRQ device runtime belum tersedia."),
                    )
                    .into_any_element()
            }
        }
        crate::derive::vm::VmDebugTab::BusTrace => {
            let txs = rt.map(|r| r.transactions()).unwrap_or_default();
            if txs.is_empty() {
                common::empty_state(
                    "Belum ada transaksi bus — jalankan VM (Start/Step) untuk merekam",
                )
                .into_any_element()
            } else {
                let start = txs.len().saturating_sub(150);
                let mut rows = div().flex().flex_col();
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
                    rows = rows.child(
                        row.child(common::col(format!("#{}", t.seq), 56.0))
                            .child(common::col(kind, 56.0))
                            .child(common::col(crate::derive::vm::hex_addr(t.addr), 110.0))
                            .child(common::col(format!("{} B", t.size), 48.0))
                            .child(common::col(format!("0x{:x}", t.value), 100.0)),
                    );
                }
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
                    .child(rows)
                    .into_any_element()
            }
        }
    };

    let mut extra = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .child(tabs);
    if matches!(
        tab,
        crate::derive::vm::VmDebugTab::Memory | crate::derive::vm::VmDebugTab::Registers
    ) {
        extra = extra.child(go_pc).child(set_bp);
    }

    common::page(
        PageId::VmHardwareDebugger,
        format!("{} · {}", sel.name, tab.label()),
    )
    .child(toolbar(
        format!(
            "{} breakpoint · {} transaksi",
            state.breakpoints.len(),
            rt.map(|r| r.transactions().len()).unwrap_or(0)
        ),
        extra,
    ))
    .child(
        scroll_body("vm-debugger-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(tab.label(), content))
            .child(if state.breakpoints.is_empty() {
                div().into_any_element()
            } else {
                let mut bps = div().flex().flex_col().gap(px(1.0));
                for bp in state.breakpoints.iter().rev().take(12) {
                    bps = bps.child(common::mono(format!("• {}", bp)));
                }
                common::card("Breakpoints", bps).into_any_element()
            }),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let rt = state.vm_active_runtime();
    if let Some(SelectedRow::VmRegister(name)) = &state.selected_row {
        let idx = name
            .trim_start_matches('x')
            .parse::<usize>()
            .ok()
            .filter(|i| *i < 32);
        if let Some(i) = idx {
            let val = rt
                .map(|r| format!("0x{:08x}", r.regs[i]))
                .unwrap_or_else(|| "—".to_string());
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Register: {}", name)),
                )
                .child(common::kv("value", val))
                .child(common::kv("index", i.to_string()))
                .into_any_element();
        }
    }
    if let Some(SelectedRow::VmBusTransaction(idx)) = &state.selected_row {
        if let Some(rt) = rt {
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
                    .child(common::kv("value", format!("0x{:x}", t.value)))
                    .child(common::kv("size", format!("{} byte", t.size)))
                    .child(common::kv(
                        "region",
                        rt.region_at(t.addr).unwrap_or_else(|| "—".to_string()),
                    ))
                    .into_any_element();
            }
        }
    }
    if state.vm_debug_tab == crate::derive::vm::VmDebugTab::Memory {
        let addr = state
            .vm_mem_addr
            .or_else(|| rt.map(|r| r.pc))
            .or_else(|| state.vm_data.selected.as_ref().and_then(|m| m.ram_base))
            .unwrap_or(0);
        let value = rt
            .and_then(|r| r.read_bytes(addr, 4))
            .map(|b| {
                let mut arr = [0u8; 4];
                arr.copy_from_slice(&b[..4.min(b.len())]);
                format!("0x{:08x}", u32::from_le_bytes(arr))
            })
            .unwrap_or_else(|| "—".to_string());
        let region = rt
            .and_then(|r| r.region_at(addr))
            .unwrap_or_else(|| "—".to_string());
        return div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(
                div()
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_SM))
                    .child(format!("Address: {}", crate::derive::vm::hex_addr(addr))),
            )
            .child(common::kv("value", value))
            .child(common::kv("region", region))
            .child(common::kv("written by", "—"))
            .into_any_element();
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Hardware Debugger"),
        )
        .child(common::kv(
            "pc",
            rt.map(|r| crate::derive::vm::hex_addr(r.pc))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "state",
            rt.map(|r| r.state.label().to_string())
                .unwrap_or_else(|| "stopped".to_string()),
        ))
        .child(common::kv(
            "cycles",
            rt.map(|r| r.cycles.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "breakpoints",
            state.breakpoints.len().to_string(),
        ))
        .into_any_element()
}
