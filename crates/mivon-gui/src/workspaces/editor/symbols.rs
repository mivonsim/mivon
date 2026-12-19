//! 04 — Symbol Search: pencarian symbol lintas project dari index compile.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;

#[derive(Debug, Clone)]
pub struct SymbolEntry {
    pub name: String,
    pub kind: &'static str,
    pub file: Option<std::path::PathBuf>,
    pub line: usize,
}

/// Daftar symbol project dari `CompileInfo` (module, package, interface,
/// parameter, macro, instance). Real — kosong bila belum compile.
pub fn project_symbols(state: &GuiState) -> Vec<SymbolEntry> {
    let Some(ci) = &state.compile_info else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in &ci.modules {
        out.push(SymbolEntry {
            name: m.clone(),
            kind: "module",
            file: ci.module_files.get(m).cloned(),
            line: 0,
        });
    }
    for p in &ci.packages {
        out.push(SymbolEntry {
            name: p.clone(),
            kind: "package",
            file: ci.symbol_files.get(p).cloned(),
            line: 0,
        });
    }
    for itf in &ci.interfaces {
        out.push(SymbolEntry {
            name: itf.clone(),
            kind: "interface",
            file: ci.symbol_files.get(itf).cloned(),
            line: 0,
        });
    }
    for param in &ci.param_index {
        out.push(SymbolEntry {
            name: param.name.clone(),
            kind: "parameter",
            file: Some(param.file.clone()),
            line: 0,
        });
    }
    for mac in &ci.macro_index {
        out.push(SymbolEntry {
            name: mac.name.clone(),
            kind: "macro",
            file: Some(mac.file.clone()),
            line: mac.line,
        });
    }
    for inst in &ci.instance_index {
        out.push(SymbolEntry {
            name: inst.name.clone(),
            kind: "instance",
            file: Some(inst.file.clone()),
            line: inst.line,
        });
    }
    out.sort_by(|a, b| a.kind.cmp(b.kind).then_with(|| a.name.cmp(&b.name)));
    out
}

pub fn render(state: &GuiState, shell: &WorkspaceShell, cx: &mut Context<MivonApp>) -> AnyElement {
    let query = state.global_search_query.to_lowercase();
    let all = project_symbols(state);
    let total = all.len();
    let filtered: Vec<SymbolEntry> = if query.is_empty() {
        all
    } else {
        all.into_iter()
            .filter(|s| s.name.to_lowercase().contains(&query))
            .collect()
    };
    let visible = filtered.len().min(150);
    let hidden = filtered.len().saturating_sub(visible);

    let mut rows = div().flex().flex_col();
    if filtered.is_empty() {
        rows = rows.child(common::empty_state(if total == 0 {
            "Belum ada symbol — compile project dulu (F7)"
        } else {
            "Tidak ada symbol cocok"
        }));
    } else {
        for (idx, sym) in filtered.iter().take(visible).enumerate() {
            let selected =
                state.selected_row == Some(crate::state::SelectedRow::Symbol(sym.name.clone()));
            let file_label = sym
                .file
                .as_ref()
                .map(|p| common::rel_path(p, state.project_root.as_deref()))
                .unwrap_or_else(|| "—".to_string());
            let name = sym.name.clone();
            let kind = sym.kind;
            let file = sym.file.clone();
            let line = sym.line;
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(crate::state::SelectedRow::Symbol(name.clone()));
                    if let Some(path) = file.clone() {
                        if path.is_file() {
                            let _ = this.open_source(path);
                            if line > 0 {
                                this.goto_line(line.saturating_sub(1));
                            }
                        }
                    }
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::col(format!("{}", idx + 1), 32.0))
                    .child(common::flex_cell(sym.name.clone()))
                    .child(common::col(kind, 88.0))
                    .child(common::flex_cell(file_label))
                    .child(common::col(
                        if sym.line > 0 {
                            format!("L{}", sym.line)
                        } else {
                            "—".to_string()
                        },
                        52.0,
                    )),
            );
        }
        if hidden > 0 {
            rows = rows.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("… {} symbol lainnya", hidden)),
            );
        }
    }

    common::page(
        PageId::EditorSymbolSearch,
        format!("{} symbol · {} ditampilkan", total, visible),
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
            .child(
                div()
                    .flex_1()
                    .px(px(theme::SP2))
                    .py(px(4.0))
                    .rounded_lg()
                    .bg(theme::card_alt())
                    .border_1()
                    .border_color(theme::border())
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child(if query.is_empty() {
                        "Cari symbol…".to_string()
                    } else {
                        format!("Cari: {}", state.global_search_query)
                    }),
            )
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!(
                        "File aktif: {}",
                        shell
                            .active_source
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "—".to_string())
                    )),
            ),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .id("page-scroll")
            .overflow_y_scroll()
            .px(px(theme::SP3))
            .child(
                table::header_row()
                    .child(common::col("#", 32.0))
                    .child(common::flex_cell("Name"))
                    .child(common::col("Kind", 88.0))
                    .child(common::flex_cell("File"))
                    .child(common::col("Line", 52.0)),
            )
            .child(rows),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, _shell: &WorkspaceShell) -> AnyElement {
    if let Some(crate::state::SelectedRow::Symbol(name)) = &state.selected_row {
        let all = project_symbols(state);
        if let Some(sym) = all.iter().find(|s| &s.name == name) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Symbol", sym.name.clone()))
                .child(common::kv("Kind", sym.kind))
                .child(common::kv(
                    "File",
                    sym.file
                        .as_ref()
                        .map(|p| common::rel_path(p, state.project_root.as_deref()))
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv("Line", sym.line.to_string()))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Symbols",
            project_symbols(state).len().to_string(),
        ))
        .into_any_element()
}
