//! 05 — Code Intelligence: autocomplete candidates, type resolution, port
//! connection suggestions, dan konteks token di posisi kursor.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, IntoElement};

use crate::app::navigation::PageId;
use crate::app::workspace::WorkspaceShell;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::editor::token_at;

const SYSTEM_FUNCTIONS: [&str; 7] = [
    "$clog2", "$bits", "$size", "$left", "$right", "$low", "$high",
];

pub fn render(state: &GuiState, shell: &WorkspaceShell) -> AnyElement {
    let context_token = shell
        .source_text
        .as_deref()
        .and_then(|t| token_at(t, state.editor_cursor_line, state.editor_cursor_col))
        .unwrap_or_else(|| "—".to_string());

    // 1. Autocomplete candidates dari symbol project + system functions.
    let mut candidates: Vec<(String, &'static str)> = Vec::new();
    if let Some(ci) = &state.compile_info {
        for m in &ci.modules {
            candidates.push((m.clone(), "module"));
        }
        for p in &ci.packages {
            candidates.push((p.clone(), "package"));
        }
        for param in &ci.param_index {
            candidates.push((param.name.clone(), "parameter"));
        }
        for mac in &ci.macro_index {
            candidates.push((mac.name.clone(), "macro"));
        }
    }
    for f in SYSTEM_FUNCTIONS {
        candidates.push((f.to_string(), "system fn"));
    }
    let visible_candidates = candidates.len().min(60);

    let mut candidate_col = div().flex().flex_col();
    for (name, kind) in candidates.iter().take(visible_candidates) {
        candidate_col = candidate_col.child(
            table::body_row()
                .child(common::flex_cell(name.clone()))
                .child(common::col((*kind).to_string(), 90.0)),
        );
    }
    if candidates.is_empty() {
        candidate_col = candidate_col.child(common::empty_state(
            "Belum ada kandidat — compile project dulu",
        ));
    }

    // 2. Type resolution table dari signal_info compile.
    let mut type_col = div().flex().flex_col();
    if let Some(ci) = &state.compile_info {
        let mut entries: Vec<(&String, &(String, usize))> = ci.signal_info.iter().collect();
        entries.sort_by(|a, b| a.0.cmp(b.0));
        let total = entries.len();
        for (name, (kind, width)) in entries.iter().take(60) {
            type_col = type_col.child(
                table::body_row()
                    .child(common::flex_cell((*name).clone()))
                    .child(common::col((*kind).to_string(), 90.0))
                    .child(common::col(format!("{} bit", width), 72.0))
                    .child(common::col(
                        ci.ref_counts.get(*name).copied().unwrap_or(0).to_string(),
                        60.0,
                    )),
            );
        }
        if total > 60 {
            type_col = type_col.child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("… {} signal lainnya", total - 60)),
            );
        }
        if total == 0 {
            type_col = type_col.child(common::empty_state("Tidak ada signal ter-resolve"));
        }
    } else {
        type_col = type_col.child(common::empty_state("Belum ada design — compile dulu (F7)"));
    }

    // 3. Port connection suggestions dari top module (design).
    let mut port_col = div().flex().flex_col().gap(px(1.0));
    if let Some(design) = &state.design {
        let top = &design.top;
        let mut any = false;
        for sig_id in &top.inputs {
            if let Some(sig) = top.signals.get(*sig_id) {
                any = true;
                port_col = port_col.child(common::mono(format!(
                    "input  {}  ({} bit)",
                    sig.name, sig.width
                )));
            }
        }
        for sig_id in &top.outputs {
            if let Some(sig) = top.signals.get(*sig_id) {
                any = true;
                port_col = port_col.child(common::mono(format!(
                    "output {}  ({} bit)",
                    sig.name, sig.width
                )));
            }
        }
        for sig_id in &top.inouts {
            if let Some(sig) = top.signals.get(*sig_id) {
                any = true;
                port_col = port_col.child(common::mono(format!(
                    "inout  {}  ({} bit)",
                    sig.name, sig.width
                )));
            }
        }
        if !any {
            port_col = port_col.child(common::empty_state("Top module tidak punya port"));
        }
    } else {
        port_col = port_col.child(common::empty_state("Belum ada design — compile dulu (F7)"));
    }

    common::page(
        PageId::EditorIntelligence,
        format!("context: {}", context_token),
    )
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
                "Autocomplete candidates",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Name"))
                            .child(common::col("Kind", 90.0)),
                    )
                    .child(candidate_col),
            ))
            .child(common::card(
                "Type resolution",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Name"))
                            .child(common::col("Type", 90.0))
                            .child(common::col("Width", 72.0))
                            .child(common::col("Refs", 60.0)),
                    )
                    .child(type_col),
            ))
            .child(common::card("Port connection suggestions", port_col)),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState, shell: &WorkspaceShell) -> AnyElement {
    let token = shell
        .source_text
        .as_deref()
        .and_then(|t| token_at(t, state.editor_cursor_line, state.editor_cursor_col))
        .unwrap_or_else(|| "—".to_string());
    let resolved = state
        .compile_info
        .as_ref()
        .and_then(|ci| ci.signal_info.get(&token).cloned());
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Token", token.clone()))
        .child(common::kv(
            "Cursor",
            format!(
                "Ln {} Col {}",
                state.editor_cursor_line + 1,
                state.editor_cursor_col + 1
            ),
        ))
        .child(common::kv(
            "Resolved",
            resolved
                .map(|(k, w)| format!("{} ({} bit)", k, w))
                .unwrap_or_else(|| "—".to_string()),
        ));
    if let Some(ci) = &state.compile_info {
        col = col
            .child(common::kv("Signals", ci.signal_info.len().to_string()))
            .child(common::kv("Params", ci.param_index.len().to_string()))
            .child(common::kv("Macros", ci.macro_index.len().to_string()));
    }
    col.into_any_element()
}
