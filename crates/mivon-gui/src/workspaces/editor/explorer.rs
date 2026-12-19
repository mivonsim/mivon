//! 01 — Explorer: file tree project + badge role file.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;

pub fn render(state: &GuiState, shell: &WorkspaceShell, cx: &mut Context<MivonApp>) -> AnyElement {
    let filter = state.design_filter.to_lowercase();
    let mut files = Vec::new();
    common::collect_files(&state.files, &mut files, 400);
    let total = files.len();
    let mut shown: Vec<std::path::PathBuf> = files
        .into_iter()
        .filter(|p| filter.is_empty() || p.to_string_lossy().to_lowercase().contains(&filter))
        .collect();
    // File aktif paling atas, lalu urut kedalaman path.
    shown.sort_by(|a, b| {
        let a_active = shell.active_source.as_deref() == Some(a.as_path());
        let b_active = shell.active_source.as_deref() == Some(b.as_path());
        b_active
            .cmp(&a_active)
            .then_with(|| a.components().count().cmp(&b.components().count()))
            .then_with(|| a.cmp(b))
    });
    let visible = shown.len().min(120);
    let hidden = shown.len().saturating_sub(visible);

    let mut rows = div().flex().flex_col();
    if shown.is_empty() {
        rows = rows.child(common::empty_state(
            "Tidak ada file — buka project (Ctrl+O)",
        ));
    } else {
        for path in shown.iter().take(visible) {
            let selected = shell.active_source.as_deref() == Some(path.as_path());
            let label = common::rel_path(path, state.project_root.as_deref());
            let role = common::file_role(path);
            let selected_path = path.clone();
            let mut row = table::body_row().on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if let Err(error) = this.open_source(selected_path.clone()) {
                        this.log(error);
                    }
                    cx.notify();
                }),
            );
            if selected {
                row = table::selected_row().on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener({
                        let p = path.clone();
                        move |this, _, _, cx| {
                            if let Err(error) = this.open_source(p.clone()) {
                                this.log(error);
                            }
                            cx.notify();
                        }
                    }),
                );
            }
            rows = rows.child(
                row.child(common::col(role, 42.0))
                    .child(common::flex_cell(label))
                    .child(common::col(
                        path.file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        160.0,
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
                    .child(format!("… {} file lainnya", hidden)),
            );
        }
    }

    common::page(
        crate::app::navigation::PageId::EditorExplorer,
        format!("{} file · {} ditampilkan", total, visible),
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
                    .child(if state.design_filter.is_empty() {
                        "Filter file…".to_string()
                    } else {
                        format!("Filter: {}", state.design_filter)
                    }),
            )
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child("Tree · Flat"),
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
                    .child(common::col("Role", 42.0))
                    .child(common::flex_cell("Path"))
                    .child(common::col("File", 160.0)),
            )
            .child(rows),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, shell: &WorkspaceShell) -> AnyElement {
    let Some(path) = shell.active_source.as_deref() else {
        return common::empty_state("Pilih file di Explorer").into_any_element();
    };
    let rel = common::rel_path(path, state.project_root.as_deref());
    let lines = shell
        .source_text
        .as_deref()
        .map(|t| t.lines().count())
        .unwrap_or(0);
    let module = state
        .compile_info
        .as_ref()
        .and_then(|ci| {
            ci.module_files
                .iter()
                .find(|(_, p)| p.as_path() == path)
                .map(|(m, _)| m.clone())
        })
        .unwrap_or_else(|| "—".to_string());
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(kv_line("File", rel))
        .child(kv_line("Role", common::file_role(path)))
        .child(kv_line("Lines", lines.to_string()))
        .child(kv_line("Module", module))
        .child(kv_line(
            "Size",
            format!(
                "{} B",
                std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
            ),
        ))
        .into_any_element()
}

fn kv_line(label: &str, value: impl Into<String>) -> impl IntoElement {
    common::kv(label, value)
}
