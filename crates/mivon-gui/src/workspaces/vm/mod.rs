//! Workspace VM — 16 halaman (35–50).
//!
//! Semua halaman memakai data nyata: hardware model dari MHIR (`mivon-vm`),
//! instance VM dari `Manager`, runtime interpreter `Machine`, snapshot
//! `MIVSNAP1`, dan device tree dari hardware model. Mode runtime selalu
//! menampilkan badge + label akurasi.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, Div, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::derive::vm::{VmExecMode, VmRunState};
use crate::state::GuiState;
use crate::theme;
use crate::ui;

use super::common;

pub mod boot;
pub mod clock_reset;
pub mod cpu;
pub mod debugger;
pub mod device_tree;
pub mod hardware_profile;
pub mod interconnect;
pub mod manager;
pub mod memory;
pub mod network;
pub mod overview;
pub mod peripherals;
pub mod reports;
pub mod runtime;
pub mod snapshots;
pub mod storage;

pub fn render(
    page: PageId,
    state: &mut GuiState,
    _shell: &WorkspaceShell,
    session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> AnyElement {
    match page {
        PageId::VmOverview => overview::render(state, session, cx),
        PageId::VmManager => manager::render(state, session, cx),
        PageId::VmHardwareProfile => hardware_profile::render(state, cx),
        PageId::VmCpuConfiguration => cpu::render(state, cx),
        PageId::VmMemoryManager => memory::render(state, cx),
        PageId::VmBusInterconnect => interconnect::render(state, cx),
        PageId::VmPeripheralManager => peripherals::render(state, cx),
        PageId::VmClockReset => clock_reset::render(state, cx),
        PageId::VmDeviceTree => device_tree::render(state, cx),
        PageId::VmBootManager => boot::render(state, cx),
        PageId::VmStorageManager => storage::render(state, cx),
        PageId::VmNetworkManager => network::render(state, cx),
        PageId::VmRuntimeMonitor => runtime::render(state, cx),
        PageId::VmHardwareDebugger => debugger::render(state, cx),
        PageId::VmSnapshots => snapshots::render(state, cx),
        PageId::VmReports => reports::render(state, session, cx),
        _ => common::not_implemented(page),
    }
}

pub fn inspector(
    page: PageId,
    state: &GuiState,
    _shell: &WorkspaceShell,
    session: &DesignSession,
) -> AnyElement {
    match page {
        PageId::VmOverview => overview::inspector(state, session),
        PageId::VmManager => manager::inspector(state, session),
        PageId::VmHardwareProfile => hardware_profile::inspector(state),
        PageId::VmCpuConfiguration => cpu::inspector(state),
        PageId::VmMemoryManager => memory::inspector(state),
        PageId::VmBusInterconnect => interconnect::inspector(state),
        PageId::VmPeripheralManager => peripherals::inspector(state),
        PageId::VmClockReset => clock_reset::inspector(state),
        PageId::VmDeviceTree => device_tree::inspector(state),
        PageId::VmBootManager => boot::inspector(state),
        PageId::VmStorageManager => storage::inspector(state),
        PageId::VmNetworkManager => network::inspector(state),
        PageId::VmRuntimeMonitor => runtime::inspector(state),
        PageId::VmHardwareDebugger => debugger::inspector(state),
        PageId::VmSnapshots => snapshots::inspector(state, session),
        PageId::VmReports => reports::inspector(state, session),
        _ => common::placeholder_inspector(page, session),
    }
}

// ───────────────────────── Helper UI bersama ─────────────────────────

pub fn badge(mode: VmExecMode) -> Div {
    div()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(1.0))
        .rounded_lg()
        .bg(theme::card_alt())
        .border_1()
        .border_color(theme::accent())
        .text_color(theme::accent())
        .text_size(px(theme::FONT_XS))
        .child(mode.badge())
}

/// Baris label mode + kontrak akurasi (wajib di tampilan runtime).
pub fn accuracy_label(mode: VmExecMode) -> String {
    format!("Mode: {} · akurasi: {}", mode.label(), mode.accuracy())
}

pub fn no_design(page: PageId) -> AnyElement {
    common::page(page, "belum ada hardware model")
        .child(common::empty_state(
            "Belum ada hardware model — compile/elaborate dulu",
        ))
        .into_any_element()
}

pub fn no_machine(page: PageId) -> AnyElement {
    common::page(page, "belum ada VM")
        .child(common::empty_state(
            "Belum ada VM — buat instance di VM Manager",
        ))
        .into_any_element()
}

pub fn toolbar(info: impl Into<String>, extra: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .flex_shrink_0()
        .px(px(theme::SP3))
        .py(px(theme::SP2))
        .child(extra)
        .child(div().flex_1().min_w(px(0.0)))
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(info.into()),
        )
}

pub fn filter_box(value: &str) -> Div {
    div()
        .flex_1()
        .min_w(px(0.0))
        .px(px(theme::SP2))
        .py(px(4.0))
        .rounded_lg()
        .bg(theme::card_alt())
        .border_1()
        .border_color(theme::border())
        .text_color(theme::text_muted())
        .text_size(px(theme::FONT_SM))
        .child(if value.is_empty() {
            "Filter…".to_string()
        } else {
            format!("Filter: {}", value)
        })
}

pub fn scroll_body(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .px(px(theme::SP3))
}

/// Tombol aksi VM (memanggil method pada `MivonApp`).
pub fn button(label: &'static str, cx: &mut Context<MivonApp>, action: fn(&mut MivonApp)) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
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
        .child(label)
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                action(this);
                cx.notify();
            }),
        )
}

/// Tombol kecil (secondary) dengan label dinamis.
pub fn small_button(label: String) -> Div {
    div()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(3.0))
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .hover(|style| style.bg(theme::row_hover()))
        .text_color(theme::text())
        .text_size(px(theme::FONT_XS))
        .child(label)
}

/// Tahap boot nyata berdasarkan runtime + boot image terpilih.
pub fn boot_stages(state: &GuiState) -> Vec<(&'static str, String)> {
    let rt = state.vm_active_runtime();
    let boot = state
        .vm_data
        .boot_images
        .get(state.vm_boot_selected)
        .or_else(|| state.vm_data.boot_images.first());
    let load = match (rt, boot) {
        (Some(_), _) => "done".to_string(),
        (None, Some(b)) if b.valid => "ready".to_string(),
        (None, Some(_)) => "invalid".to_string(),
        (None, None) => "pending".to_string(),
    };
    let cpu_reset = match rt {
        Some(_) => "done".to_string(),
        None => "pending".to_string(),
    };
    let firmware = match rt {
        Some(r) => match r.state {
            VmRunState::Stopped => "loaded".to_string(),
            VmRunState::Running => "running".to_string(),
            VmRunState::Paused => "paused".to_string(),
            VmRunState::Halted => "halted".to_string(),
        },
        None => "pending".to_string(),
    };
    let os = match rt {
        Some(r) if !r.console.is_empty() => "console aktif (deteksi OS belum ada)".to_string(),
        _ => "pending".to_string(),
    };
    vec![
        ("Boot image load", load),
        ("CPU reset → entry", cpu_reset),
        ("Firmware execution", firmware),
        ("OS kernel", os),
    ]
}

/// Sidebar workspace VM (220 px): daftar instance + resource summary.
pub fn sidebar(state: &GuiState, cx: &mut Context<MivonApp>) -> Div {
    let data = &state.vm_data;
    let mut list = div()
        .id("vm-sidebar-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .gap(px(theme::SP1))
        .px(px(theme::SP2));

    if data.machines.is_empty() {
        list = list.child(
            div()
                .py(px(theme::SP3))
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child("Belum ada VM — klik + New VM"),
        );
    } else {
        for m in &data.machines {
            let selected = state.vm_selected.as_deref() == Some(m.name.as_str());
            let name = m.name.clone();
            let mut row = div()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(5.0))
                .rounded_lg()
                .bg(if selected {
                    theme::accent_soft()
                } else {
                    theme::surface()
                });
            if !selected {
                row = row.hover(|style| style.bg(theme::row_hover()));
            }
            row = row
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(theme::SP1))
                        .child(ui::status_dot(m.status_running))
                        .child(
                            div()
                                .text_color(if selected {
                                    theme::accent()
                                } else {
                                    theme::text()
                                })
                                .text_size(px(theme::FONT_SM))
                                .child(m.name.clone()),
                        ),
                )
                .child(
                    div()
                        .text_color(theme::text_dim())
                        .text_size(px(theme::FONT_XS))
                        .child(format!(
                            "{} · {}",
                            m.status,
                            m.mode_effective.badge().to_lowercase()
                        )),
                )
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.vm_select(name.clone());
                        cx.notify();
                    }),
                );
            list = list.child(row);
        }
    }

    let total_ram: u64 = data.machines.iter().filter_map(|m| m.ram_size).sum();
    let total_snap: usize = data.machines.iter().map(|m| m.snapshots).sum();
    let cpu_label = data
        .hardware
        .cpu
        .as_ref()
        .map(|c| c.arch.clone())
        .or_else(|| data.selected.as_ref().map(|m| m.architecture.clone()))
        .unwrap_or_else(|| "—".to_string());

    div()
        .flex()
        .flex_col()
        .w(px(220.0))
        .h_full()
        .flex_shrink_0()
        .bg(theme::surface())
        .border_r_1()
        .border_color(theme::border())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(theme::SP2))
                .border_b_1()
                .border_color(theme::border_soft())
                .child(
                    div()
                        .text_color(theme::text_dim())
                        .text_size(px(theme::FONT_XS))
                        .child("VM INSTANCES"),
                )
                .child(
                    div()
                        .px(px(theme::SP2))
                        .py(px(2.0))
                        .rounded_lg()
                        .bg(theme::card())
                        .border_1()
                        .border_color(theme::border())
                        .hover(|style| style.bg(theme::row_hover()))
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_XS))
                        .child("+ New VM")
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.vm_new();
                                cx.notify();
                            }),
                        ),
                ),
        )
        .child(div().h(px(theme::SP2)))
        .child(list)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(theme::SP2))
                .border_t_1()
                .border_color(theme::border_soft())
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(format!("CPU: {}", cpu_label))
                .child(format!(
                    "Memory: {}",
                    crate::derive::vm::fmt_size(total_ram)
                ))
                .child(format!("Snapshots: {}", total_snap))
                .child(format!("Machines: {}", data.machines.len())),
        )
}

/// Badge + status runtime ringkas untuk header halaman runtime.
pub fn runtime_badge_row(state: &GuiState) -> Div {
    let mode = state
        .vm_active_runtime()
        .map(|rt| rt.mode_effective)
        .or_else(|| state.vm_data.selected.as_ref().map(|m| m.mode_effective))
        .unwrap_or(VmExecMode::Functional);
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .flex_shrink_0()
        .child(badge(mode))
        .child(
            div()
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_XS))
                .child(accuracy_label(mode)),
        );
    if let Some(rt) = state.vm_active_runtime() {
        row = row.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(format!(
                    "{} · {} cyc · {} instr",
                    rt.state.label(),
                    rt.cycles,
                    rt.instructions
                )),
        );
    }
    row
}

/// Nama VM terpilih (atau "—").
pub fn selected_name(state: &GuiState) -> String {
    state
        .vm_selected
        .clone()
        .or_else(|| state.vm_data.selected.as_ref().map(|m| m.name.clone()))
        .unwrap_or_else(|| "—".to_string())
}
