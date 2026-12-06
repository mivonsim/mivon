//! Navigasi global — 10 modul utama berbasis aktivitas engineering,
//! bukan berdasarkan file.

use gpui::prelude::*;
use gpui::IntoElement;


use crate::app::MivonApp;

/// Navigation sidebar — daftar modul utama.
pub struct Navigation;

impl Navigation {
    pub fn render() -> impl IntoElement {
        gpui::div()
            .flex_col()
            .child(gpui::StyledText::new("Navigasi"))
            .child(gpui::StyledText::new("Overview"))
            .child(gpui::StyledText::new("Design Explorer"))
            .child(gpui::StyledText::new("Simulation"))
            .child(gpui::StyledText::new("Waveform Analysis"))
            .child(gpui::StyledText::new("Debug & Investigation"))
            .child(gpui::StyledText::new("Differential Analysis"))
            .child(gpui::StyledText::new("Verification"))
            .child(gpui::StyledText::new("Coverage & Metrics"))
            .child(gpui::StyledText::new("Trace & Data"))
            .child(gpui::StyledText::new("Reports"))
    }
}
