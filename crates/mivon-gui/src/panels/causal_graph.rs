//! Causal Dependency Graph — forward trace (input → output) dan reverse trace
//! (output → input) untuk analisis failure. Memisahkan observed vs inferred
//! causality.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{CausalEdge, CausalGraph, EdgeType, GuiState};

pub struct CausalGraphPanel;

impl CausalGraphPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let graph = &state.causal_graph;

        if graph.nodes.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(0x0f0f0f))
                .text_color(rgb(0x888888))
                .child("Causal Dependency Graph")
                .child("Tidak ada causal graph — jalankan simulasi dulu (F5)");
        }

        let observed_count = graph.edges.iter().filter(|e| e.observed).count();
        let inferred_count = graph.edges.len() - observed_count;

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
                    .child("Causal Dependency Graph")
                    .child(
                        div()
                            .flex_1()
                            .child(format!(
                                "Nodes: {} | Edges: {} (observed: {}, inferred: {})",
                                graph.nodes.len(),
                                graph.edges.len(),
                                observed_count,
                                inferred_count
                            )),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Legend:")
                    .child("● Observed causality (didukung data simulasi)")
                    .child("○ Inferred causality (hipotesis analisis)")
                    .child("")
                    .child(Self::render_nodes(&graph.nodes))
                    .child("")
                    .child(Self::render_edges(&graph.edges)),
            )
    }

    fn render_nodes(nodes: &[crate::state::CausalNode]) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child("Nodes:")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        nodes.iter().map(|node| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("{} [{}]", node.label, node.node_type))
                        })
                    ),
            )
    }

    fn render_edges(edges: &[CausalEdge]) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child("Edges:")
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        edges.iter().map(|edge| {
                            let color = if edge.observed {
                                rgb(0x0ea5e9) // cyan for observed
                            } else {
                                rgb(0xf59e0b) // amber for inferred
                            };
                            let type_label = match edge.edge_type {
                                EdgeType::Combinational => "Comb",
                                EdgeType::Sequential => "Seq",
                                EdgeType::Clock => "Clk",
                                EdgeType::Reset => "Rst",
                            };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("{} → {} [{}]", edge.from, edge.to, type_label))
                                .child(if edge.observed {
                                    "observed"
                                } else {
                                    "inferred"
                                })
                                .text_color(if edge.observed {
                                    rgb(0x4ade80)
                                } else {
                                    rgb(0xf59e0b)
                                })
                        })
                    ),
            )
    }
}
