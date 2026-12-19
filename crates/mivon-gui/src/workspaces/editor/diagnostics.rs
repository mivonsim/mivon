//! 06 — Lint & Diagnostics: deteksi kesalahan RTL/SV/SVH dan warning.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{DiagEntry, DiagLevel, GuiState};
use crate::theme;
use crate::ui::table;

use super::super::common;

/// Gabungkan diagnostik compile/lint/simulasi menjadi satu daftar.
pub fn all_diagnostics(state: &GuiState) -> Vec<&DiagEntry> {
    let mut out: Vec<&DiagEntry> = state.diagnostics.iter().collect();
    if let Some(ci) = &state.compile_info {
        for d in &ci.lint {
            let duplicate = out
                .iter()
                .any(|e| e.file == d.file && e.line == d.line && e.message == d.message);
            if !duplicate {
                out.push(d);
            }
        }
    }
    out
}

pub fn severity_label(level: DiagLevel) -> &'static str {
    match level {
        DiagLevel::Fatal => "FATAL",
        DiagLevel::Bug => "BUG",
        DiagLevel::Error => "ERR",
        DiagLevel::Warning => "WARN",
        DiagLevel::Note => "NOTE",
        DiagLevel::Info => "INFO",
        DiagLevel::Help => "HELP",
        DiagLevel::Trace => "TRACE",
        DiagLevel::Debug => "DEBUG",
    }
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let diags = all_diagnostics(state);
    let errors = diags
        .iter()
        .filter(|d| {
            matches!(
                d.level,
                DiagLevel::Fatal | DiagLevel::Bug | DiagLevel::Error
            )
        })
        .count();
    let warnings = diags
        .iter()
        .filter(|d| d.level == DiagLevel::Warning)
        .count();
    let infos = diags.len().saturating_sub(errors + warnings);
    let visible = diags.len().min(150);
    let hidden = diags.len().saturating_sub(visible);

    let mut rows = div().flex().flex_col();
    if diags.is_empty() {
        rows = rows.child(common::empty_state(
            "Tidak ada diagnostik — compile atau jalankan lint",
        ));
    } else {
        for (idx, diag) in diags.iter().take(visible).enumerate() {
            let selected = state.selected_row == Some(crate::state::SelectedRow::Diagnostic(idx));
            let file = diag.file.clone();
            let line = diag.line;
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(crate::state::SelectedRow::Diagnostic(idx));
                    if !file.is_empty() {
                        let path = std::path::PathBuf::from(&file);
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
                row.child(common::col(severity_label(diag.level), 56.0))
                    .child(common::flex_cell(format!("{}:{}", diag.file, diag.line)))
                    .child(common::flex_cell(diag.message.clone())),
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
                    .child(format!("… {} diagnostik lainnya", hidden)),
            );
        }
    }

    common::page(
        PageId::EditorLintDiagnostics,
        format!("{} error · {} warning · {} info", errors, warnings, infos),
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
                    .child(common::col("Sev", 56.0))
                    .child(common::flex_cell("Location"))
                    .child(common::flex_cell("Message")),
            )
            .child(rows),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(crate::state::SelectedRow::Diagnostic(idx)) = &state.selected_row {
        let diags = all_diagnostics(state);
        if let Some(d) = diags.get(*idx) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Severity", severity_label(d.level)))
                .child(common::kv("File", d.file.clone()))
                .child(common::kv("Line", d.line.to_string()))
                .child(common::kv("Message", d.message.clone()))
                .child(common::kv(
                    "Fix",
                    d.fix
                        .as_ref()
                        .map(|f| f.action.clone())
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .into_any_element();
        }
    }
    let diags = all_diagnostics(state);
    let errors = diags
        .iter()
        .filter(|d| {
            matches!(
                d.level,
                DiagLevel::Fatal | DiagLevel::Bug | DiagLevel::Error
            )
        })
        .count();
    let warnings = diags
        .iter()
        .filter(|d| d.level == DiagLevel::Warning)
        .count();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Total", diags.len().to_string()))
        .child(common::kv("Errors", errors.to_string()))
        .child(common::kv("Warnings", warnings.to_string()))
        .into_any_element()
}
