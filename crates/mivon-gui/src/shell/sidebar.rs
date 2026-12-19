//! Global sidebar — memilih empat workspace (EDITOR, SIMULATION, SYNTHESIS,
//! VM). Lebar 56 px (rail) atau 200 px saat di-expand.

use gpui::prelude::*;
use gpui::{div, px, Context, Div};

use crate::app::navigation::{WorkspaceId, ALL_WORKSPACES};
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::theme;

/// Tag pendek untuk rail sempit.
fn short_tag(ws: WorkspaceId) -> &'static str {
    match ws {
        WorkspaceId::Editor => "ED",
        WorkspaceId::Simulation => "SIM",
        WorkspaceId::Synthesis => "SYN",
        WorkspaceId::Vm => "VM",
    }
}

pub fn render(shell: &WorkspaceShell, cx: &mut Context<MivonApp>) -> Div {
    let expanded = shell.sidebar_expanded;
    let width = if expanded { 200.0 } else { 56.0 };
    let active = shell.active_workspace;

    let mut rail = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(theme::SP1))
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .py(px(theme::SP2))
        .bg(theme::surface())
        .border_r_1()
        .border_color(theme::border())
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(32.0))
                .h(px(32.0))
                .rounded_lg()
                .bg(theme::accent_soft())
                .text_color(theme::accent())
                .text_size(px(theme::FONT_LG))
                .child("⬡"),
        );

    for ws in ALL_WORKSPACES {
        rail = rail.child(workspace_item(ws, ws == active, expanded, cx));
    }

    // Dorong kontrol ke bawah: spacer flex_1.
    rail = rail
        .child(div().flex_1().min_h(px(0.0)))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(theme::SP1))
                .w(if expanded {
                    px(width - 8.0)
                } else {
                    px(40.0)
                })
                .py(px(4.0))
                .rounded_lg()
                .bg(theme::card_alt())
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_XS))
                .hover(|style| style.bg(theme::row_hover()))
                .child(if expanded { "◧ Collapse" } else { "◧" })
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_sidebar();
                        cx.notify();
                    }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(theme::SP1))
                .w(if expanded {
                    px(width - 8.0)
                } else {
                    px(40.0)
                })
                .py(px(4.0))
                .rounded_lg()
                .bg(theme::card_alt())
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_XS))
                .hover(|style| style.bg(theme::row_hover()))
                .child(if expanded { "◐ Theme" } else { "◐" })
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_theme();
                        cx.notify();
                    }),
                ),
        );

    rail
}

fn workspace_item(
    ws: WorkspaceId,
    is_active: bool,
    expanded: bool,
    cx: &mut Context<MivonApp>,
) -> Div {
    let mut item = div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(1.0))
        .w(if expanded {
            px(184.0)
        } else {
            px(40.0)
        })
        .py(px(6.0))
        .rounded_lg()
        .bg(if is_active {
            theme::accent_soft()
        } else {
            theme::surface()
        })
        .border_l_2()
        .border_color(if is_active {
            theme::accent()
        } else {
            theme::surface()
        })
        .text_color(if is_active {
            theme::accent()
        } else {
            theme::text_muted()
        });

    if expanded {
        item = item
            .flex_row()
            .justify_between()
            .px(px(theme::SP2))
            .child(
                div()
                    .text_size(px(theme::FONT_XS))
                    .child(ws.tag().to_string()),
            )
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("{:02}", ws.feature_count())),
            );
    } else {
        item = item
            .child(
                div()
                    .text_size(px(theme::FONT_XS))
                    .child(short_tag(ws)),
            )
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("{:02}", ws.feature_count())),
            );
    }

    if !is_active {
        item = item.hover(|style| style.bg(theme::row_hover()));
    }

    item.on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(move |this, _, _, cx| {
            this.set_workspace(ws);
            cx.notify();
        }),
    )
}
