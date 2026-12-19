//! 17 — Assertion Monitor: hasil assertion (pass/fail per lokasi).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let pass_count = state.assertions.iter().filter(|a| a.fail == 0).count();
    let fail_count = state.assertions.iter().filter(|a| a.fail > 0).count();

    let mut rows = div().flex().flex_col();
    if state.assertions.is_empty() {
        rows = rows.child(common::empty_state(
            "Tidak ada assertion — jalankan simulasi (F5)",
        ));
    } else {
        for (idx, a) in state.assertions.iter().enumerate() {
            let selected = state.selected_row == Some(SelectedRow::Assertion(idx));
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::Assertion(idx));
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::col(format!("{}:{}", a.line, a.col), 120.0))
                    .child(common::col(a.pass.to_string(), 70.0))
                    .child(common::col(a.fail.to_string(), 70.0))
                    .child(common::col(
                        if a.fail == 0 { "PASS" } else { "FAIL" },
                        70.0,
                    )),
            );
        }
    }

    common::page(PageId::SimAssertionMonitor, format!(
        "{} pass · {} fail",
        pass_count, fail_count
    ))
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .id("assertions-scroll")
            .overflow_y_scroll()
            .px(px(theme::SP3))
            .child(
                table::header_row()
                    .child(common::col("Location", 120.0))
                    .child(common::col("Pass", 70.0))
                    .child(common::col("Fail", 70.0))
                    .child(common::col("Status", 70.0)),
            )
            .child(rows),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::Assertion(idx)) = &state.selected_row {
        if let Some(a) = state.assertions.get(*idx) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Location", format!("{}:{}", a.line, a.col)))
                .child(common::kv("Pass", a.pass.to_string()))
                .child(common::kv("Fail", a.fail.to_string()))
                .child(common::kv(
                    "Status",
                    if a.fail == 0 { "PASS" } else { "FAIL" },
                ))
                .into_any_element();
        }
    }
    let pass: u64 = state.assertions.iter().map(|a| a.pass).sum();
    let fail: u64 = state.assertions.iter().map(|a| a.fail).sum();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Assertions", state.assertions.len().to_string()))
        .child(common::kv("Total pass", pass.to_string()))
        .child(common::kv("Total fail", fail.to_string()))
        .into_any_element()
}
