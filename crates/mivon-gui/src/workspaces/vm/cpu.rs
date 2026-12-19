//! 38 — CPU Configuration: ISA/lebar/register dari model CPU RTL + live regs.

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
        return no_design(PageId::VmCpuConfiguration);
    }
    let hw = &data.hardware;
    let sel = data.selected.as_ref();
    let rt = state.vm_active_runtime();
    let cpu = hw.cpu.as_ref();

    let isa = cpu
        .map(|c| c.isa.clone())
        .unwrap_or_else(|| "—".to_string());
    let width = cpu
        .map(|c| format!("{}-bit", c.width))
        .unwrap_or_else(|| "—".to_string());
    let regs = cpu
        .map(|c| c.regs.to_string())
        .unwrap_or_else(|| "—".to_string());
    let pc_reset = rt
        .map(|r| r.entry)
        .or_else(|| {
            data.boot_images
                .get(state.vm_boot_selected)
                .or_else(|| data.boot_images.first())
                .and_then(|b| b.entry)
        })
        .or_else(|| sel.and_then(|m| m.ram_base))
        .map(crate::derive::vm::hex_addr)
        .unwrap_or_else(|| "—".to_string());
    let clock = hw
        .clocks
        .first()
        .map(|c| format!("{} (freq —)", c.name))
        .unwrap_or_else(|| "—".to_string());

    let rows = [
        ("ISA", isa.clone()),
        ("Width", width.clone()),
        ("Registers", regs.clone()),
        ("PC reset", pc_reset.clone()),
        ("Clock", clock.clone()),
        ("Pipeline", "interpreter (functional)".to_string()),
        (
            "Features",
            cpu.map(|c| c.features.clone())
                .unwrap_or_else(|| "—".to_string()),
        ),
    ];
    let mut cfg_rows = div().flex().flex_col();
    for (k, v) in rows {
        cfg_rows = cfg_rows.child(
            table::body_row()
                .child(common::col(k, 120.0))
                .child(common::flex_cell(v)),
        );
    }

    let reg_body = if let Some(rt) = rt {
        let mut grid = div().flex().flex_col().gap(px(2.0));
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
            grid = grid.child(line);
        }
        grid
    } else {
        div().flex().flex_col().gap(px(theme::SP1)).child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("VM belum berjalan — Start di Runtime Monitor untuk register live"),
        )
    };

    common::page(
        PageId::VmCpuConfiguration,
        format!(
            "{} · {}",
            cpu.map(|c| c.name.clone())
                .unwrap_or_else(|| "CPU RTL tidak ditemukan".into()),
            isa
        ),
    )
    .child(toolbar(
        format!(
            "CPU: {} ({})",
            cpu.map(|c| c.name.clone()).unwrap_or_else(|| "—".into()),
            cpu.map(|c| format!("RTL: {}", c.module))
                .unwrap_or_else(|| "—".into())
        ),
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child("CPU Configuration"),
            ),
    ))
    .child(
        scroll_body("vm-cpu-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "CPU",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Field", 120.0))
                            .child(common::flex_cell("Value")),
                    )
                    .child(cfg_rows),
            ))
            .child(common::card("Register file (live)", reg_body)),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let hw = &state.vm_data.hardware;
    let rt = state.vm_active_runtime();
    let cpu = hw.cpu.as_ref();
    let col = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(format!(
                    "CPU: {}",
                    cpu.map(|c| c.name.clone()).unwrap_or_else(|| "—".into())
                )),
        )
        .child(common::kv(
            "isa",
            cpu.map(|c| c.isa.clone()).unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "width",
            cpu.map(|c| format!("{}-bit", c.width))
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "regs",
            cpu.map(|c| c.regs.to_string())
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "pc reset",
            rt.map(|r| crate::derive::vm::hex_addr(r.entry))
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "pipeline",
            "1-stage (interpreter, functional)".to_string(),
        ))
        .child(common::kv(
            "features",
            cpu.map(|c| c.features.clone())
                .unwrap_or_else(|| "—".into()),
        ))
        .child(common::kv(
            "back-pointer",
            cpu.map(|c| c.back.clone()).unwrap_or_else(|| "—".into()),
        ));
    col.into_any_element()
}
