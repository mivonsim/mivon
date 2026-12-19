//! 22 — Source Analysis: analisis sintesizability RTL sebelum synthesis.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::scroll_body;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let Some(design) = &state.design else {
        return super::no_design(PageId::SynthSourceAnalysis);
    };
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthSourceAnalysis, cx);
    };

    let modules = state
        .compile_info
        .as_ref()
        .map(|c| c.modules.len())
        .unwrap_or(0);
    let packages = state
        .compile_info
        .as_ref()
        .map(|c| c.packages.len())
        .unwrap_or(0);
    let interfaces = state
        .compile_info
        .as_ref()
        .map(|c| c.interfaces.len())
        .unwrap_or(0);
    let latch = data.issues.iter().filter(|i| i.code == "SYN-9").count();
    let multi = design.top.signals.iter().filter(|s| s.multi_driver).count();
    let loops = data.issues.iter().filter(|i| i.code == "SYN-8").count();
    let unsupported = data.issues.iter().filter(|i| i.severity == "error").count();

    let check_row = |label: &str, ok: bool, count: usize| -> gpui::Div {
        let status = if ok {
            format!("✓ {}", count)
        } else {
            format!("! {}", count)
        };
        table::body_row()
            .child(common::flex_cell(label.to_string()))
            .child(
                div()
                    .w(px(80.0))
                    .flex_shrink_0()
                    .text_color(if ok { theme::success() } else { theme::warn() })
                    .child(status),
            )
    };

    let mut checks = div().flex().flex_col();
    checks = checks
        .child(check_row(
            "Constructs supported (skor)",
            data.check_errors == 0,
            data.per_module.len(),
        ))
        .child(check_row(
            "Unsynth constructs",
            unsupported == 0,
            unsupported,
        ))
        .child(check_row("Latch inference (SYN-9)", latch == 0, latch))
        .child(check_row("Multiple drivers (SYN-7)", multi == 0, multi))
        .child(check_row(
            "Unresolved parameters",
            data.per_module.iter().all(|(_, _, _, s)| *s >= 0.0),
            0,
        ))
        .child(check_row("Combinational loops (SYN-8)", loops == 0, loops));

    let mut issue_rows = div().flex().flex_col();
    if data.issues.is_empty() {
        issue_rows = issue_rows.child(common::empty_state(
            "Tidak ada temuan SYN — semua construct didukung",
        ));
    } else {
        for (idx, issue) in data.issues.iter().take(120).enumerate() {
            let selected = state.selected_row == Some(SelectedRow::SynthIssue(idx));
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::SynthIssue(idx));
                    cx.notify();
                }),
            );
            let sev_color = if issue.severity == "error" {
                theme::danger()
            } else {
                theme::warn()
            };
            issue_rows = issue_rows.child(
                row.child(
                    div()
                        .w(px(48.0))
                        .flex_shrink_0()
                        .text_color(sev_color)
                        .child(if issue.severity == "error" {
                            "ERR"
                        } else {
                            "WARN"
                        }),
                )
                .child(common::col(issue.code.clone(), 64.0))
                .child(common::col(issue.module.clone(), 140.0))
                .child(common::flex_cell(issue.message.clone())),
            );
        }
        if data.issues.len() > 120 {
            issue_rows = issue_rows.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("… {} temuan lainnya", data.issues.len() - 120)),
            );
        }
    }

    let mut module_rows = div().flex().flex_col();
    for (name, err, warn, score) in &data.per_module {
        module_rows = module_rows.child(
            table::body_row()
                .child(common::flex_cell(name.clone()))
                .child(common::col(err.to_string(), 60.0))
                .child(common::col(warn.to_string(), 60.0))
                .child(common::col(format!("{:.1}", score), 64.0)),
        );
    }

    common::page(
        PageId::SynthSourceAnalysis,
        format!(
            "{} module · {} paket · {} interface · {} temuan",
            modules,
            packages,
            interfaces,
            data.issues.len()
        ),
    )
    .child(
        scroll_body("synth-source-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Synthesizability check",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(
                        div()
                            .text_color(theme::text_muted())
                            .text_size(px(theme::FONT_SM))
                            .child(format!(
                                "Skor keseluruhan: {:.1} / 100  ({} error, {} warning)",
                                data.check_score, data.check_errors, data.check_warnings
                            )),
                    )
                    .child(checks),
            ))
            .child(common::card(
                "Findings",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Sev", 48.0))
                            .child(common::col("Code", 64.0))
                            .child(common::col("Module", 140.0))
                            .child(common::flex_cell("Message")),
                    )
                    .child(issue_rows),
            ))
            .child(common::card(
                "Per module",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Module"))
                            .child(common::col("Error", 60.0))
                            .child(common::col("Warning", 60.0))
                            .child(common::col("Score", 64.0)),
                    )
                    .child(module_rows),
            )),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::SynthIssue(idx)) = &state.selected_row {
        if let Some(data) = &state.synth_data {
            if let Some(issue) = data.issues.get(*idx) {
                let source = state
                    .compile_info
                    .as_ref()
                    .and_then(|ci| ci.module_files.get(&issue.module))
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "—".to_string());
                return div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(
                        div()
                            .text_color(theme::text())
                            .text_size(px(theme::FONT_SM))
                            .child(format!("Finding: {}", issue.code)),
                    )
                    .child(common::kv("Severity", issue.severity.clone()))
                    .child(common::kv("Module", issue.module.clone()))
                    .child(common::kv("Message", issue.message.clone()))
                    .child(common::kv("Source", source))
                    .into_any_element();
            }
        }
    }
    let data = state.synth_data.as_ref();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Score",
            data.map(|d| format!("{:.1}/100", d.check_score))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "Errors",
            data.map(|d| d.check_errors.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "Warnings",
            data.map(|d| d.check_warnings.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "Issues",
            data.map(|d| d.issues.len().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}
