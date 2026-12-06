//! Design Explorer — pohon hierarki desain (module, instance, signal).
//! Dengan search/filter untuk mencari modul dan instance.

use gpui::prelude::*;
use gpui::{AnyElement, div, px, rgb, IntoElement};

use crate::state::{CompileInfo, DesignNode, GuiState};

pub struct DesignExplorerPanel;

impl DesignExplorerPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let filter = &state.design_filter;
        let nodes = Self::build_design_nodes(state);
        let filtered: Vec<&DesignNode> = if filter.is_empty() {
            nodes.iter().collect()
        } else {
            nodes
                .iter()
                .filter(|n| n.name.to_lowercase().contains(&filter.to_lowercase()))
                .collect()
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x171717))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .child("Design Explorer")
                    .child(
                        div()
                            .flex_1()
                            .child(format!(
                                "Modules: {}",
                                state
                                    .compile_info
                                    .as_ref()
                                    .map(|c| c.modules.len())
                                    .unwrap_or(0)
                            )),
                    ),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(4.0))
                            .child("🔍 ")
                            .child(div().flex_1().child(filter.clone()))
                            .text_color(rgb(0x94a3b8)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_tree(&filtered, state)),
            )
    }

    fn render_tree(nodes: &[&DesignNode], state: &GuiState) -> impl IntoElement {
        let _ = state;
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(4.0))
                    .py(px(2.0))
                    .text_color(rgb(0x888888))
                    .child("Hierarchy (klik modul untuk detail)"),
            )
            .child(Self::render_nodes(nodes, 0))
    }

    fn build_design_nodes(state: &GuiState) -> Vec<DesignNode> {
        let mut nodes = Vec::new();
        if let Some(ci) = &state.compile_info {
            let top_name = state
                .design
                .as_ref()
                .map(|d| d.top.name.to_string())
                .unwrap_or_else(|| "top".to_string());
            nodes.push(DesignNode {
                name: top_name.clone(),
                path: top_name.clone(),
                is_module: true,
                children: Self::build_module_children(ci, &top_name),
            });
            for m in &ci.modules {
                if m != &top_name {
                    nodes.push(DesignNode {
                        name: m.clone(),
                        path: m.clone(),
                        is_module: true,
                        children: Vec::new(),
                    });
                }
            }
        }
        nodes
    }

    fn build_module_children(ci: &CompileInfo, parent: &str) -> Vec<DesignNode> {
        let mut children = Vec::new();
        for dep in &ci.deps {
            if dep.module == parent {
                for (child, _count) in &dep.children {
                    children.push(DesignNode {
                        name: child.clone(),
                        path: format!("{}.{}", parent, child),
                        is_module: true,
                        children: Vec::new(),
                    });
                }
            }
        }
        children
    }

    fn render_nodes(nodes: &[&DesignNode], depth: usize) -> impl IntoElement {
        let indent = depth * 20;
        div()
            .flex()
            .flex_col()
            .children(
                nodes.iter().map(move |node| {
                    div()
                        .flex()
                        .flex_row()
                        .px(px((8 + indent) as f32))
                        .py(px(4.0))
                        .child(if node.is_module { "▣" } else { "○" })
                        .child(format!(" {}", node.name))
                        .into_any_element()
                })
            )
    }
}
