//! Coverage & Metrics — coverage breakdown, bin detail, dan statistik.

use gpui::prelude::*;
use gpui::{div, px, Context, IntoElement};

use crate::app::MivonApp;
use crate::state::{CoverageBin, CoverageInfo, GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

pub struct CoveragePanel;

impl CoveragePanel {
    pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> impl IntoElement {
        let cov = &state.coverage;
        let selected_label = match &state.selected_row {
            Some(SelectedRow::CoverageBin(name)) => name.clone(),
            _ => "—".to_string(),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg())
            .text_color(theme::text())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(theme::border())
                    .child("Coverage & Metrics")
                    .child(div().flex_1().child(""))
                    .child(format!(
                        "Line: {:.1}%  ·  Branch: {:.1}%  ·  Toggle: {:.1}%",
                        cov.line_percent(),
                        cov.branch_percent,
                        cov.toggle_percent()
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(theme::surface())
                    .text_color(theme::text_muted())
                    .child(format!(
                        "Line items: {} / {}  ·  Toggle signals: {}  ·  Branch: {} / {}  ·  FSM states: {} / {}  ·  Selected: {}",
                        cov.line_hits,
                        cov.line_items,
                        cov.toggle_signals,
                        cov.branch_covered,
                        cov.branch_total,
                        cov.fsm_states,
                        cov.fsm_signals,
                        selected_label
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_bins(
                        &state.coverage_bins,
                        state.selected_row.as_ref(),
                        cx,
                    )),
            )
    }

    fn render_bins(
        bins: &[CoverageBin],
        selected_row: Option<&SelectedRow>,
        cx: &mut Context<MivonApp>,
    ) -> impl IntoElement {
        if bins.is_empty() {
            return div().child("Tidak ada coverage bin — jalankan simulasi dulu (F5)");
        }

        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child(div().flex_1().min_w(px(0.0)).child("Bin Name"))
                    .child(div().w(px(84.0)).flex_shrink_0().child("Type"))
                    .child(div().w(px(64.0)).flex_shrink_0().child("Covered"))
                    .child(div().w(px(56.0)).flex_shrink_0().child("Total"))
                    .child(div().w(px(72.0)).flex_shrink_0().child("Hit Count"))
                    .child(div().w(px(88.0)).flex_shrink_0().child("Status")),
            )
            .child(div().flex().flex_col().children(bins.iter().map(|bin| {
                let color = if bin.is_covered {
                    theme::success()
                } else {
                    theme::danger()
                };
                let selected = matches!(
                    selected_row,
                    Some(SelectedRow::CoverageBin(name)) if name == &bin.name
                );
                let base = if selected {
                    table::selected_row()
                } else {
                    table::body_row()
                };
                let bin_name = bin.name.clone();
                base.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.select_row(SelectedRow::CoverageBin(bin_name.clone()));
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(bin.name.clone()),
                )
                .child(
                    div()
                        .w(px(84.0))
                        .flex_shrink_0()
                        .child(bin.cover_type.clone()),
                )
                .child(
                    div()
                        .w(px(64.0))
                        .flex_shrink_0()
                        .child(format!("{}", bin.covered)),
                )
                .child(
                    div()
                        .w(px(56.0))
                        .flex_shrink_0()
                        .child(format!("{}", bin.total)),
                )
                .child(
                    div()
                        .w(px(72.0))
                        .flex_shrink_0()
                        .child(format!("{}", bin.hit_count)),
                )
                .child(div().w(px(88.0)).flex_shrink_0().text_color(color).child(
                    if bin.is_covered {
                        "Covered"
                    } else {
                        "Uncovered"
                    },
                ))
            })))
    }
}

impl CoverageInfo {
    pub fn line_percent(&self) -> f64 {
        if self.line_items == 0 {
            0.0
        } else {
            self.line_hits as f64 / self.line_items as f64 * 100.0
        }
    }

    pub fn toggle_percent(&self) -> f64 {
        if self.toggle_signals == 0 {
            0.0
        } else {
            self.toggle_transitions as f64 / self.toggle_signals as f64 * 100.0
        }
    }
}
