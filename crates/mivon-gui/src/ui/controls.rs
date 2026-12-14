//! Kontrol presentasional kecil: baris statistik, pill, dot status, tab label.

use gpui::prelude::*;
use gpui::{div, px, Div, Rgba};

use crate::theme;

/// Baris `label ............ value` untuk panel metrik.
pub fn stat_row(label: impl Into<String>, value: impl Into<String>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .py(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_SM))
                .child(label.into()),
        )
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(value.into()),
        )
}

/// Baris key/value ringkas (tanpa justify) untuk daftar.
pub fn kv_row(key: impl Into<String>, value: impl Into<String>) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(theme::SP2))
        .py(px(1.0))
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child(key.into()),
        )
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(value.into()),
        )
}

/// Label kecil berwarna (badge/pill) dengan latar lembut.
pub fn pill(label: impl Into<String>, color: Rgba) -> Div {
    div()
        .px(px(theme::SP2))
        .py(px(1.0))
        .rounded_lg()
        .bg(theme::card_alt())
        .border_1()
        .border_color(color)
        .text_color(color)
        .text_size(px(theme::FONT_XS))
        .child(label.into())
}

/// Titik status (hijau aktif / abu nonaktif).
pub fn status_dot(on: bool) -> Div {
    div().w(px(8.0)).h(px(8.0)).rounded_lg().bg(if on {
        theme::success()
    } else {
        theme::text_dim()
    })
}

/// Pemisah vertikal tipis untuk statusbar/header.
pub fn divider() -> Div {
    div()
        .w(px(1.0))
        .h(px(16.0))
        .bg(theme::border())
        .mx(px(theme::SP2))
}

/// Label tab dengan indikator aktif (garis bawah aksen).
pub fn tab_label(label: impl Into<String>, active: bool) -> Div {
    div()
        .px(px(theme::SP3))
        .py(px(theme::SP2))
        .border_b_1()
        .border_color(if active {
            theme::accent()
        } else {
            theme::surface()
        })
        .text_color(if active {
            theme::accent()
        } else {
            theme::text_muted()
        })
        .text_size(px(theme::FONT_SM))
        .child(label.into())
}
