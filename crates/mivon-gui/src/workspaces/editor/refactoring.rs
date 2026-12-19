//! 08 — Refactoring: rename symbol preview, extract module, dan import
//! management (analisis nyata; apply tanpa persetujuan tidak dilakukan).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, IntoElement};

use crate::app::navigation::PageId;
use crate::app::workspace::WorkspaceShell;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::editor::token_at;

/// Target rename: symbol terpilih, atau token di kursor, atau top module.
pub fn rename_target(state: &GuiState, shell: &WorkspaceShell) -> Option<(String, &'static str)> {
    if let Some(crate::state::SelectedRow::Symbol(name)) = &state.selected_row {
        return Some((name.clone(), "symbol"));
    }
    if let Some(token) = shell
        .source_text
        .as_deref()
        .and_then(|t| token_at(t, state.editor_cursor_line, state.editor_cursor_col))
    {
        if !token.is_empty() {
            return Some((token, "token"));
        }
    }
    state
        .design
        .as_ref()
        .map(|d| (d.top.name.to_string(), "top module"))
}

/// Hitung kemunculan `target` sebagai kata utuh per file (nyata dari disk).
pub fn occurrence_preview(
    state: &GuiState,
    target: &str,
) -> Vec<(String, usize)> {
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    if let Some(ci) = &state.compile_info {
        for p in ci.module_files.values() {
            if !files.contains(p) {
                files.push(p.clone());
            }
        }
        for p in ci.symbol_files.values() {
            if !files.contains(p) {
                files.push(p.clone());
            }
        }
    }
    let mut out = Vec::new();
    for path in files.iter().take(80) {
        if let Ok(text) = std::fs::read_to_string(path) {
            let count = crate::state::word_count(&text, target);
            if count > 0 {
                out.push((
                    common::rel_path(path, state.project_root.as_deref()),
                    count,
                ));
            }
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

pub fn render(state: &GuiState, shell: &WorkspaceShell) -> AnyElement {
    let target = rename_target(state, shell);
    let mut preview_col = div().flex().flex_col();
    let mut occurrence_total = 0usize;
    if let Some((name, kind)) = &target {
        let preview = occurrence_preview(state, name);
        occurrence_total = preview.iter().map(|(_, c)| c).sum();
        if preview.is_empty() {
            preview_col = preview_col.child(common::empty_state(
                "Belum ada kemunculan di file compile — compile dulu atau pilih symbol",
            ));
        } else {
            for (file, count) in preview.iter().take(60) {
                preview_col = preview_col.child(
                    table::body_row()
                        .child(common::flex_cell(file.clone()))
                        .child(common::col(count.to_string(), 60.0)),
                );
            }
        }
        let _ = kind;
    } else {
        preview_col = preview_col.child(common::empty_state("Tidak ada target rename"));
    }

    // Import management: scan baris import di file aktif.
    let mut imports_col = div().flex().flex_col().gap(px(1.0));
    let mut import_count = 0usize;
    if let Some(text) = shell.source_text() {
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("import ") || trimmed.contains(" import ") {
                import_count += 1;
                imports_col = imports_col
                    .child(common::mono(format!("L{}  {}", idx + 1, trimmed)));
            }
        }
    }
    if import_count == 0 {
        imports_col = imports_col.child(common::empty_state(
            "Tidak ada import di file aktif",
        ));
    }

    let target_label = target
        .as_ref()
        .map(|(name, kind)| format!("{} ({})", name, kind))
        .unwrap_or_else(|| "—".to_string());

    common::page(PageId::EditorRefactoring, format!(
        "target: {} · {} kemunculan",
        target_label, occurrence_total
    ))
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(theme::SP3))
            .p(px(theme::SP3))
            .id("page-scroll")
            .overflow_y_scroll()
            .child(common::card(
                "Rename Symbol — preview",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP2))
                    .child(common::kv("Target", target_label.clone()))
                    .child(common::kv(
                        "Occurrences",
                        format!("{} lokasi di {} file", occurrence_total, occurrence_preview(state, target.as_ref().map(|(n, _)| n.as_str()).unwrap_or("")).len()),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                table::header_row()
                                    .child(common::flex_cell("File"))
                                    .child(common::col("Count", 60.0)),
                            )
                            .child(preview_col),
                    )
                    .child(
                        div()
                            .text_color(theme::text_dim())
                            .text_size(px(theme::FONT_XS))
                            .child("Apply rename dilakukan setelah review (tidak ada perubahan otomatis)."),
                    ),
            ))
            .child(common::card(
                "Extract Module",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(common::kv(
                        "File aktif",
                        shell
                            .active_source
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "—".to_string()),
                    ))
                    .child(common::kv(
                        "Selection",
                        "pilih range di Editor untuk mengekstrak module baru".to_string(),
                    )),
            ))
            .child(common::card(
                "Import Management",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(common::kv("Imports", import_count.to_string()))
                    .child(imports_col),
            )),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, shell: &WorkspaceShell) -> AnyElement {
    match rename_target(state, shell) {
        Some((name, kind)) => {
            let preview = occurrence_preview(state, &name);
            let total: usize = preview.iter().map(|(_, c)| c).sum();
            div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Target", name))
                .child(common::kv("Kind", kind))
                .child(common::kv("Occurrences", total.to_string()))
                .child(common::kv("Files", preview.len().to_string()))
                .into_any_element()
        }
        None => common::empty_state("Pilih symbol untuk refactor").into_any_element(),
    }
}
