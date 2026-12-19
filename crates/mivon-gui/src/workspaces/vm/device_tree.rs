//! 43 — Device Tree: representasi perangkat + DTS + export DTB nyata.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_design, scroll_body, small_button, toolbar};

fn collect_paths(node: &crate::derive::vm::VmTreeNode, out: &mut Vec<String>) {
    if !node.children.is_empty() {
        out.push(node.path.clone());
        for c in &node.children {
            collect_paths(c, out);
        }
    }
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    let Some(tree) = &data.tree else {
        return no_design(PageId::VmDeviceTree);
    };

    let mode_label = if state.vm_tree_dts {
        "Mode: DTS"
    } else {
        "Mode: Tree"
    };
    let toggle_mode = small_button(mode_label.to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            let s = this.state_mut();
            s.vm_tree_dts = !s.vm_tree_dts;
            cx.notify();
        }),
    );
    let expand_all = small_button("Expand all".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            this.state_mut().vm_tree_collapsed.clear();
            cx.notify();
        }),
    );
    let collapse_all = small_button("Collapse all".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            let mut paths = Vec::new();
            if let Some(t) = &this.state_mut().vm_data.tree {
                collect_paths(t, &mut paths);
            }
            let s = this.state_mut();
            for p in paths {
                s.vm_tree_collapsed.insert(p);
            }
            cx.notify();
        }),
    );
    let export_dtb = small_button("Export DTB".to_string()).on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            if let Err(e) = this.vm_export_dtb() {
                this.log(format!("❌ {}", e));
            }
            cx.notify();
        }),
    );

    let content: AnyElement = if state.vm_tree_dts {
        let text = crate::derive::vm::dts_text(tree);
        let mut lines = div().flex().flex_col().gap(px(1.0));
        for line in text.lines().take(400) {
            lines = lines.child(common::mono(line.to_string()));
        }
        lines.into_any_element()
    } else {
        let mut nodes = Vec::new();
        crate::derive::vm::flatten_tree(tree, &state.vm_tree_collapsed, &mut nodes, 300);
        let mut rows = div().flex().flex_col();
        for node in &nodes {
            let selected = state.selected_row == Some(SelectedRow::VmTreeNode(node.path.clone()));
            let path = node.path.clone();
            let has_children = !node.children.is_empty();
            let collapsed = state.vm_tree_collapsed.contains(&node.path);
            let marker = if has_children {
                if collapsed {
                    "▸"
                } else {
                    "▾"
                }
            } else {
                "·"
            };
            let mut marker_div = div()
                .w(px(16.0))
                .flex_shrink_0()
                .text_color(theme::text_dim())
                .child(marker);
            if has_children {
                let p = node.path.clone();
                marker_div = marker_div.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        let s = this.state_mut();
                        if !s.vm_tree_collapsed.insert(p.clone()) {
                            s.vm_tree_collapsed.remove(&p);
                        }
                        cx.notify();
                    }),
                );
            }
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::VmTreeNode(path.clone()));
                    cx.notify();
                }),
            );
            let mut label = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP1))
                .flex_1()
                .min_w(px(0.0));
            if node.depth > 0 {
                label = label.pl(px((node.depth as f32) * 14.0));
            }
            let suffix = match (&node.compatible, node.reg) {
                (Some(c), Some((b, _))) => {
                    format!("  ({})  @ {}", c, crate::derive::vm::hex_addr(b))
                }
                (Some(c), None) => format!("  ({})", c),
                (None, Some((b, _))) => format!("  @ {}", crate::derive::vm::hex_addr(b)),
                (None, None) => String::new(),
            };
            label = label.child(
                div()
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_SM))
                    .child(format!("{}{}", node.name, suffix)),
            );
            rows = rows.child(
                row.child(marker_div).child(label).child(
                    div()
                        .w(px(70.0))
                        .flex_shrink_0()
                        .text_color(if node.status == "okay" {
                            theme::success()
                        } else {
                            theme::text_dim()
                        })
                        .text_size(px(theme::FONT_XS))
                        .child(node.status.clone()),
                ),
            );
        }
        if nodes.len() >= 300 {
            rows = rows.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child("… node lainnya dibatasi 300"),
            );
        }
        rows.into_any_element()
    };

    common::page(
        PageId::VmDeviceTree,
        format!(
            "{} node · {}",
            count_nodes(tree),
            super::selected_name(state)
        ),
    )
    .child(toolbar(
        "Sumber: hardware model (MHIR) + konfigurasi machine",
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(toggle_mode)
            .child(expand_all)
            .child(collapse_all)
            .child(export_dtb),
    ))
    .child(
        scroll_body("vm-devicetree-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card("Device tree", content)),
    )
    .into_any_element()
}

fn count_nodes(node: &crate::derive::vm::VmTreeNode) -> usize {
    1 + node.children.iter().map(count_nodes).sum::<usize>()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let data = &state.vm_data;
    let Some(tree) = &data.tree else {
        return div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(common::kv("Device tree", "—"))
            .into_any_element();
    };
    let node = match &state.selected_row {
        Some(SelectedRow::VmTreeNode(path)) => {
            crate::derive::vm::tree_node(data, path).or(Some(tree))
        }
        _ => Some(tree),
    };
    let Some(node) = node else {
        return div().into_any_element();
    };
    let reg = node
        .reg
        .map(|(b, s)| {
            format!(
                "{}, {}",
                crate::derive::vm::hex_addr(b),
                crate::derive::vm::fmt_size(s)
            )
        })
        .unwrap_or_else(|| "—".to_string());
    let back = node
        .reg
        .and_then(|(b, _)| {
            data.hardware
                .devices
                .iter()
                .find(|d| d.base == Some(b))
                .map(|d| d.back.clone())
        })
        .unwrap_or_else(|| "—".to_string());
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(format!("Node: {}", node.path)),
        )
        .child(common::kv(
            "compatible",
            node.compatible.clone().unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("reg", reg))
        .child(common::kv(
            "interrupts",
            node.interrupts
                .map(|i| format!("<{}>", i))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "clocks",
            if node.clocks.is_empty() {
                "—".to_string()
            } else {
                node.clocks.join(", ")
            },
        ))
        .child(common::kv("status", node.status.clone()))
        .child(common::kv(
            "device_type",
            node.device_type.clone().unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("back-pointer", back))
        .into_any_element()
}
