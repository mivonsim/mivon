//! 36 — VM Manager: daftar dan lifecycle instance VM.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{badge, filter_box, scroll_body, small_button, toolbar};

pub fn render(
    state: &GuiState,
    _session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> AnyElement {
    let data = &state.vm_data;
    let filter = state.vm_filter.to_lowercase();
    let matched: Vec<&crate::derive::vm::VmMachineRow> = data
        .machines
        .iter()
        .filter(|m| {
            filter.is_empty()
                || m.name.to_lowercase().contains(&filter)
                || m.architecture.to_lowercase().contains(&filter)
        })
        .collect();

    let new_btn = small_button("+ New VM".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            this.vm_new();
            cx.notify();
        }),
    );
    let clone_btn = small_button("Clone".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            this.vm_clone();
            cx.notify();
        }),
    );
    let selected_name = data.selected.as_ref().map(|m| m.name.clone());
    let pending = state.vm_pending_delete.clone();
    let delete_label = match (&pending, &selected_name) {
        (Some(p), Some(s)) if p == s => format!("Confirm delete {}", s),
        _ => "Delete".to_string(),
    };
    let delete_btn = small_button(delete_label).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            let selected = this.state_mut().vm_selected.clone();
            let pending = this.state_mut().vm_pending_delete.clone();
            if let Some(name) = selected {
                if pending.as_deref() == Some(name.as_str()) {
                    this.vm_delete(&name);
                } else {
                    this.state_mut().vm_pending_delete = Some(name);
                    this.log("Klik Delete lagi untuk konfirmasi".to_string());
                }
            }
            cx.notify();
        }),
    );

    let mut rows = div().flex().flex_col();
    if matched.is_empty() {
        rows = rows.child(common::empty_state(
            "Belum ada VM — buat instance di VM Manager",
        ));
    } else {
        for m in &matched {
            let selected = state.selected_row == Some(SelectedRow::VmMachine(m.name.clone()));
            let name = m.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.vm_select(name.clone());
                    this.select_row(SelectedRow::VmMachine(name.clone()));
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::col(m.name.clone(), 110.0))
                    .child(common::col(m.status.clone(), 72.0))
                    .child(common::col(m.mode_effective.badge(), 110.0))
                    .child(common::col(m.cpu.clone(), 72.0))
                    .child(common::col(
                        m.ram_size
                            .map(crate::derive::vm::fmt_size)
                            .unwrap_or_else(|| "—".to_string()),
                        72.0,
                    ))
                    .child(common::col(m.snapshots.to_string(), 64.0)),
            );
        }
    }

    common::page(
        PageId::VmManager,
        format!(
            "{} VM · root {}",
            data.machines.len(),
            data.manager_root.display()
        ),
    )
    .child(toolbar(
        if let Some(err) = &data.error {
            format!("error: {}", err)
        } else {
            format!("{} cocok", matched.len())
        },
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(new_btn)
            .child(clone_btn)
            .child(delete_btn)
            .child(filter_box(&state.vm_filter)),
    ))
    .child(
        scroll_body("vm-manager-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Instances",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Name", 110.0))
                            .child(common::col("State", 72.0))
                            .child(common::col("Mode", 110.0))
                            .child(common::col("CPU", 72.0))
                            .child(common::col("Mem", 72.0))
                            .child(common::col("Snap", 64.0)),
                    )
                    .child(rows),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!(
                        "Instance disimpan di {} (machine.toml + state.json).",
                        data.manager_root.display()
                    )),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, session: &DesignSession) -> AnyElement {
    let Some(m) = &state.vm_data.selected else {
        return div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(common::kv("VM", "—"))
            .child(common::kv("Status", "belum ada VM"))
            .into_any_element();
    };
    let rt = state.vm_active_runtime();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(format!("VM: {}", m.name)),
        )
        .child(common::kv("profile", m.profile.clone()))
        .child(common::kv("architecture", m.architecture.clone()))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP2))
                .child(common::kv("mode", m.mode_config.badge()))
                .child(badge(m.mode_effective)),
        )
        .child(common::kv("mode efektif", m.mode_effective.accuracy()))
        .child(common::kv(
            "state",
            rt.map(|r| r.state.label().to_string())
                .unwrap_or_else(|| m.status.clone()),
        ))
        .child(common::kv(
            "ram",
            match (m.ram_base, m.ram_size) {
                (Some(b), Some(s)) => format!(
                    "{} @ {}",
                    crate::derive::vm::fmt_size(s),
                    crate::derive::vm::hex_addr(b)
                ),
                _ => "—".to_string(),
            },
        ))
        .child(common::kv(
            "hw rev",
            session
                .revision_of(crate::app::session::ArtifactKind::Elaborated)
                .map(|r| format!("r{}", r))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "snapshot",
            if m.snapshots > 0 {
                format!("{} tersedia", m.snapshots)
            } else {
                "—".to_string()
            },
        ))
        .child(common::kv("config", m.config_path.display().to_string()))
        .child(common::kv(
            "exec",
            format!("{} / {}", m.exec_engine, m.exec_mode),
        ))
        .into_any_element()
}
