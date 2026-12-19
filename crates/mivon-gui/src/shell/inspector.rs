//! Inspector — panel kanan (300–340 px) berisi properti dan detail objek
//! yang dipilih di main canvas. Isi detail berasal dari `workspaces::inspector`.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Div};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::workspace::WorkspaceShell;
use crate::state::GuiState;
use crate::theme;

pub fn render(
    page: PageId,
    state: &GuiState,
    shell: &WorkspaceShell,
    session: &DesignSession,
) -> Div {
    let body: AnyElement = crate::workspaces::inspector(page, state, shell, session);

    div()
        .flex()
        .flex_col()
        .w(px(320.0))
        .h_full()
        .min_h(px(0.0))
        .flex_shrink_0()
        .bg(theme::surface())
        .border_l_1()
        .border_color(theme::border())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_shrink_0()
                .px(px(theme::SP3))
                .py(px(theme::SP2))
                .border_b_1()
                .border_color(theme::border_soft())
                .child(
                    div()
                        .text_color(theme::text_dim())
                        .text_size(px(theme::FONT_XS))
                        .child("INSPECTOR"),
                )
                .child(
                    div()
                        .text_color(theme::text_dim())
                        .text_size(px(theme::FONT_XS))
                        .child(format!("{:02} {}", page.number(), page.label())),
                ),
        )
        .child(
            div()
                .id("inspector-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .p(px(theme::SP3))
                .child(body),
        )
}
