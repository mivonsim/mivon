//! 45 — Storage Manager: virtual disk dari konfigurasi machine.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_machine, scroll_body, toolbar};

struct DiskRow {
    name: String,
    kind: String,
    size: Option<u64>,
    used: Option<u64>,
    interface: String,
    path: String,
    exists: bool,
}

fn disk_rows(state: &GuiState) -> Vec<DiskRow> {
    let Some(sel) = &state.vm_data.selected else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let add = |path: &str, interface: &str, out: &mut Vec<DiskRow>| {
        if path.is_empty() {
            return;
        }
        let p = std::path::PathBuf::from(path);
        let resolved = if p.is_absolute() {
            p.clone()
        } else if sel.dir.join(&p).exists() {
            sel.dir.join(&p)
        } else if let Some(root) = state.project_root.as_ref() {
            if root.join(&p).exists() {
                root.join(&p)
            } else {
                p.clone()
            }
        } else {
            p.clone()
        };
        let meta = std::fs::metadata(&resolved).ok();
        let exists = meta.is_some();
        let size = meta.as_ref().map(|m| m.len());
        // `used` = blok yang benar-benar teralokasi di disk (mendukung sparse image).
        #[cfg(unix)]
        let used = meta.as_ref().map(|m| {
            use std::os::unix::fs::MetadataExt;
            m.blocks() * 512
        });
        #[cfg(not(unix))]
        let used = size;
        let kind = resolved
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("raw")
            .to_ascii_lowercase();
        let name = resolved
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path)
            .to_string();
        out.push(DiskRow {
            name,
            kind,
            size,
            interface: interface.to_string(),
            path: path.to_string(),
            exists,
            used,
        });
    };
    if let Some(img) = &sel.storage_image {
        add(
            img,
            sel.storage_controller.as_deref().unwrap_or("—"),
            &mut out,
        );
    }
    for b in &sel.block {
        add(b, "—", &mut out);
    }
    if let Some(iso) = &sel.iso {
        add(iso, "iso", &mut out);
    }
    out
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    if data.selected.is_none() {
        return no_machine(PageId::VmStorageManager);
    }
    let rows = disk_rows(state);
    let block_rt = state
        .vm_active_runtime()
        .and_then(|rt| rt.runtime_devices.iter().find(|d| d.kind == "block"));
    let mut table_rows = div().flex().flex_col();
    if rows.is_empty() {
        table_rows = table_rows.child(common::empty_state(
            "Belum ada disk terkonfigurasi — set storage.image / block di machine.toml",
        ));
    } else {
        for d in &rows {
            let selected = state.selected_row == Some(SelectedRow::VmStorage(d.name.clone()));
            let name = d.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::VmStorage(name.clone()));
                    cx.notify();
                }),
            );
            table_rows = table_rows.child(
                row.child(common::col(d.name.clone(), 140.0))
                    .child(common::col(d.kind.clone(), 60.0))
                    .child(common::col(
                        d.size
                            .map(crate::derive::vm::fmt_size)
                            .unwrap_or_else(|| "—".to_string()),
                        84.0,
                    ))
                    .child(common::col(
                        d.used
                            .map(crate::derive::vm::fmt_size)
                            .unwrap_or_else(|| "—".to_string()),
                        84.0,
                    ))
                    .child(common::col(d.interface.clone(), 100.0))
                    .child(common::col(
                        block_rt
                            .map(|b| format!("{} · r{} w{}", b.state, b.reads, b.writes))
                            .unwrap_or_else(|| "—".to_string()),
                        150.0,
                    ))
                    .child(common::flex_cell(d.path.clone())),
            );
        }
    }

    common::page(
        PageId::VmStorageManager,
        format!("{} disk · {}", rows.len(), super::selected_name(state)),
    )
    .child(toolbar(
        "Sumber: machine.toml ([storage] / block / iso)",
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child("Storage Manager"),
            ),
    ))
    .child(
        scroll_body("vm-storage-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Virtual disks",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Device", 140.0))
                            .child(common::col("Type", 60.0))
                            .child(common::col("Size", 84.0))
                            .child(common::col("Used", 84.0))
                            .child(common::col("Interface", 100.0))
                            .child(common::col("Runtime", 150.0))
                            .child(common::flex_cell("Path")),
                    )
                    .child(table_rows),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Block device MMIO @0x10010000: state + hitungan akses register + sektor \
                         baca/tulis (r/w) dari runtime interpreter; nilai used = blok teralokasi \
                         (mendukung sparse image). Attach/detach dilakukan lewat machine.toml.",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let rows = disk_rows(state);
    let selected = match &state.selected_row {
        Some(SelectedRow::VmStorage(name)) => rows.iter().find(|d| &d.name == name),
        _ => rows.first(),
    };
    let Some(d) = selected else {
        return div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(common::kv("Disk", "—"))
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
                .child(format!("Disk: {}", d.name)),
        )
        .child(common::kv("type", d.kind.clone()))
        .child(common::kv(
            "size",
            d.size
                .map(crate::derive::vm::fmt_size)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "used",
            d.used
                .map(crate::derive::vm::fmt_size)
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("interface", d.interface.clone()))
        .child(common::kv("path", d.path.clone()))
        .child(common::kv("exists", if d.exists { "yes" } else { "no" }))
        .child({
            let block_rt = state
                .vm_active_runtime()
                .and_then(|rt| rt.runtime_devices.iter().find(|b| b.kind == "block"));
            match block_rt {
                Some(b) => div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(common::kv("runtime state", b.state.clone()))
                    .child(common::kv(
                        "irq pending",
                        if b.irq_pending { "yes" } else { "no" },
                    ))
                    .child(common::kv(
                        "reg reads / writes",
                        format!("{} / {}", b.reads, b.writes),
                    ))
                    .child(common::kv("detail", b.detail.clone())),
                None => common::kv("read/write", "— (VM belum berjalan)"),
            }
        })
        .into_any_element()
}
