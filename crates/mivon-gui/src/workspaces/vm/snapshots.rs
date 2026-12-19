//! 49 — VM Snapshots: save, restore, delete, compare (format `MIVSNAP1`).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::{ArtifactKind, DesignSession};
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_machine, scroll_body, small_button, toolbar};

fn selected_snapshot(state: &GuiState) -> Option<&crate::derive::vm::VmSnapshotRow> {
    match &state.selected_row {
        Some(SelectedRow::VmSnapshot(name)) => {
            state.vm_data.snapshots.iter().find(|s| &s.name == name)
        }
        _ => None,
    }
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    if data.selected.is_none() {
        return no_machine(PageId::VmSnapshots);
    }
    let snapshots = &data.snapshots;
    let sel_snap = selected_snapshot(state).or_else(|| snapshots.first());

    let save_btn = small_button("📷 Save snapshot".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            this.vm_save_snapshot();
            cx.notify();
        }),
    );
    let restore_btn = small_button("Restore".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            if let Some(file) = this
                .state()
                .vm_data
                .snapshots
                .iter()
                .find(|s| {
                    this.state().selected_row == Some(SelectedRow::VmSnapshot(s.name.clone()))
                })
                .or_else(|| this.state().vm_data.snapshots.first())
                .map(|s| s.file_name.clone())
            {
                this.vm_restore_snapshot(&file);
            }
            cx.notify();
        }),
    );
    let pending = state.vm_pending_snapshot_delete.clone();
    let delete_label = match (&pending, sel_snap) {
        (Some(p), Some(s)) if p == &s.file_name => format!("Confirm delete {}", s.name),
        _ => "Delete".to_string(),
    };
    let delete_btn = small_button(delete_label).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            let target = this
                .state()
                .vm_data
                .snapshots
                .iter()
                .find(|s| {
                    this.state().selected_row == Some(SelectedRow::VmSnapshot(s.name.clone()))
                })
                .or_else(|| this.state().vm_data.snapshots.first())
                .map(|s| s.file_name.clone());
            if let Some(file) = target {
                let pending = this.state().vm_pending_snapshot_delete.clone();
                if pending.as_deref() == Some(file.as_str()) {
                    this.vm_delete_snapshot(&file);
                } else {
                    this.state_mut().vm_pending_snapshot_delete = Some(file);
                    this.log("Klik Delete lagi untuk konfirmasi".to_string());
                }
            }
            cx.notify();
        }),
    );
    let compare_btn = small_button("Compare".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            if let Some(name) = this
                .state()
                .vm_data
                .snapshots
                .iter()
                .find(|s| {
                    this.state().selected_row == Some(SelectedRow::VmSnapshot(s.name.clone()))
                })
                .or_else(|| this.state().vm_data.snapshots.first())
                .map(|s| s.name.clone())
            {
                this.state_mut().vm_compare_snapshot = Some(name.clone());
                this.log(format!("Compare baseline: {}", name));
            }
            cx.notify();
        }),
    );

    let mut rows = div().flex().flex_col();
    if snapshots.is_empty() {
        rows = rows.child(common::empty_state("Belum ada snapshot"));
    } else {
        for s in snapshots {
            let selected = state.selected_row == Some(SelectedRow::VmSnapshot(s.name.clone()));
            let name = s.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::VmSnapshot(name.clone()));
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::col(s.name.clone(), 140.0))
                    .child(common::col(s.created.clone(), 80.0))
                    .child(common::col(s.cycles.to_string(), 72.0))
                    .child(common::col(s.steps.to_string(), 72.0))
                    .child(common::col(crate::derive::vm::fmt_size(s.size_bytes), 80.0))
                    .child(common::col(
                        s.mode.map(|m| m.badge()).unwrap_or("—").to_string(),
                        100.0,
                    ))
                    .child(common::col(if s.valid { "ok" } else { "invalid" }, 64.0)),
            );
        }
    }

    let compare_body: Option<AnyElement> = match (&state.vm_compare_snapshot, sel_snap) {
        (Some(base_name), Some(cur)) => {
            snapshots.iter().find(|s| &s.name == base_name).map(|base| {
                let dc = cur.cycles as i64 - base.cycles as i64;
                let ds = cur.steps as i64 - base.steps as i64;
                let dsz = cur.size_bytes as i64 - base.size_bytes as i64;
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(common::kv(
                        "baseline",
                        format!("{} ({})", base.name, base.created),
                    ))
                    .child(common::kv(
                        "current",
                        format!("{} ({})", cur.name, cur.created),
                    ))
                    .child(common::kv("cycles delta", format!("{:+}", dc)))
                    .child(common::kv("steps delta", format!("{:+}", ds)))
                    .child(common::kv("size delta", format!("{:+} B", dsz)))
                    .child(common::kv(
                        "regions",
                        format!("{} → {}", base.regions.len(), cur.regions.len()),
                    ))
                    .child(common::kv(
                        "devices",
                        format!("{} → {}", base.devices.len(), cur.devices.len()),
                    ));
                if base.name == cur.name {
                    body = body.child(
                        div()
                            .text_color(theme::text_dim())
                            .text_size(px(theme::FONT_XS))
                            .child("Pilih snapshot lain sebagai current untuk membandingkan."),
                    );
                }
                body.into_any_element()
            })
        }
        _ => None,
    };

    common::page(
        PageId::VmSnapshots,
        format!(
            "{} snapshot · {}",
            snapshots.len(),
            super::selected_name(state)
        ),
    )
    .child(toolbar(
        "Format snapshot MIVSNAP1 (CPU + region memori + state device MMIO)",
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(save_btn)
            .child(restore_btn)
            .child(delete_btn)
            .child(compare_btn),
    ))
    .child(
        scroll_body("vm-snapshots-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Snapshots",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Name", 140.0))
                            .child(common::col("Created", 80.0))
                            .child(common::col("Cycles", 72.0))
                            .child(common::col("Steps", 72.0))
                            .child(common::col("Size", 80.0))
                            .child(common::col("Mode", 100.0))
                            .child(common::col("Valid", 64.0)),
                    )
                    .child(rows),
            ))
            .child(if let Some(c) = compare_body {
                common::card("Compare", c).into_any_element()
            } else {
                div().into_any_element()
            }),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, session: &DesignSession) -> AnyElement {
    let Some(s) = selected_snapshot(state).or_else(|| state.vm_data.snapshots.first()) else {
        return div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(common::kv("Snapshot", "—"))
            .child(common::kv("status", "Belum ada snapshot"))
            .into_any_element();
    };
    let regions = if s.regions.is_empty() {
        "—".to_string()
    } else {
        s.regions
            .iter()
            .map(|(name, base, size, pages)| {
                format!(
                    "{} @ {} ({}, {} halaman)",
                    name,
                    crate::derive::vm::hex_addr(*base),
                    crate::derive::vm::fmt_size(*size),
                    pages
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    let devices = if s.devices.is_empty() {
        "—".to_string()
    } else {
        s.devices
            .iter()
            .map(|(name, base, size, bytes)| {
                format!(
                    "{} @ {} ({}, {} B state)",
                    name,
                    crate::derive::vm::hex_addr(*base),
                    crate::derive::vm::fmt_size(*size),
                    bytes
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(format!("Snapshot: {}", s.name)),
        )
        .child(common::kv("created", s.created.clone()))
        .child(common::kv("cycles", s.cycles.to_string()))
        .child(common::kv("steps", s.steps.to_string()))
        .child(common::kv(
            "size",
            crate::derive::vm::fmt_size(s.size_bytes),
        ))
        .child(common::kv(
            "mode",
            s.mode.map(|m| m.badge()).unwrap_or("—").to_string(),
        ))
        .child(common::kv(
            "hw rev",
            s.hw_rev
                .map(|r| format!("r{}", r))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("regions", regions))
        .child(common::kv("devices", devices))
        .child(common::kv(
            "current hw rev",
            session
                .revision_of(ArtifactKind::Elaborated)
                .map(|r| format!("r{}", r))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "error",
            s.error.clone().unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}
