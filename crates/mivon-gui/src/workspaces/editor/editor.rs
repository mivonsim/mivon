//! 02 — Editor: multi-tab code editor (read-only) dengan nomor baris dan
//! highlight baris aktif.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;

use super::super::common;

pub fn render(state: &GuiState, shell: &WorkspaceShell, cx: &mut Context<MivonApp>) -> AnyElement {
    let Some(path) = shell.active_source.clone() else {
        return common::page(PageId::EditorEditor, "belum ada file")
            .child(common::empty_state(
                "Belum ada file terbuka — pilih file di Explorer (Ctrl+O)",
            ))
            .into_any_element();
    };

    let mut tabs = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP1))
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(theme::SP1))
        .bg(theme::surface())
        .border_b_1()
        .border_color(theme::border())
        .overflow_hidden();
    for tab in &shell.open_tabs {
        let is_active = tab == &path;
        let name = tab
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| tab.display().to_string());
        let tab_path = tab.clone();
        let mut item = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_shrink_0()
            .gap(px(theme::SP1))
            .px(px(theme::SP2))
            .py(px(3.0))
            .rounded_lg()
            .bg(if is_active {
                theme::card()
            } else {
                theme::surface()
            })
            .border_t_1()
            .border_color(if is_active {
                theme::accent()
            } else {
                theme::surface()
            })
            .text_color(if is_active {
                theme::text()
            } else {
                theme::text_muted()
            })
            .text_size(px(theme::FONT_XS))
            .child(name);
        let close_path = tab.clone();
        item = item.child(
            div()
                .px(px(2.0))
                .text_color(theme::text_dim())
                .hover(|style| style.text_color(theme::text()))
                .child("×")
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.close_tab(&close_path);
                        cx.notify();
                    }),
                ),
        );
        if !is_active {
            item = item.hover(|style| style.bg(theme::row_hover()));
        }
        tabs = tabs.child(item.on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                let _ = this.open_source(tab_path.clone());
                cx.notify();
            }),
        ));
    }

    let body = if let Some(error) = shell.source_error() {
        div()
            .px(px(theme::SP3))
            .py(px(theme::SP2))
            .text_color(theme::danger())
            .text_size(px(theme::FONT_SM))
            .child(format!("ERR {}", error))
            .into_any_element()
    } else if let Some(text) = shell.source_text() {
        let total_lines = text.lines().count();
        let max_lines = 500usize;
        let active_line = state.editor_cursor_line.min(total_lines.saturating_sub(1));
        let mut lines_col = div().flex().flex_col();
        for (idx, line) in text.lines().take(max_lines).enumerate() {
            if !state.editor_filter.is_empty()
                && !line
                    .to_lowercase()
                    .contains(&state.editor_filter.to_lowercase())
            {
                continue;
            }
            let is_active = idx == active_line;
            let segments = crate::syntax::highlight_line(line);
            let line_no = idx;
            let mut row = div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .w_full()
                .bg(if is_active {
                    theme::accent_soft()
                } else {
                    theme::bg()
                })
                .border_l_2()
                .border_color(if is_active {
                    theme::accent()
                } else {
                    theme::bg()
                });
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.set_cursor(line_no, 0);
                    cx.notify();
                }),
            );
            lines_col = lines_col.child(
                row.child(
                    div()
                        .w(px(44.0))
                        .flex_shrink_0()
                        .pr(px(theme::SP2))
                        .text_color(theme::text_dim())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("{:>4}", idx + 1)),
                )
                .child({
                    let mut code = div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(theme::FONT_SM));
                    for seg in segments {
                        code = code.child(div().text_color(seg.color).child(seg.text));
                    }
                    code
                }),
            );
        }
        let mut col = div().flex().flex_col().flex_1().min_h(px(0.0));
        if total_lines > max_lines {
            col = col.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP3))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!(
                        "… {} baris lainnya tidak dirender (batas {} baris)",
                        total_lines - max_lines,
                        max_lines
                    )),
            );
        }
        // Minimap sederhana: strip vertikal yang menandai baris aktif.
        let mut minimap = div()
            .flex()
            .flex_col()
            .w(px(12.0))
            .flex_shrink_0()
            .py(px(2.0))
            .gap(px(1.0));
        for idx in 0..total_lines.min(max_lines) {
            let is_active = idx == active_line;
            minimap = minimap.child(div().h(px(2.0)).w_full().rounded_sm().bg(if is_active {
                theme::accent()
            } else {
                theme::border()
            }));
        }
        let scroll_row = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(theme::SP1))
            .child(
                div()
                    .id("editor-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .child(lines_col),
            )
            .child(minimap);
        col = col.child(scroll_row);
        col.into_any_element()
    } else {
        common::empty_state("File kosong").into_any_element()
    };

    let title = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());

    // Kandidat autocomplete berdasarkan token di bawah cursor.
    let token = shell
        .source_text
        .as_deref()
        .and_then(|t| token_at(t, state.editor_cursor_line, state.editor_cursor_col));
    let mut cand: Vec<String> = Vec::new();
    if let Some(tok) = token.as_ref() {
        if let Some(ci) = &state.compile_info {
            for name in ci.signal_info.keys() {
                if name.starts_with(tok) && name != tok {
                    cand.push(name.clone());
                }
            }
            for p in &ci.param_index {
                if p.name.starts_with(tok) && p.name != *tok && !cand.contains(&p.name) {
                    cand.push(p.name.clone());
                }
            }
        }
        cand.sort();
        cand.dedup();
        cand.truncate(8);
    }
    let mut cand_col = div().flex().flex_col().gap(px(1.0));
    if cand.is_empty() {
        cand_col = cand_col.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child("Tidak ada kandidat"),
        );
    } else {
        for c in &cand {
            cand_col = cand_col.child(
                div()
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_XS))
                    .child(c.clone()),
            );
        }
    }

    common::page(PageId::EditorEditor, format!("read-only · {}", title))
        .child(tabs)
        .child(div().flex().flex_col().flex_1().min_h(px(0.0)).child(body))
        .child(
            div()
                .flex_shrink_0()
                .px(px(theme::SP3))
                .py(px(2.0))
                .bg(theme::surface())
                .border_t_1()
                .border_color(theme::border())
                .child(
                    div()
                        .text_color(theme::text_dim())
                        .text_size(px(theme::FONT_XS))
                        .child(format!(
                            "Autocomplete{}",
                            token
                                .as_ref()
                                .map(|t| format!(": {}", t))
                                .unwrap_or_default()
                        )),
                )
                .child(cand_col),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP2))
                .flex_shrink_0()
                .px(px(theme::SP3))
                .py(px(2.0))
                .bg(theme::surface())
                .border_t_1()
                .border_color(theme::border())
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(format!(
                    "Ln {} · Col {}",
                    state.editor_cursor_line + 1,
                    state.editor_cursor_col + 1
                ))
                .child(
                    div()
                        .px(px(theme::SP2))
                        .py(px(2.0))
                        .rounded_lg()
                        .bg(theme::card())
                        .border_1()
                        .border_color(theme::border())
                        .hover(|style| style.bg(theme::row_hover()))
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_XS))
                        .child("Paste")
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Some(item) = cx.read_from_clipboard() {
                                    if let Some(text) = item.text() {
                                        if let Some(src) = &mut this.inner.workspace.source_text {
                                            src.push_str(&text);
                                            this.inner
                                                .state
                                                .log(format!("📋 ditempel {} byte", text.len()));
                                        } else {
                                            this.inner
                                                .state
                                                .log("⚠ Paste: tidak ada file aktif".to_string());
                                        }
                                    }
                                } else {
                                    this.inner
                                        .state
                                        .log("⚠ Paste: clipboard kosong".to_string());
                                }
                                cx.notify();
                            }),
                        ),
                )
                .child("Spaces: 2 · SystemVerilog"),
        )
        .into_any_element()
}

/// Token identifier di posisi (line, col) 0-based pada teks sumber.
pub fn token_at(text: &str, line: usize, col: usize) -> Option<String> {
    let line_text = text.lines().nth(line)?;
    let bytes = line_text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let col = col.min(bytes.len().saturating_sub(1));
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'$';
    if !is_word(bytes[col]) {
        return None;
    }
    let mut start = col;
    while start > 0 && is_word(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = col + 1;
    while end < bytes.len() && is_word(bytes[end]) {
        end += 1;
    }
    Some(line_text[start..end].to_string())
}

pub fn inspector(state: &GuiState, shell: &WorkspaceShell) -> AnyElement {
    let token = shell
        .source_text
        .as_deref()
        .and_then(|t| token_at(t, state.editor_cursor_line, state.editor_cursor_col))
        .unwrap_or_else(|| "—".to_string());
    let info = state
        .compile_info
        .as_ref()
        .and_then(|ci| ci.signal_info.get(&token).cloned());
    let param = state
        .compile_info
        .as_ref()
        .and_then(|ci| ci.param_index.iter().find(|p| p.name == token));
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Cursor",
            format!(
                "Ln {} Col {}",
                state.editor_cursor_line + 1,
                state.editor_cursor_col + 1
            ),
        ))
        .child(common::kv("Token", token.clone()))
        .child(common::kv(
            "Scope",
            state
                .design
                .as_ref()
                .map(|d| d.top.name.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ));
    if let Some((kind, width)) = info {
        col = col.child(common::kv("Type", format!("{} ({} bit)", kind, width)));
    }
    if let Some(p) = param {
        col = col.child(common::kv("Parameter", p.module.clone()));
    }
    if let Some(sym) = state
        .compile_info
        .as_ref()
        .and_then(|ci| ci.symbol_files.get(&token))
    {
        col = col.child(common::kv("Decl file", sym.display().to_string()));
    }
    if let Some(count) = state
        .compile_info
        .as_ref()
        .and_then(|ci| ci.ref_counts.get(&token))
    {
        col = col.child(common::kv("References", count.to_string()));
    }
    col.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_at_extracts_identifier_under_cursor() {
        let text = "module chip_top (\n  input logic clk\n);\n";
        assert_eq!(token_at(text, 0, 8).as_deref(), Some("chip_top"));
        assert_eq!(token_at(text, 1, 16).as_deref(), Some("clk"));
        assert_eq!(token_at(text, 0, 3), Some("module".to_string()));
    }

    #[test]
    fn token_at_returns_none_on_punctuation() {
        let text = "assign a = b;\n";
        assert_eq!(token_at(text, 0, 7), Some("a".to_string()));
        assert_eq!(token_at(text, 0, 8), None);
    }
}
