//! Bottom panel global — Terminal · Diagnostics · Logs · Task Queue.
//! Tinggi 180 px, collapsible menjadi strip 28 px.

use gpui::prelude::*;
use gpui::{div, px, Context, Div};

use crate::app::session::DesignSession;
use crate::app::workspace::{BottomTab, WorkspaceShell};
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;

pub fn render(
    state: &GuiState,
    shell: &WorkspaceShell,
    session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> Div {
    if !shell.bottom_open {
        return div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .h(px(28.0))
            .flex_shrink_0()
            .px(px(theme::SP2))
            .bg(theme::surface())
            .border_t_1()
            .border_color(theme::border())
            .text_color(theme::text_muted())
            .text_size(px(theme::FONT_XS))
            .child(toggle_button(true, cx))
            .child(format!(
                "{}  ·  {} diagnostics",
                shell.bottom_tab.label(),
                state.diagnostics.len()
            ));
    }

    let mut tabs = div()
        .id("bottom-tabs")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP1))
        .flex_1()
        .min_w(px(0.0))
        .overflow_hidden();

    for tab in BottomTab::ALL {
        tabs = tabs.child(tab_button(tab, shell.bottom_tab, cx));
    }

    div()
        .flex()
        .flex_col()
        .h(px(180.0))
        .flex_shrink_0()
        .bg(theme::surface())
        .border_t_1()
        .border_color(theme::border())
        .text_color(theme::text())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP1))
                .px(px(theme::SP2))
                .py(px(theme::SP1))
                .flex_shrink_0()
                .border_b_1()
                .border_color(theme::border_soft())
                .child(tabs)
                .child(if shell.bottom_tab == BottomTab::Diagnostics {
                    export_button(cx).into_any_element()
                } else {
                    div().into_any_element()
                })
                .child(toggle_button(false, cx)),
        )
        .child(
            div()
                .id("bottom-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .px(px(theme::SP2))
                .py(px(theme::SP1))
                .child(content(state, shell.bottom_tab, session)),
        )
}

fn content(state: &GuiState, tab: BottomTab, session: &DesignSession) -> Div {
    match tab {
        BottomTab::Terminal => {
            let lines: Vec<String> = state
                .term_lines
                .iter()
                .rev()
                .take(40)
                .map(|l| format!("{}{}", if l.is_err { "ERR " } else { "" }, l.text))
                .collect();
            log_rows(lines, "Terminal belum ada output")
        }
        BottomTab::Diagnostics => {
            let lines: Vec<String> = state
                .diagnostics
                .iter()
                .take(60)
                .map(|d| {
                    format!(
                        "{:?}  {}:{}  {}",
                        d.level, d.file, d.line, d.message
                    )
                })
                .collect();
            log_rows(lines, "Tidak ada diagnostik")
        }
        BottomTab::Logs => {
            let lines: Vec<String> = state
                .debug_events
                .iter()
                .rev()
                .take(60)
                .cloned()
                .collect();
            log_rows(lines, "Belum ada log")
        }
        BottomTab::Tasks => {
            let mut rows: Vec<String> = Vec::new();
            if state.is_running {
                rows.push(format!(
                    "▶ simulation — {} (T={} ns)",
                    if state.is_paused { "paused" } else { "running" },
                    state.max_time
                ));
            }
            for (label, kind) in [
                ("compile", crate::app::session::ArtifactKind::Elaborated),
                ("simulation", crate::app::session::ArtifactKind::Simulation),
                ("synthesis", crate::app::session::ArtifactKind::Netlist),
                ("vm", crate::app::session::ArtifactKind::Vm),
            ] {
                if let Some(rev) = session.revision_of(kind) {
                    rows.push(format!(
                        "✓ {} — r{}{}",
                        label,
                        rev,
                        if session.is_stale(kind) { " (stale)" } else { "" }
                    ));
                }
            }
            log_rows(rows, "Tidak ada task")
        }
    }
}

fn log_rows(lines: Vec<String>, empty: &'static str) -> Div {
    let mut col = div().flex().flex_col().gap(px(1.0));
    if lines.is_empty() {
        return col.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child(empty),
        );
    }
    for line in lines {
        col = col.child(
            div()
                .flex_shrink_0()
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_SM))
                .child(line),
        );
    }
    col
}

fn tab_button(tab: BottomTab, active: BottomTab, cx: &mut Context<MivonApp>) -> Div {
    let selected = tab == active;
    let mut item = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(3.0))
        .rounded_lg()
        .bg(if selected {
            theme::accent_soft()
        } else {
            theme::surface()
        })
        .border_b_1()
        .border_color(if selected {
            theme::accent()
        } else {
            theme::surface()
        })
        .text_color(if selected {
            theme::accent()
        } else {
            theme::text_muted()
        })
        .text_size(px(theme::FONT_XS))
        .child(tab.label());

    if !selected {
        item = item.hover(|style| style.bg(theme::row_hover()));
    }

    item.on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(move |this, _, _, cx| {
            this.set_bottom_tab(tab);
            cx.notify();
        }),
    )
}

fn toggle_button(collapsed: bool, cx: &mut Context<MivonApp>) -> Div {
    div()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(2.0))
        .rounded_lg()
        .bg(theme::card_alt())
        .text_color(theme::text_muted())
        .text_size(px(theme::FONT_XS))
        .hover(|style| style.bg(theme::row_hover()))
        .child(if collapsed { "▸ Panel" } else { "▾" })
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.toggle_bottom();
                cx.notify();
            }),
        )
}

/// Tombol export laporan diagnostik (project, artifact, log, runtime).
fn export_button(cx: &mut Context<MivonApp>) -> Div {
    div()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(2.0))
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .hover(|style| style.bg(theme::row_hover()))
        .text_color(theme::text())
        .text_size(px(theme::FONT_XS))
        .child("Export")
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                let _ = this.tx().send(crate::state::GuiEvent::ExportDiagnosticsRequested);
                cx.notify();
            }),
        )
}
