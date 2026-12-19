//! 07 — Dependency Graph: hubungan module, package, interface.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{DepRow, GuiState};
use crate::theme;
use crate::ui::table;

use super::super::common;

/// Apakah graf dependensi punya cycle (DFS sederhana).
pub fn has_cycle(deps: &[DepRow]) -> bool {
    fn visit(node: &str, deps: &[DepRow], stack: &mut Vec<String>, done: &mut Vec<String>) -> bool {
        if stack.iter().any(|n| n == node) {
            return true;
        }
        if done.iter().any(|n| n == node) {
            return false;
        }
        stack.push(node.to_string());
        if let Some(row) = deps.iter().find(|d| d.module == node) {
            for (child, _) in &row.children {
                if visit(child, deps, stack, done) {
                    return true;
                }
            }
        }
        stack.pop();
        done.push(node.to_string());
        false
    }
    let mut done = Vec::new();
    for row in deps {
        let mut stack = Vec::new();
        if visit(&row.module, deps, &mut stack, &mut done) {
            return true;
        }
    }
    false
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let Some(ci) = &state.compile_info else {
        return common::page(PageId::EditorDependencyGraph, "belum ada data")
            .child(common::empty_state(
                "Belum ada dependency — compile dulu (F7)",
            ))
            .into_any_element();
    };

    let cycle = has_cycle(&ci.deps);
    let mut rows = div().flex().flex_col();
    if ci.deps.is_empty() {
        rows = rows.child(common::empty_state("Tidak ada dependency module"));
    } else {
        for dep in &ci.deps {
            let selected =
                state.selected_row == Some(crate::state::SelectedRow::Symbol(dep.module.clone()));
            let module = dep.module.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(crate::state::SelectedRow::Symbol(module.clone()));
                    cx.notify();
                }),
            );
            let children = dep
                .children
                .iter()
                .map(|(c, n)| format!("{} ×{}", c, n))
                .collect::<Vec<_>>()
                .join(", ");
            rows = rows.child(
                row.child(common::col("▣", 24.0))
                    .child(common::col(dep.module.clone(), 160.0))
                    .child(common::flex_cell(children)),
            );
        }
    }

    let root = state
        .design
        .as_ref()
        .map(|d| d.top.name.to_string())
        .or_else(|| ci.modules.first().cloned())
        .unwrap_or_else(|| "—".to_string());
    let tree_lines = build_tree(&ci.deps, &root, 0, &mut Vec::new());

    let mut tree_col = div().flex().flex_col().gap(px(1.0));
    if tree_lines.is_empty() {
        tree_col = tree_col.child(common::mono("(tidak ada tree)"));
    } else {
        for line in tree_lines {
            tree_col = tree_col.child(common::mono(line));
        }
    }

    common::page(
        PageId::EditorDependencyGraph,
        format!(
            "{} module · {} edge · {}",
            ci.deps.len(),
            ci.deps.iter().map(|d| d.children.len()).sum::<usize>(),
            if cycle { "CYCLE terdeteksi" } else { "acyclic" }
        ),
    )
    .child(
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(theme::SP3))
            .p(px(theme::SP3))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .child(common::card(
                        "Module dependencies",
                        div()
                            .id("dep-scroll")
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .child(
                                table::header_row()
                                    .child(common::col("", 24.0))
                                    .child(common::col("Module", 160.0))
                                    .child(common::flex_cell("Depends on")),
                            )
                            .child(rows),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(320.0))
                    .flex_shrink_0()
                    .min_h(px(0.0))
                    .child(common::card(
                        "Dependency tree",
                        div()
                            .id("dep-tree-scroll")
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .child(tree_col),
                    )),
            ),
    )
    .into_any_element()
}

fn build_tree(
    deps: &[DepRow],
    module: &str,
    depth: usize,
    visited: &mut Vec<String>,
) -> Vec<String> {
    if depth > 12 || visited.iter().any(|v| v == module) {
        return vec![format!("{}↻ {}", "  ".repeat(depth), module)];
    }
    visited.push(module.to_string());
    let mut out = vec![format!("{}▣ {}", "  ".repeat(depth), module)];
    if let Some(row) = deps.iter().find(|d| d.module == module) {
        for (child, count) in &row.children {
            if let Some(first) = build_tree(deps, child, depth + 1, visited)
                .into_iter()
                .next()
            {
                out.push(format!("{} (×{})", first, count));
            }
        }
    }
    visited.pop();
    out
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let Some(ci) = &state.compile_info else {
        return common::empty_state("Belum ada data").into_any_element();
    };
    let selected = match &state.selected_row {
        Some(crate::state::SelectedRow::Symbol(name)) => name.clone(),
        _ => state
            .design
            .as_ref()
            .map(|d| d.top.name.to_string())
            .unwrap_or_else(|| "—".to_string()),
    };
    let outgoing = ci.deps.iter().find(|d| d.module == selected);
    let incoming = ci.rev_deps.iter().find(|d| d.module == selected);

    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Module", selected.clone()))
        .child(common::kv(
            "Depends on",
            outgoing
                .map(|d| {
                    d.children
                        .iter()
                        .map(|(c, n)| format!("{} ×{}", c, n))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "Used by",
            incoming
                .map(|d| {
                    d.children
                        .iter()
                        .map(|(c, n)| format!("{} ×{}", c, n))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_else(|| "—".to_string()),
        ));
    if let Some(file) = ci.module_files.get(&selected) {
        col = col.child(common::kv("File", file.display().to_string()));
    }
    col.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acyclic_graph_detected() {
        let deps = vec![
            DepRow {
                module: "top".into(),
                children: vec![("cpu".into(), 1)],
            },
            DepRow {
                module: "cpu".into(),
                children: vec![],
            },
        ];
        assert!(!has_cycle(&deps));
    }

    #[test]
    fn cycle_graph_detected() {
        let deps = vec![
            DepRow {
                module: "a".into(),
                children: vec![("b".into(), 1)],
            },
            DepRow {
                module: "b".into(),
                children: vec![("a".into(), 1)],
            },
        ];
        assert!(has_cycle(&deps));
    }
}
