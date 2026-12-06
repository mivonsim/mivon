//! Transaction & Protocol Analysis — analisis transaksi tingkat protokol
//! (AXI, AXI-Lite, APB, AHB, Wishbone, Avalon, SPI, I2C, UART) dengan drill-down.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{GuiState, ProtocolStatus, TransactionResult};

pub struct TransactionAnalysisPanel;

impl TransactionAnalysisPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let tx_result = &state.transaction_result;

        if tx_result.transactions.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(0x0f0f0f))
                .text_color(rgb(0x888888))
                .child("Transaction & Protocol Analysis")
                .child("Tidak ada data transaksi — jalankan simulasi dulu (F5)");
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x0f0f0f))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .child("Transaction & Protocol Analysis")
                    .child(div().flex_1().child(""))
                    .child(format!("Total: {} | Pass: {} | Error: {}", tx_result.total_count, tx_result.pass_count, tx_result.error_count))
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x94a3b8))
                    .child(Self::render_protocol_summary(&tx_result.protocol_counts))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_transaction_table(&tx_result.transactions)),
            )
    }

    fn render_protocol_summary(counts: &[(crate::state::ProtocolType, usize)]) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .children(
                counts.iter().map(|(proto, count)| {
                    let label = match proto {
                        crate::state::ProtocolType::AXI => "AXI",
                        crate::state::ProtocolType::AXILite => "AXI-Lite",
                        crate::state::ProtocolType::APB => "APB",
                        crate::state::ProtocolType::AHB => "AHB",
                        crate::state::ProtocolType::Wishbone => "Wishbone",
                        crate::state::ProtocolType::Avalon => "Avalon",
                        crate::state::ProtocolType::SPI => "SPI",
                        crate::state::ProtocolType::I2C => "I2C",
                        crate::state::ProtocolType::UART => "UART",
                        crate::state::ProtocolType::Custom => "Custom",
                    };
                    div()
                        .flex()
                        .flex_row()
                        .px(px(8.0))
                        .py(px(4.0))
                        .bg(rgb(0x171717))
                        .text_color(rgb(0xe0e0e0))
                        .child(format!("{}: {}", label, count))
                })
            )
    }

    fn render_transaction_table(transactions: &[crate::state::Transaction]) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(4.0))
                    .py(px(2.0))
                    .bg(rgb(0x1a1a1a))
                    .text_color(rgb(0x666666))
                    .child("ID")
                    .child("Protocol")
                    .child("Start (ns)")
                    .child("End (ns)")
                    .child("Duration")
                    .child("Operation")
                    .child("Address")
                    .child("Status")
                    .child("Latency")
                    .child("Wait States")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        transactions.iter().map(|tx| {
                            let status_color = match tx.status.as_str() {
                                "Pass" => rgb(0x4ade80),
                                "Error" => rgb(0xef4444),
                                _ => rgb(0x94a3b8),
                            };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(tx.id.clone())
                                .child(format!("{:?}", tx.protocol))
                                .child(format!("{}", tx.start_time))
                                .child(format!("{}", tx.end_time))
                                .child(format!("{:.1}", tx.duration_ns))
                                .child(tx.operation.clone())
                                .child(tx.address.clone())
                                .child(tx.status.clone())
                                .text_color(status_color)
                                .child(format!("{:.1}", tx.latency_ns))
                                .child(format!("{}", tx.wait_states))
                        })
                    ),
            )
    }
}
