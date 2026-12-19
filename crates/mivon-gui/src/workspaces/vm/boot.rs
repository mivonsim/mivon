//! 44 — Boot Manager: sumber boot, load address, entry point, boot stages.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{boot_stages, button, no_machine, scroll_body, toolbar};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    if data.selected.is_none() {
        return no_machine(PageId::VmBootManager);
    }
    let images = &data.boot_images;
    let selected_idx = if state.vm_boot_selected < images.len() {
        state.vm_boot_selected
    } else {
        0
    };

    let mut image_rows = div().flex().flex_col();
    if images.is_empty() {
        image_rows = image_rows.child(common::empty_state(
            "Belum ada boot image — letakkan file .elf/.bin di project atau set firmware di machine.toml",
        ));
    } else {
        for (idx, b) in images.iter().enumerate() {
            let selected = state.selected_row == Some(SelectedRow::VmBootImage(idx));
            let path = b.path.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    let s = this.state_mut();
                    s.vm_boot_selected = idx;
                    s.selected_row = Some(SelectedRow::VmBootImage(idx));
                    s.vm_runtime = None;
                    cx.notify();
                }),
            );
            image_rows = image_rows.child(
                row.child(common::col(b.name.clone(), 140.0))
                    .child(common::col(b.kind.clone(), 64.0))
                    .child(common::col(crate::derive::vm::fmt_size(b.size), 80.0))
                    .child(common::col(
                        b.load_addr
                            .map(crate::derive::vm::hex_addr)
                            .unwrap_or_else(|| "—".to_string()),
                        110.0,
                    ))
                    .child(common::col(
                        b.entry
                            .map(crate::derive::vm::hex_addr)
                            .unwrap_or_else(|| "—".to_string()),
                        110.0,
                    ))
                    .child(common::col(b.source.clone(), 110.0))
                    .child(common::col(if b.valid { "ok" } else { "invalid" }, 60.0)),
            );
            let _ = path;
        }
    }

    let stages = boot_stages(state);
    let mut stage_rows = div().flex().flex_col();
    for (i, (name, status)) in stages.iter().enumerate() {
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

    let sel_boot = images.get(selected_idx);
    common::page(
        PageId::VmBootManager,
        format!(
            "{} boot image · {}",
            images.len(),
            sel_boot
                .map(|b| b.name.clone())
                .unwrap_or_else(|| "tidak ada".to_string())
        ),
    )
    .child(toolbar(
        format!(
            "Boot source: {}",
            sel_boot
                .map(|b| b.name.clone())
                .unwrap_or_else(|| "—".into())
        ),
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(button("Boot", cx, |app| app.vm_start()))
            .child(button("Reset", cx, |app| app.vm_reset()))
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP3))
                    .py(px(5.0))
                    .rounded_lg()
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::border())
                    .hover(|style| style.bg(theme::row_hover()))
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_SM))
                    .child("Open serial")
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.navigate(PageId::VmRuntimeMonitor);
                            cx.notify();
                        }),
                    ),
            ),
    ))
    .child(
        scroll_body("vm-boot-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Boot source",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("File", 140.0))
                            .child(common::col("Kind", 64.0))
                            .child(common::col("Size", 80.0))
                            .child(common::col("Load", 110.0))
                            .child(common::col("Entry", 110.0))
                            .child(common::col("Source", 110.0))
                            .child(common::col("Valid", 60.0)),
                    )
                    .child(image_rows),
            ))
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
            )),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let data = &state.vm_data;
    let idx = match &state.selected_row {
        Some(SelectedRow::VmBootImage(i)) => *i,
        _ => state.vm_boot_selected,
    };
    let boot = data
        .boot_images
        .get(idx)
        .or_else(|| data.boot_images.first());
    let Some(b) = boot else {
        return div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(
                div()
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_SM))
                    .child("Boot image"),
            )
            .child(common::kv("file", "—"))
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
                .child("Boot image"),
        )
        .child(common::kv("file", b.name.clone()))
        .child(common::kv("kind", b.kind.clone()))
        .child(common::kv("size", crate::derive::vm::fmt_size(b.size)))
        .child(common::kv(
            "load",
            b.load_addr
                .map(crate::derive::vm::hex_addr)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "entry",
            b.entry
                .map(crate::derive::vm::hex_addr)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "checksum",
            b.checksum.clone().unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("source", b.source.clone()))
        .child(common::kv(
            "status",
            if b.valid { "valid" } else { "invalid" },
        ))
        .child(common::kv(
            "error",
            b.error.clone().unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("path", b.path.display().to_string()))
        .into_any_element()
}
