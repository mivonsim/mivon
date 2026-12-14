//! Command Palette — akses cepat ke semua aksi GUI melalui pencarian fuzzy.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, IntoElement};

use crate::state::GuiState;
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

    pub fn set_selected(&mut self, idx: usize) {
        self.selected = idx;
    }

    pub fn render(&self, _state: &GuiState) -> AnyElement {
        if !self.open {
            return div().child("").into_any_element();
        }

        let actions: Vec<&'static str> = vec![
            "Open Project (Ctrl+O)",
            "Compile (F7)",
            "Run Simulation (F5)",
            "Pause (F8)",
            "Stop",
            "Restart (F10)",
            "Synthesize",
            "Formal Verification",
            "Format File",
            "Generate .sv from .mv",
            "Theme: Toggle",
            "Quit",
        ];

        let filtered: Vec<&str> = if self.filter.is_empty() {
            actions.to_vec()
        } else {
            actions
                .iter()
                .filter(|a| a.to_lowercase().contains(&self.filter.to_lowercase()))
                .copied()
                .collect()
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::surface())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(theme::border())
                    .child("Command Palette")
                    .child(div().flex_1().child(""))
                    .child("Esc to close"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(4.0))
                    .py(px(4.0))
                    .child("Filter:")
                    .child(div().px(px(4.0)).py(px(2.0)).child(self.filter.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(filtered.iter().enumerate().map(|(i, action)| {
                        let is_selected = i == self.selected;
                        let mut row = div()
                            .flex()
                            .flex_row()
                            .px(px(8.0))
                            .py(px(4.0))
                            .bg(if is_selected {
                                theme::border_soft()
                            } else {
                                theme::surface()
                            })
                            .text_color(if is_selected {
                                theme::accent()
                            } else {
                                theme::text()
                            })
                            .child(format!("{}. {}", i + 1, action));
                        if !is_selected {
                            row = row.hover(|style| style.bg(theme::row_hover()));
                        }
                        row.into_any_element()
                    })),
            )
            .into_any_element()
    }
}
