//! Formal Panel — menampilkan hasil BMC nyata (`state.formal_report`).

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::{theme, ui};

pub struct FormalPanel;

impl FormalPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let body = match &state.formal_report {
            Some(rep) => {
                let results = rep.results.iter().map(|(name, status)| {
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(theme::SP2))
                        .py(px(1.0))
                        .text_size(px(theme::FONT_SM))
                        .child(
                            div()
                                .text_color(theme::text())
                                .w(px(200.0))
                                .truncate()
                                .child(name.clone()),
                        )
                        .child(div().text_color(theme::text_muted()).child(status.clone()))
                });

                let connectivity = rep.connectivity.iter().map(|(a, b, status)| {
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(theme::SP2))
                        .py(px(1.0))
                        .text_size(px(theme::FONT_SM))
                        .child(
                            div()
                                .text_color(theme::text())
                                .child(format!("{} → {}", a, b)),
                        )
                        .child(div().text_color(theme::text_muted()).child(status.clone()))
                });

                div()
                    .id("formal-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .gap(px(theme::SP1))
                    .overflow_y_scroll()
                    .child(ui::stat_row("Status", if rep.ok { "OK" } else { "FAIL" }))
                    .child(ui::stat_row(
                        "Passed",
                        format!("{} / {}", rep.passed, rep.total),
                    ))
                    .children(results)
                    .children(connectivity)
                    .into_any_element()
            }
            None => div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Belum dijalankan — compile lalu jalankan formal verification.")
                .into_any_element(),
        };

        ui::panel(
            "Formal Verification",
            Some("BMC · property · connectivity".to_string()),
            body,
        )
    }
}
