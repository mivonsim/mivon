//! Signal Explorer — signal detail dengan driver, fanout, connectivity, clock domain,
//! reset dependency, activity level.

use gpui::prelude::*;
use gpui::{AnyElement, div, px, rgb, IntoElement};

use crate::state::{GuiState, SignalInfo, SignalKind};

pub struct SignalExplorerPanel;

impl SignalExplorerPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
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

        if infos.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(0x0f0f0f))
                .text_color(rgb(0x888888))
                .child("Tidak ada signal info — jalankan simulasi dulu (F5)");
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x0f0f0f))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .child("Signal Explorer")
                    .child(
                        div()
                            .flex_1()
                            .child(format!("Signals: {}", infos.len())),
                    ),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(4.0))
                            .child("🔍 ")
                            .child(div().flex_1().child(filter.clone()))
                            .text_color(rgb(0x94a3b8)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_signal_table(&infos, state)),
            )
    }

    fn render_signal_table(infos: &[&SignalInfo], _state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(4.0))
                    .py(px(2.0))
                    .bg(rgb(0x1a1a1a))
                    .text_color(rgb(0x666666))
                    .child("Name")
                    .child("Path")
                    .child("Width")
                    .child("Kind")
                    .child("Clock Domain")
                    .child("Driver")
                    .child("Fanout")
                    .child("Activity")
                    .child("Reset Dep"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        infos.iter().map(|info| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(info.name.clone())
                                .child(info.hierarchy_path.clone())
                                .child(format!("{}", info.width))
                                .child(Self::kind_label(info.kind))
                                .child(
                                    info.clock_domain
                                        .as_deref()
                                        .unwrap_or("-")
                                        .to_string(),
                                )
                                .child(
                                    info.driver
                                        .as_deref()
                                        .unwrap_or("-")
                                        .to_string(),
                                )
                                .child(format!("{}", info.fanout))
                                .child(format!("{:.0}%", info.activity_level * 100.0))
                                .child(if info.reset_dependency {
                                    "Yes"
                                } else {
                                    "No"
                                })
                        })
                    ),
            )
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
