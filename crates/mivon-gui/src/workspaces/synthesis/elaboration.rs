//! 23 — Elaboration: elaborasi parameter dan hierarchy.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::scroll_body;

fn format_params(map: &std::collections::HashMap<mivon_core::intern::Symbol, i64>) -> String {
    if map.is_empty() {
        return "—".to_string();
    }
    let mut items: Vec<String> = map
        .iter()
        .map(|(k, v)| format!("{}={}", k.as_str(), v))
        .collect();
    items.sort();
    items.join(", ")
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let Some(design) = &state.design else {
        return super::no_design(PageId::SynthElaboration);
    };
    let top = &design.top;
    let top_name = top.name.as_str().to_string();
    let module_count = 1 + design.modules.len();
    let param_decls = state
        .compile_info
        .as_ref()
        .map(|ci| ci.param_index.len())
        .unwrap_or(0);
    let param_overrides: usize = top
        .sub_instances
        .iter()
        .map(|inst| inst.param_map.len())
        .sum();

    let mut inst_rows = div().flex().flex_col();
    if top.sub_instances.is_empty() {
        inst_rows = inst_rows.child(common::empty_state(
            "Tidak ada sub-instance pada top module",
        ));
    } else {
        for (idx, inst) in top.sub_instances.iter().take(120).enumerate() {
            let name = inst.instance_name.as_str().to_string();
            let selected = state.selected_row == Some(SelectedRow::SynthInstance(name.clone()));
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::SynthInstance(name.clone()));
                    cx.notify();
                }),
            );
            let file = state
                .compile_info
                .as_ref()
                .and_then(|ci| ci.module_files.get(inst.module_name.as_str()))
                .map(|p| common::rel_path(p, state.project_root.as_deref()))
                .unwrap_or_else(|| "—".to_string());
            inst_rows = inst_rows.child(
                row.child(common::col(format!("{:02}", idx + 1), 32.0))
                    .child(common::flex_cell(inst.instance_name.as_str().to_string()))
                    .child(common::flex_cell(inst.module_name.as_str().to_string()))
                    .child(common::flex_cell(format_params(&inst.param_map)))
                    .child(common::col(
                        format!("{}:{}", file, inst.line),
                        170.0,
                    )),
            );
        }
        if top.sub_instances.len() > 120 {
            inst_rows = inst_rows.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!(
                        "… {} instance lainnya",
                        top.sub_instances.len() - 120
                    )),
            );
        }
    }

    let mut param_rows = div().flex().flex_col();
    if param_decls == 0 && param_overrides == 0 {
        param_rows = param_rows.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Tidak ada parameter terindeks"),
        );
    } else {
        if let Some(ci) = &state.compile_info {
            for p in ci.param_index.iter().take(80) {
                param_rows = param_rows.child(
                    table::body_row()
                        .child(common::flex_cell(p.name.clone()))
                        .child(common::col(p.module.clone(), 140.0))
                        .child(common::flex_cell(common::rel_path(
                            &p.file,
                            state.project_root.as_deref(),
                        )))
                        .child(common::col("decl", 72.0)),
                );
            }
        }
        for inst in top.sub_instances.iter().take(80) {
            let mut entries: Vec<(String, i64)> = inst
                .param_map
                .iter()
                .map(|(k, v)| (k.as_str().to_string(), *v))
                .collect();
            entries.sort();
            for (name, value) in entries {
                param_rows = param_rows.child(
                    table::body_row()
                        .child(common::flex_cell(name))
                        .child(common::col(
                            inst.instance_name.as_str().to_string(),
                            140.0,
                        ))
                        .child(common::flex_cell(value.to_string()))
                        .child(common::col("override", 72.0)),
                );
            }
        }
    }

    common::page(
        PageId::SynthElaboration,
        format!(
            "top {} · {} module · {} param",
            top_name,
            module_count,
            param_decls + param_overrides
        ),
    )
    .child(
        scroll_body("synth-elab-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Summary",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(common::kv("Top", top_name.clone()))
                    .child(common::kv("Modules", module_count.to_string()))
                    .child(common::kv("Instances", top.sub_instances.len().to_string()))
                    .child(common::kv(
                        "Params resolved",
                        (param_decls + param_overrides).to_string(),
                    ))
                    .child(common::kv(
                        "Signals (top)",
                        top.signals.len().to_string(),
                    )),
            ))
            .child(common::card(
                "Instances",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("#", 32.0))
                            .child(common::flex_cell("Instance"))
                            .child(common::flex_cell("Module"))
                            .child(common::flex_cell("Params"))
                            .child(common::col("Source", 170.0)),
                    )
                    .child(inst_rows),
            ))
            .child(common::card(
                "Parameter table",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Name"))
                            .child(common::col("Module/Instance", 140.0))
                            .child(common::flex_cell("Value / File"))
                            .child(common::col("Source", 72.0)),
                    )
                    .child(param_rows),
            )),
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
    let top = &design.top;
    if let Some(SelectedRow::SynthInstance(name)) = &state.selected_row {
        if let Some(inst) = top
            .sub_instances
            .iter()
            .find(|i| i.instance_name.as_str() == name.as_str())
        {
            let module = design.modules.get(&inst.module_name);
            let signals = module.map(|m| m.signals.len()).unwrap_or(0);
            let ports = module
                .map(|m| m.inputs.len() + m.outputs.len() + m.inouts.len())
                .unwrap_or(inst.port_map.len());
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
                        .child(format!("Instance: {}", inst.instance_name.as_str())),
                )
                .child(common::kv("Module", inst.module_name.as_str().to_string()))
                .child(common::kv("Params", format_params(&inst.param_map)))
                .child(common::kv("Ports", ports.to_string()))
                .child(common::kv("Signals", signals.to_string()))
                .child(common::kv(
                    "Source",
                    format!("{}:{}", file, inst.line),
                ))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Top", top.name.as_str().to_string()))
        .child(common::kv("Instances", top.sub_instances.len().to_string()))
        .child(common::kv("Signals", top.signals.len().to_string()))
        .child(common::kv(
            "Modules",
            (1 + design.modules.len()).to_string(),
        ))
        .into_any_element()
}
