//! Command palette — overlay akses cepat ke aksi global.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, Div, IntoElement};

use crate::app::MivonApp;
use crate::state::GuiEvent;
use crate::theme;

pub struct CommandPalette {
    open: bool,
    filter: String,
    selected: usize,
}

impl Default for CommandPalette {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandPalette {
    pub fn new() -> Self {
        Self {
            open: false,
            filter: String::new(),
            selected: 0,
        }
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.filter.clear();
            self.selected = 0;
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_filter(&mut self, filter: String) {
        self.filter = filter;
        self.selected = 0;
    }

    pub fn render(&self, cx: &mut Context<MivonApp>) -> AnyElement {
        if !self.open {
            return div().into_any_element();
        }

        let actions: Vec<(&'static str, GuiEvent)> = vec![
            ("Open Project", GuiEvent::OpenProjectRequested),
            ("Compile (F7)", GuiEvent::CompileRequested),
            ("Run Simulation (F5)", GuiEvent::RunRequested),
            ("Pause (F8)", GuiEvent::PauseRequested),
            ("Stop (F9)", GuiEvent::StopRequested),
            ("Restart (F10)", GuiEvent::RestartRequested),
            ("Export Diagnostics", GuiEvent::ExportDiagnosticsRequested),
            (
                "Format Active File (Ctrl+Shift+F)",
                GuiEvent::FormatRequested,
            ),
            (
                "Generate .sv from .mv (Ctrl+Shift+G)",
                GuiEvent::GenerateRequested,
            ),
            ("Save Active File (Ctrl+S)", GuiEvent::SaveRequested),
            (
                "Formal Verification (Ctrl+Shift+V)",
                GuiEvent::FormalRequested,
            ),
        ];

        let filtered: Vec<(&'static str, GuiEvent)> = if self.filter.is_empty() {
            actions
        } else {
            actions
                .into_iter()
                .filter(|(label, _)| label.to_lowercase().contains(&self.filter.to_lowercase()))
                .collect()
        };

        let mut list = div().flex().flex_col().gap(px(theme::SP1));
        for (i, (label, event)) in filtered.iter().enumerate() {
            let is_selected = i == self.selected;
            let event = event.clone();
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(4.0))
                .rounded_lg()
                .bg(if is_selected {
                    theme::accent_soft()
                } else {
                    theme::card()
                })
                .text_color(if is_selected {
                    theme::accent()
                } else {
                    theme::text()
                })
                .text_size(px(theme::FONT_SM))
                .child(format!("{}. {}", i + 1, label));
            if !is_selected {
                row = row.hover(|style| style.bg(theme::row_hover()));
            }
            list = list.child(row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    let _ = this.tx().send(event.clone());
                    this.close_palette();
                    cx.notify();
                }),
            ));
        }

        div()
            .absolute()
            .top(px(70.0))
            .left(px(0.0))
            .right(px(0.0))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(420.0))
                    .gap(px(theme::SP1))
                    .p(px(theme::SP2))
                    .rounded_lg()
                    .bg(theme::surface())
                    .border_1()
                    .border_color(theme::border())
                    .text_color(theme::text())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px(px(theme::SP2))
                            .py(px(4.0))
                            .child("Command Palette")
                            .child(
                                div()
                                    .text_color(theme::text_dim())
                                    .text_size(px(theme::FONT_XS))
                                    .child("Esc"),
                            ),
                    )
                    .child(
                        div()
                            .px(px(theme::SP2))
                            .py(px(4.0))
                            .rounded_lg()
                            .bg(theme::card_alt())
                            .text_color(theme::text_muted())
                            .text_size(px(theme::FONT_SM))
                            .child(if self.filter.is_empty() {
                                "Filter…".to_string()
                            } else {
                                self.filter.clone()
                            }),
                    )
                    .child(list),
            )
            .into_any_element()
    }
}

/// Aksi overlay (dibungkus agar bisa dipakai di listener tanpa expose field).
impl CommandPalette {
    pub fn render_for(_cx: &mut Context<MivonApp>) -> Div {
        div()
    }
}
