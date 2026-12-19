//! 13 — Signal Browser: eksplorasi signal dan hierarchy.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow, SignalInfo, SignalKind};
use crate::theme;
use crate::ui::table;

use super::super::common;

const MAX_ROWS: usize = 100;

fn kind_label(kind: SignalKind) -> &'static str {
    match kind {
        SignalKind::Wire => "Wire",
        SignalKind::Reg => "Reg",
        SignalKind::Logic => "Logic",
        SignalKind::Input => "Input",
        SignalKind::Output => "Output",
        SignalKind::Inout => "Inout",
    }
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let filter = state.signal_filter.to_lowercase();
    let infos: Vec<&SignalInfo> = state
        .signal_infos
        .iter()
        .filter(|s| filter.is_empty() || s.name.to_lowercase().contains(&filter))
        .collect();
    let total = infos.len();
    let visible: Vec<&SignalInfo> = infos.into_iter().take(MAX_ROWS).collect();

    let mut rows = div().flex().flex_col();
    if visible.is_empty() {
        rows = rows.child(common::empty_state(if state.signal_infos.is_empty() {
            "Tidak ada signal info — jalankan simulasi (F5)"
        } else {
            "Tidak ada signal cocok filter"
        }));
    } else {
        for info in &visible {
            let selected = state.selected_row == Some(SelectedRow::Signal(info.name.clone()));
            let name = info.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::Signal(name.clone()));
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::flex_cell(info.name.clone()))
                    .child(common::flex_cell(info.hierarchy_path.clone()))
                    .child(common::col(info.width.to_string(), 44.0))
                    .child(common::col(kind_label(info.kind), 64.0))
                    .child(common::col(
                        info.clock_domain.clone().unwrap_or_else(|| "—".to_string()),
                        96.0,
                    ))
                    .child(common::col(
                        info.driver.clone().unwrap_or_else(|| "—".to_string()),
                        90.0,
                    ))
                    .child(common::col(info.fanout.to_string(), 52.0))
                    .child(common::col(
                        format!("{:.0}%", info.activity_level * 100.0),
                        56.0,
                    ))
                    .child(common::col(
                        if info.reset_dependency { "Yes" } else { "No" },
                        60.0,
                    )),
            );
        }
        if total > visible.len() {
            rows = rows.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("… {} signal lainnya", total - visible.len())),
            );
        }
    }

    common::page(PageId::SimSignalBrowser, format!(
        "{} signal · {} ditampilkan",
        total,
        visible.len()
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
                    .child(if state.signal_filter.is_empty() {
                        "Filter signal…".to_string()
                    } else {
                        format!("Filter: {}", state.signal_filter)
                    }),
            ),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .id("signal-browser-scroll")
            .overflow_y_scroll()
            .px(px(theme::SP3))
            .child(
                table::header_row()
                    .child(common::flex_cell("Name"))
                    .child(common::flex_cell("Path"))
                    .child(common::col("W", 44.0))
                    .child(common::col("Kind", 64.0))
                    .child(common::col("Clock", 96.0))
                    .child(common::col("Driver", 90.0))
                    .child(common::col("Fan", 52.0))
                    .child(common::col("Act", 56.0))
                    .child(common::col("Reset", 60.0)),
            )
            .child(rows),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::Signal(name)) = &state.selected_row {
        if let Some(info) = state.signal_infos.iter().find(|s| &s.name == name) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Signal", info.name.clone()))
                .child(common::kv("Path", info.hierarchy_path.clone()))
                .child(common::kv(
                    "Type",
                    format!("{} ({} bit)", kind_label(info.kind), info.width),
                ))
                .child(common::kv(
                    "Driver",
                    info.driver.clone().unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv("Fanout", info.fanout.to_string()))
                .child(common::kv(
                    "Clock domain",
                    info.clock_domain.clone().unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv(
                    "Reset dependency",
                    if info.reset_dependency { "Yes" } else { "No" },
                ))
                .child(common::kv("Events", info.event_count.to_string()))
                .child(common::kv(
                    "Activity",
                    format!("{:.0}%", info.activity_level * 100.0),
                ))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Signals", state.signal_infos.len().to_string()))
        .into_any_element()
}
