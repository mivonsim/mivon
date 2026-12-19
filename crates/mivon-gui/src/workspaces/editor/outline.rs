//! 03 — Outline: navigasi module, interface, package, function, task,
//! signal, dan parameter dari source aktif + project.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;

use super::super::common;

#[derive(Debug, Clone)]
pub struct OutlineItem {
    pub kind: &'static str,
    pub name: String,
    pub line: usize,
    pub depth: usize,
}

/// Ekstrak outline dari teks sumber (deklarasi module/interface/package/
/// function/task/class/typedef/parameter/signal/port).
pub fn outline_of(text: &str) -> Vec<OutlineItem> {
    let mut items = Vec::new();
    let mut depth = 0usize;
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('*') {
            continue;
        }
        if line.starts_with("endmodule")
            || line.starts_with("endinterface")
            || line.starts_with("endpackage")
            || line.starts_with("endfunction")
            || line.starts_with("endtask")
            || line.starts_with("endclass")
        {
            depth = depth.saturating_sub(1);
            continue;
        }
        let keyword = line.split_whitespace().next().unwrap_or("");
        let kind = match keyword {
            "module" => Some(("module", 0usize, true)),
            "interface" => Some(("interface", 0usize, true)),
            "package" => Some(("package", 0usize, true)),
            "class" => Some(("class", 1usize, true)),
            "function" => Some(("function", 1usize, false)),
            "task" => Some(("task", 1usize, false)),
            "typedef" => Some(("typedef", 1usize, false)),
            "parameter" | "localparam" => Some(("param", 1usize, false)),
            "input" | "output" | "inout" => Some(("port", 1usize, false)),
            "logic" | "wire" | "reg" | "bit" | "int" | "integer" => Some(("signal", 1usize, false)),
            _ => None,
        };
        let Some((kind, base_depth, opens)) = kind else {
            continue;
        };
        let name = extract_name(line, keyword);
        if name.is_empty() {
            continue;
        }
        items.push(OutlineItem {
            kind,
            name,
            line: idx + 1,
            depth: depth + base_depth,
        });
        if opens {
            depth += 1;
        }
        if items.len() >= 300 {
            break;
        }
    }
    items
}

fn extract_name(line: &str, keyword: &str) -> String {
    let rest = line[keyword.len()..].trim_start();
    // Lewati modifier tipe (automatic, logic [7:0], dll.) hingga identifier
    // terakhir sebelum `(`/`;`/`=`/`[`/`,`.
    let cut = rest.find(['(', ';', '=', ',', '{']).unwrap_or(rest.len());
    let head = &rest[..cut];
    head.split_whitespace()
        .last()
        .unwrap_or("")
        .trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .to_string()
}

pub fn render(state: &GuiState, shell: &WorkspaceShell, cx: &mut Context<MivonApp>) -> AnyElement {
    let items = shell
        .source_text
        .as_deref()
        .map(outline_of)
        .unwrap_or_default();

    let mut file_col = div().flex().flex_col().gap(px(1.0));
    if items.is_empty() {
        file_col = file_col.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Tidak ada symbol di file aktif"),
        );
    } else {
        for (i, item) in items.iter().enumerate() {
            let selected = state.selected_row == Some(crate::state::SelectedRow::Outline(i));
            let label = format!(
                "{}{}  ({})  L{}",
                "  ".repeat(item.depth),
                item.name,
                item.kind,
                item.line
            );
            let line = item.line;
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(2.0))
                .rounded_lg()
                .bg(if selected {
                    theme::accent_soft()
                } else {
                    theme::bg()
                })
                .text_color(if selected {
                    theme::accent()
                } else {
                    theme::text_muted()
                })
                .text_size(px(theme::FONT_SM))
                .child(label);
            if !selected {
                row = row.hover(|style| style.bg(theme::row_hover()));
            }
            file_col = file_col.child(row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(crate::state::SelectedRow::Outline(i));
                    this.goto_line(line.saturating_sub(1));
                    cx.notify();
                }),
            ));
        }
    }

    let mut project_col = div().flex().flex_col().gap(px(1.0));
    if let Some(ci) = &state.compile_info {
        let mut any = false;
        for m in &ci.modules {
            any = true;
            project_col = project_col.child(common::mono(format!("▣ {}  module", m)));
        }
        for p in &ci.packages {
            any = true;
            project_col = project_col.child(common::mono(format!("◈ {}  package", p)));
        }
        for itf in &ci.interfaces {
            any = true;
            project_col = project_col.child(common::mono(format!("◇ {}  interface", itf)));
        }
        if !any {
            project_col = project_col.child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_SM))
                    .child("Belum ada symbol project — compile dulu"),
            );
        }
    } else {
        project_col = project_col.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Belum ada data project — compile dulu (F7)"),
        );
    }

    common::page(
        PageId::EditorOutline,
        format!(
            "{} symbol file · {} module",
            items.len(),
            state
                .compile_info
                .as_ref()
                .map(|c| c.modules.len())
                .unwrap_or(0)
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
                    .gap(px(theme::SP2))
                    .child(common::card(
                        "File aktif",
                        div()
                            .id("outline-file-scroll")
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .child(file_col),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .gap(px(theme::SP2))
                    .child(common::card(
                        "Project",
                        div()
                            .id("outline-project-scroll")
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .child(project_col),
                    )),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, shell: &WorkspaceShell) -> AnyElement {
    let items = shell
        .source_text
        .as_deref()
        .map(outline_of)
        .unwrap_or_default();
    if let Some(crate::state::SelectedRow::Outline(i)) = &state.selected_row {
        if let Some(item) = items.get(*i) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Symbol", item.name.clone()))
                .child(common::kv("Kind", item.kind))
                .child(common::kv("Line", item.line.to_string()))
                .child(common::kv("Depth", item.depth.to_string()))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("File items", items.len().to_string()))
        .child(common::kv(
            "Project modules",
            state
                .compile_info
                .as_ref()
                .map(|c| c.modules.len().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_finds_module_ports_and_functions() {
        let src = "module top(\n  input logic clk,\n  output logic ready\n);\nfunction int f(int a);\nendfunction\nendmodule\n";
        let items = outline_of(src);
        let kinds: Vec<_> = items.iter().map(|i| (i.kind, i.name.as_str())).collect();
        assert!(kinds.contains(&("module", "top")));
        assert!(kinds.contains(&("port", "clk")));
        assert!(kinds.contains(&("port", "ready")));
        assert!(kinds.contains(&("function", "f")));
    }

    #[test]
    fn outline_empty_source_yields_empty() {
        assert!(outline_of("").is_empty());
    }
}
