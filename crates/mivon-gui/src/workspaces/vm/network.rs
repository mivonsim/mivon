//! 46 — Network Manager: virtual networking (empty state jujur bila belum didukung).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_machine, scroll_body, toolbar};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    let Some(sel) = &data.selected else {
        return no_machine(PageId::VmNetworkManager);
    };
    let Some(controller) = &sel.network_controller else {
        return common::page(PageId::VmNetworkManager, "network belum didukung")
            .child(common::empty_state(
                "Network belum didukung — [network] controller belum dikonfigurasi di machine.toml",
            ))
            .into_any_element();
    };

    let selected = state.selected_row == Some(SelectedRow::VmNic("eth0".to_string()));
    let mut row = if selected {
        table::selected_row()
    } else {
        table::body_row()
    };
    row = row.on_mouse_down(
        gpui::MouseButton::Left,
        cx.listener(|this, _, _, cx| {
            this.select_row(SelectedRow::VmNic("eth0".to_string()));
            cx.notify();
        }),
    );
    let rows = div().flex().flex_col().child(
        row.child(common::col("eth0", 100.0))
            .child(common::col(controller.clone(), 120.0))
            .child(common::col("—", 60.0))
            .child(common::col("—", 80.0))
            .child(common::col("—", 80.0)),
    );

    common::page(
        PageId::VmNetworkManager,
        format!("backend {} · {}", controller, sel.name),
    )
    .child(toolbar(
        "Sumber: machine.toml [network]",
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child("Network Manager"),
            ),
    ))
    .child(
        scroll_body("vm-network-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "NICs",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("NIC", 100.0))
                            .child(common::col("Backend", 120.0))
                            .child(common::col("Link", 60.0))
                            .child(common::col("RX", 80.0))
                            .child(common::col("TX", 80.0)),
                    )
                    .child(rows),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Backend network runtime belum diimplementasikan — statistik link/RX/TX \
                         tidak disimulasikan (`—`).",
                    ),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let sel = state.vm_data.selected.as_ref();
    let backend = sel
        .and_then(|m| m.network_controller.clone())
        .unwrap_or_else(|| "—".to_string());
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("NIC: eth0"),
        )
        .child(common::kv("mac", "—"))
        .child(common::kv("backend", backend))
        .child(common::kv("link", "—"))
        .child(common::kv("ip", "—"))
        .child(common::kv("rx/tx packets", "— / —"))
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child("Data network tidak tersedia di runtime interpreter."),
        )
        .into_any_element()
}
