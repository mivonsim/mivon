//! Kartu & section — kontainer visual standar untuk panel.

use gpui::prelude::*;
use gpui::{div, px, Div, IntoElement};

use crate::theme;

/// Kartu panel dengan judul, subjudul opsional, dan isi.
///
/// Header dipisah garis halus; isi diberi padding konsisten. Kartu mengisi
/// lebar penuh dan tidak memaksa tinggi (pemanggil menentukan flex).
pub fn panel(title: impl Into<String>, subtitle: Option<String>, body: impl IntoElement) -> Div {
    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .px(px(theme::SP3))
        .py(px(theme::SP2))
        .border_b_1()
        .border_color(theme::border_soft())
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_MD))
                .child(title.into()),
        );

    if let Some(subtitle) = subtitle {
        header = header.child(div().flex_1()).child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .truncate()
                .child(subtitle),
        );
    }

    div()
        .flex()
        .flex_col()
        .min_h(px(0.0))
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .rounded_lg()
        .overflow_hidden()
        .child(header)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .p(px(theme::SP3))
                .child(body),
        )
}

/// Judul section kecil (uppercase, dim) di dalam kartu.
pub fn section(title: impl Into<String>) -> Div {
    div()
        .px(px(theme::SP3))
        .pt(px(theme::SP3))
        .pb(px(theme::SP1))
        .text_color(theme::text_dim())
        .text_size(px(theme::FONT_XS))
        .child(title.into())
}
