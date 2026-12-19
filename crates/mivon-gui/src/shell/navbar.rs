//! Top navbar — identitas workspace + navigasi fitur workspace aktif
//! (8/12/14/16 tombol) + badge status + aksi global.

use gpui::prelude::*;
use gpui::{div, px, Context, Div};

use crate::app::navigation::{pages_of, PageId, WorkspaceId};
use crate::app::session::{ArtifactKind, DesignSession};
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::{GuiEvent, GuiState};
use crate::theme;

pub fn render(
    state: &GuiState,
    shell: &WorkspaceShell,
    session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> Div {
    let active = shell.active_page;
    let pages = pages_of(shell.active_workspace);
    let design_ready = state.design.is_some();
    let stale_kinds = session.stale_artifacts_for(shell.active_workspace);
    let workspace_stale = !stale_kinds.is_empty();

    let mut nav = div()
        .id("top-nav")
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(theme::SP1))
        .overflow_hidden();

    for page in pages {
        nav = nav.child(page_button(page, page == active, cx));
    }

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .h(px(44.0))
        .flex_shrink_0()
        .px(px(theme::SP3))
        .bg(theme::surface())
        .border_b_1()
        .border_color(theme::border())
        .text_color(theme::text())
        // Kiri: logo + workspace tag
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP2))
                .flex_shrink_0()
                .child(div().text_size(px(theme::FONT_LG)).child("MIVON"))
                .child(
                    div()
                        .px(px(theme::SP2))
                        .py(px(2.0))
                        .rounded_lg()
                        .bg(theme::accent_soft())
                        .text_color(theme::accent())
                        .text_size(px(theme::FONT_XS))
                        .child(shell.active_workspace.tag()),
                ),
        )
        .child(nav)
        // Kanan: status design + revision + stale
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP1))
                .flex_shrink_0()
                .child(
                    div()
                        .w(px(8.0))
                        .h(px(8.0))
                        .rounded_lg()
                        .bg(if design_ready {
                            theme::success()
                        } else {
                            theme::text_dim()
                        }),
                )
                .child(
                    div()
                        .text_color(theme::text_muted())
                        .text_size(px(theme::FONT_XS))
                        .child(if design_ready {
                            "design ready"
                        } else {
                            "no design"
                        }),
                )
                .child(
                    div()
                        .px(px(theme::SP1))
                        .rounded_lg()
                        .bg(theme::card())
                        .border_1()
                        .border_color(theme::border())
                        .text_color(theme::text_muted())
                        .text_size(px(theme::FONT_XS))
                        .child(format!("rev r{}", session.source_rev)),
                ),
        )
        .child(if workspace_stale {
            div()
                .flex_shrink_0()
                .px(px(theme::SP1))
                .rounded_lg()
                .border_1()
                .border_color(theme::border())
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(format!("STALE {}", stale_label(&stale_kinds)))
                .into_any_element()
        } else {
            div().into_any_element()
        })
        .child(if workspace_stale {
            rebuild_button(cx).into_any_element()
        } else {
            div().into_any_element()
        })
        // Aksi global
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP1))
                .flex_shrink_0()
                .child(action_button(
                    "Compile",
                    "F7",
                    GuiEvent::CompileRequested,
                    cx,
                ))
                .child(action_button("Run", "F5", GuiEvent::RunRequested, cx))
                .child(action_button("Pause", "F8", GuiEvent::PauseRequested, cx))
                .child(action_button("Stop", "F9", GuiEvent::StopRequested, cx))
                .child(action_button(
                    "Restart",
                    "F10",
                    GuiEvent::RestartRequested,
                    cx,
                )),
        )
}

fn page_button(page: PageId, selected: bool, cx: &mut Context<MivonApp>) -> Div {
    let mut item = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(theme::SP1))
        .px(px(theme::SP2))
        .py(px(4.0))
        .rounded_lg()
        .bg(if selected {
            theme::accent_soft()
        } else {
            theme::surface()
        })
        .text_color(if selected {
            theme::accent()
        } else {
            theme::text_muted()
        })
        .text_size(px(theme::FONT_XS))
        .child(
            div()
                .text_color(theme::text_dim())
                .child(format!("{:02}", page.number())),
        )
        .child(page.label());

    if !selected {
        item = item.hover(|style| style.bg(theme::row_hover()));
    }

    item.on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(move |this, _, _, cx| {
            this.navigate(page);
            cx.notify();
        }),
    )
}

fn action_button(
    label: &'static str,
    key: &'static str,
    event: GuiEvent,
    cx: &mut Context<MivonApp>,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP1))
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(3.0))
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .hover(|style| style.bg(theme::row_hover()))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_XS))
                .child(label),
        )
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(key),
        )
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                let _ = this.tx().send(event.clone());
                cx.notify();
            }),
        )
}

/// Ringkasan artifact stale untuk badge, mis. `elaborated,netlist`.
fn stale_label(kinds: &[ArtifactKind]) -> String {
    kinds
        .iter()
        .map(|k| k.label())
        .collect::<Vec<_>>()
        .join(",")
}

/// Tombol Rebuild untuk artifact stale pada workspace aktif.
fn rebuild_button(cx: &mut Context<MivonApp>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(3.0))
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .hover(|style| style.bg(theme::row_hover()))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_XS))
                .child("Rebuild"),
        )
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.rebuild_workspace();
                cx.notify();
            }),
        )
}

/// Banner stale di atas main canvas untuk workspace aktif. Kosong bila tidak
/// ada artifact stale. Artifact tetap bisa dibaca; banner menawarkan Rebuild.
pub fn stale_banner(
    session: &DesignSession,
    workspace: WorkspaceId,
    cx: &mut Context<MivonApp>,
) -> Div {
    let kinds = session.stale_artifacts_for(workspace);
    if kinds.is_empty() {
        return div();
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .flex_shrink_0()
        .mb(px(theme::SP2))
        .px(px(theme::SP3))
        .py(px(theme::SP2))
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .child(
            div()
                .px(px(theme::SP1))
                .rounded_lg()
                .bg(theme::card_alt())
                .text_color(theme::text())
                .text_size(px(theme::FONT_XS))
                .child("STALE"),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_XS))
                .child(format!(
                    "Artifact {} dibuat dari source rev lama (source r{}) — tetap bisa dibaca; rebuild untuk menyegarkan.",
                    stale_label(&kinds),
                    session.source_rev
                )),
        )
        .child(rebuild_button(cx))
}
