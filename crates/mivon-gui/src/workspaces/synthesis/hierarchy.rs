//! 24 — Design Hierarchy: struktur keseluruhan desain (module/instance/signal).

use std::collections::HashSet;

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use mivon_ir::{IrDesign, IrModule};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{filter_box, scroll_body};

struct TreeRow {
    depth: usize,
    path: String,
    label: String,
    kind: &'static str,
    has_children: bool,
}

#[allow(clippy::too_many_arguments)]
fn flatten(
    design: &IrDesign,
    module: &IrModule,
    path: &str,
    depth: usize,
    collapsed: &HashSet<String>,
    stack: &mut Vec<String>,
    out: &mut Vec<TreeRow>,
    limit: usize,
) {
    if out.len() >= limit || depth > 8 {
        return;
    }
    let has_children = !module.sub_instances.is_empty() || !module.signals.is_empty();
    out.push(TreeRow {
        depth,
        path: path.to_string(),
        label: format!("{} ({})", path, module.name.as_str()),
        kind: "module",
        has_children,
    });
    if collapsed.contains(path) {
        return;
    }
    stack.push(module.name.as_str().to_string());
    for inst in &module.sub_instances {
        if out.len() >= limit {
            break;
        }
        let child_path = format!("{}.{}", path, inst.instance_name.as_str());
        let child_module_name = inst.module_name.as_str().to_string();
        let child = design.modules.get(&inst.module_name);
        let label = format!("{} : {}", inst.instance_name.as_str(), child_module_name);
        out.push(TreeRow {
            depth: depth + 1,
            path: child_path.clone(),
            label,
            kind: "instance",
            has_children: child.map(|m| !m.sub_instances.is_empty()).unwrap_or(false),
        });
        if let Some(child_module) = child {
            if !stack.contains(&child_module_name) {
                flatten(
                    design,
                    child_module,
                    &child_path,
                    depth + 2,
                    collapsed,
                    stack,
                    out,
                    limit,
                );
            }
        }
    }
    // Sinyal level ini (maks 16 per module agar tidak membanjiri tree).
    for sig in module.signals.iter().take(16) {
        if out.len() >= limit {
            break;
        }
        let sig_path = format!("{}.{}", path, sig.name.as_str());
        out.push(TreeRow {
            depth: depth + 1,
            path: sig_path,
            label: format!("• {} [{}]", sig.name.as_str(), sig.width),
            kind: "signal",
            has_children: false,
        });
    }
    stack.pop();
}

fn find_instance<'a>(
    design: &'a IrDesign,
    path: &str,
) -> Option<(&'a mivon_ir::IrInstance, Option<&'a IrModule>)> {
    let top = &design.top;
    let mut rest = path.strip_prefix(top.name.as_str())?;
    rest = rest.strip_prefix('.')?;
    let mut module: &IrModule = top;
    let mut current: Option<&mivon_ir::IrInstance> = None;
    for seg in rest.split('.') {
        let inst = module
            .sub_instances
            .iter()
            .find(|i| i.instance_name.as_str() == seg)?;
        current = Some(inst);
        module = design.modules.get(&inst.module_name)?;
    }
    current.map(|i| (i, Some(module)))
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let Some(design) = &state.design else {
        return super::no_design(PageId::SynthDesignHierarchy);
    };
    let filter = state.synth_filter.to_lowercase();
    let mut rows = Vec::new();
    let mut stack = Vec::new();
    flatten(
        design,
        &design.top,
        design.top.name.as_str(),
        0,
        &state.hierarchy_collapsed,
        &mut stack,
        &mut rows,
        400,
    );
    let total = rows.len();
    let filtered: Vec<&TreeRow> = rows
        .iter()
        .filter(|r| {
            filter.is_empty()
                || r.label.to_lowercase().contains(&filter)
                || r.path.to_lowercase().contains(&filter)
        })
        .collect();
    let visible = filtered.len().min(200);

    let mut tree = div().flex().flex_col();
    if filtered.is_empty() {
        tree = tree.child(common::empty_state("Tidak ada node cocok filter"));
    } else {
        for row in filtered.iter().take(visible) {
            let selected = state.selected_row == Some(SelectedRow::SynthInstance(row.path.clone()));
            let indent = 16.0 * row.depth as f32;
            let mut line = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            let path_click = row.path.clone();
            line = line.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::SynthInstance(path_click.clone()));
                    cx.notify();
                }),
            );
            let path_toggle = row.path.clone();
            let toggle = if row.kind == "module" && row.has_children {
                div()
                    .w(px(18.0))
                    .flex_shrink_0()
                    .text_color(theme::text_muted())
                    .child(if state.hierarchy_collapsed.contains(&row.path) {
                        "▸"
                    } else {
                        "▾"
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let state = this.state_mut();
                            if !state.hierarchy_collapsed.remove(&path_toggle) {
                                state.hierarchy_collapsed.insert(path_toggle.clone());
                            }
                            cx.notify();
                        }),
                    )
            } else {
                div().w(px(18.0)).flex_shrink_0().child("·")
            };
            tree = tree.child(
                line.child(div().w(px(indent)).flex_shrink_0())
                    .child(toggle)
                    .child(common::flex_cell(row.label.clone()))
                    .child(common::col(row.kind, 72.0)),
            );
        }
        if filtered.len() > visible {
            tree = tree.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("… {} node lainnya", filtered.len() - visible)),
            );
        }
    }

    common::page(
        PageId::SynthDesignHierarchy,
        format!("{} node · top {}", total, design.top.name.as_str()),
    )
    .child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .flex_shrink_0()
            .px(px(theme::SP3))
            .py(px(theme::SP2))
            .child(filter_box(&state.synth_filter)),
    )
    .child(
        scroll_body("synth-hierarchy-scroll")
            .py(px(theme::SP3))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Hierarchy"))
                            .child(common::col("Kind", 72.0)),
                    )
                    .child(tree),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let Some(design) = &state.design else {
        return div()
            .flex()
            .flex_col()
            .child(common::kv("Design", "—"))
            .into_any_element();
    };
    if let Some(SelectedRow::SynthInstance(path)) = &state.selected_row {
        if let Some((inst, module)) = find_instance(design, path) {
            let children = module
                .map(|m| {
                    m.sub_instances
                        .iter()
                        .map(|i| i.instance_name.as_str().to_string())
                        .take(6)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let signals = module.map(|m| m.signals.len()).unwrap_or(0);
            let ports = module
                .map(|m| m.inputs.len() + m.outputs.len() + m.inouts.len())
                .unwrap_or(0);
            let cells = state
                .synth_data
                .as_ref()
                .map(|d| d.netlist_cells.len())
                .unwrap_or(0);
            let file = state
                .compile_info
                .as_ref()
                .and_then(|ci| ci.module_files.get(inst.module_name.as_str()))
                .map(|p| common::rel_path(p, state.project_root.as_deref()))
                .unwrap_or_else(|| "—".to_string());
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Node: {}", path)),
                )
                .child(common::kv("Type", "module instance"))
                .child(common::kv("Module", inst.module_name.as_str().to_string()))
                .child(common::kv(
                    "Children",
                    if children.is_empty() {
                        "0".to_string()
                    } else {
                        format!(
                            "{} ({})",
                            module.map(|m| m.sub_instances.len()).unwrap_or(0),
                            children
                        )
                    },
                ))
                .child(common::kv(
                    "Signals",
                    format!("{} · ports {}", signals, ports),
                ))
                .child(common::kv(
                    "Cells (synth total)",
                    format!("{} (flat)", cells),
                ))
                .child(common::kv("Source", format!("{}:{}", file, inst.line)))
                .into_any_element();
        }
        if path == design.top.name.as_str() {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Node: {}", path)),
                )
                .child(common::kv("Type", "module (top)"))
                .child(common::kv(
                    "Children",
                    design.top.sub_instances.len().to_string(),
                ))
                .child(common::kv(
                    "Signals",
                    format!(
                        "{} · ports {}",
                        design.top.signals.len(),
                        design.top.inputs.len()
                            + design.top.outputs.len()
                            + design.top.inouts.len()
                    ),
                ))
                .child(common::kv(
                    "Cells (synth)",
                    state
                        .synth_data
                        .as_ref()
                        .map(|d| d.netlist_cells.len().to_string())
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Top", design.top.name.as_str().to_string()))
        .child(common::kv(
            "Modules",
            (1 + design.modules.len()).to_string(),
        ))
        .child(common::kv(
            "Instances",
            design.top.sub_instances.len().to_string(),
        ))
        .into_any_element()
}
