//! 11 — Testbench: pengaturan dan eksekusi testbench.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::{GuiEvent, GuiState};
use crate::theme;
use crate::ui::table;

use super::super::common;

pub fn render(
    state: &GuiState,
    shell: &WorkspaceShell,
    cx: &mut Context<MivonApp>,
) -> AnyElement {
    let top = state
        .design
        .as_ref()
        .map(|d| d.top.name.to_string())
        .unwrap_or_else(|| "—".to_string());
    let timescale = state
        .design
        .as_ref()
        .and_then(|d| d.timescale.clone())
        .map(|(a, b)| format!("{} / {}", a, b))
        .unwrap_or_else(|| "—".to_string());
    let modules = state
        .compile_info
        .as_ref()
        .map(|c| c.modules.clone())
        .unwrap_or_default();
    let testbench_files: Vec<String> = {
        let mut files = Vec::new();
        common::collect_files(&state.files, &mut files, 400);
        files
            .into_iter()
            .filter(|p| common::file_role(p) == "tb")
            .map(|p| common::rel_path(&p, state.project_root.as_deref()))
            .collect()
    };

    let mut module_rows = div().flex().flex_col();
    if modules.is_empty() {
        module_rows = module_rows.child(common::empty_state(
            "Belum ada module — compile project dulu (F7)",
        ));
    } else {
        for m in modules.iter().take(80) {
            let is_top = m == &top;
            module_rows = module_rows.child(
                table::body_row()
                    .child(common::col(if is_top { "▸" } else { " " }, 24.0))
                    .child(common::flex_cell(m.clone()))
                    .child(common::col(if is_top { "top" } else { "module" }, 80.0)),
            );
        }
    }

    let mut test_rows = div().flex().flex_col();
    if state.test_runs.is_empty() {
        test_rows = test_rows.child(common::empty_state(
            "Belum ada test run — jalankan simulasi (F5)",
        ));
    } else {
        for t in state.test_runs.iter().take(60) {
            test_rows = test_rows.child(
                table::body_row()
                    .child(common::flex_cell(t.name.clone()))
                    .child(common::col(format!("{:?}", t.result), 80.0)),
            );
        }
    }

    common::page(PageId::SimTestbench, format!(
        "top {} · max_time {} ns",
        top, state.max_time
    ))
    .child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .flex_shrink_0()
            .px(px(theme::SP3))
            .py(px(theme::SP2))
            .child(common::action_button(
                "Compile",
                "F7",
                GuiEvent::CompileRequested,
                cx,
            ))
            .child(common::action_button(
                "Run",
                "F5",
                GuiEvent::RunRequested,
                cx,
            ))
            .child(common::action_button(
                "Restart",
                "F10",
                GuiEvent::RestartRequested,
                cx,
            )),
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
                    .gap(px(theme::SP3))
                    .child(common::card(
                        "Configuration",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(theme::SP1))
                            .child(common::kv("Top module", top))
                            .child(common::kv("Max time", format!("{} ns", state.max_time)))
                            .child(common::kv("Timescale", timescale))
                            .child(common::kv(
                                "Testbench files",
                                if testbench_files.is_empty() {
                                    "—".to_string()
                                } else {
                                    testbench_files.join(", ")
                                },
                            ))
                            .child(common::kv(
                                "Active file",
                                shell
                                    .active_source
                                    .as_ref()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_else(|| "—".to_string()),
                            )),
                    ))
                    .child(common::card(
                        "Test runs",
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                table::header_row()
                                    .child(common::flex_cell("Name"))
                                    .child(common::col("Result", 80.0)),
                            )
                            .child(test_rows),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(360.0))
                    .flex_shrink_0()
                    .min_h(px(0.0))
                    .child(common::card(
                        "Modules",
                        div()
                            .id("tb-module-scroll")
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .child(
                                table::header_row()
                                    .child(common::col("", 24.0))
                                    .child(common::flex_cell("Module"))
                                    .child(common::col("Role", 80.0)),
                            )
                            .child(module_rows),
                    )),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Top",
            state
                .design
                .as_ref()
                .map(|d| d.top.name.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv("Max time", format!("{} ns", state.max_time)))
        .child(common::kv("Test runs", state.test_runs.len().to_string()))
        .into_any_element()
}
