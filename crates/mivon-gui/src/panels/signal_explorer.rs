//! Signal Explorer — signal detail dengan driver, fanout, connectivity, clock domain,
//! reset dependency, activity level.

use gpui::prelude::*;
use gpui::{div, px, Context, IntoElement};

use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow, SignalInfo, SignalKind};
use crate::theme;
use crate::ui::table;

pub struct SignalExplorerPanel;

impl SignalExplorerPanel {
    pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> impl IntoElement {
        let filter = &state.signal_filter;
        let infos: Vec<&SignalInfo> = if filter.is_empty() {
            state.signal_infos.iter().collect()
        } else {
            state
                .signal_infos
                .iter()
                .filter(|s| s.name.to_lowercase().contains(&filter.to_lowercase()))
                .collect()
        };
        let selected_label = match &state.selected_row {
            Some(SelectedRow::Signal(name)) => name.clone(),
            _ => "—".to_string(),
        };

        if infos.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme::bg())
                .text_color(theme::text_dim())
                .child("Tidak ada signal info — jalankan simulasi dulu (F5)");
        }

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
                    .child("Signal Explorer")
                    .child(div().flex_1().child(format!(
                        "Signals: {}  ·  Selected: {}",
                        infos.len(),
                        selected_label
                    ))),
            )
            .child(
                div().px(px(8.0)).py(px(4.0)).child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(4.0))
                        .child("🔍 ")
                        .child(div().flex_1().child(filter.clone()))
                        .text_color(theme::text_muted()),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_signal_table(
                        &infos,
                        state.selected_row.as_ref(),
                        cx,
                    )),
            )
    }

    fn render_signal_table(
        infos: &[&SignalInfo],
        selected_row: Option<&SelectedRow>,
        cx: &mut Context<MivonApp>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child(div().flex_1().min_w(px(0.0)).child("Name"))
                    .child(div().flex_1().min_w(px(0.0)).child("Path"))
                    .child(div().w(px(52.0)).flex_shrink_0().child("Width"))
                    .child(div().w(px(64.0)).flex_shrink_0().child("Kind"))
                    .child(div().w(px(110.0)).flex_shrink_0().child("Clock Domain"))
                    .child(div().w(px(96.0)).flex_shrink_0().child("Driver"))
                    .child(div().w(px(56.0)).flex_shrink_0().child("Fanout"))
                    .child(div().w(px(64.0)).flex_shrink_0().child("Activity"))
                    .child(div().w(px(72.0)).flex_shrink_0().child("Reset Dep")),
            )
            .child(div().flex().flex_col().children(infos.iter().map(|info| {
                let selected = matches!(
                    selected_row,
                    Some(SelectedRow::Signal(name)) if name == &info.name
                );
                let base = if selected {
                    table::selected_row()
                } else {
                    table::body_row()
                };
                let signal_name = info.name.clone();
                base.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.select_row(SelectedRow::Signal(signal_name.clone()));
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(info.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .child(info.hierarchy_path.clone()),
                )
                .child(
                    div()
                        .w(px(52.0))
                        .flex_shrink_0()
                        .child(format!("{}", info.width)),
                )
                .child(
                    div()
                        .w(px(64.0))
                        .flex_shrink_0()
                        .child(Self::kind_label(info.kind)),
                )
                .child(
                    div()
                        .w(px(110.0))
                        .flex_shrink_0()
                        .truncate()
                        .child(info.clock_domain.as_deref().unwrap_or("-").to_string()),
                )
                .child(
                    div()
                        .w(px(96.0))
                        .flex_shrink_0()
                        .truncate()
                        .child(info.driver.as_deref().unwrap_or("-").to_string()),
                )
                .child(
                    div()
                        .w(px(56.0))
                        .flex_shrink_0()
                        .child(format!("{}", info.fanout)),
                )
                .child(
                    div()
                        .w(px(64.0))
                        .flex_shrink_0()
                        .child(format!("{:.0}%", info.activity_level * 100.0)),
                )
                .child(
                    div()
                        .w(px(72.0))
                        .flex_shrink_0()
                        .child(if info.reset_dependency { "Yes" } else { "No" }),
                )
            })))
    }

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
}
