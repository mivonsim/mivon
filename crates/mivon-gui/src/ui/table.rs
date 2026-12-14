//! Baris tabel: header kolom dan baris body dengan highlight hover/pilih.

use gpui::prelude::*;
use gpui::{div, px, Div};

use crate::theme;

/// Kerangka baris tabel (tanpa latar) — dipakai header, body, dan baris terpilih.
fn row_base() -> Div {
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .px(px(4.0))
        .py(px(2.0))
}

/// Baris header tabel (label kolom, latar inset).
pub fn header_row() -> Div {
    row_base()
        .bg(theme::card_alt())
        .text_color(theme::text_dim())
}

/// Baris body tabel; latar berubah saat kursor berada di atas baris.
pub fn body_row() -> Div {
    row_base()
        .bg(theme::surface())
        .text_color(theme::text())
        .hover(|style| style.bg(theme::row_hover()))
}

/// Baris body tabel yang sedang dipilih (klik).
pub fn selected_row() -> Div {
    row_base()
        .bg(theme::accent_soft())
        .text_color(theme::accent())
}
