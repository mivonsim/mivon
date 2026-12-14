//! Causal Dependency Graph — forward trace (input → output) dan reverse trace
//! (output → input) untuk analisis failure. Memisahkan observed vs inferred
//! causality.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{CausalEdge, EdgeType, GuiState};
use crate::theme;
use crate::ui::table;

pub struct CausalGraphPanel;

impl CausalGraphPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let graph = &state.causal_graph;

        if graph.nodes.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme::bg())
                .text_color(theme::text_dim())
                .child("Causal Dependency Graph")
                .child("Tidak ada causal graph — jalankan simulasi dulu (F5)");
        }

        let observed_count = graph.edges.iter().filter(|e| e.observed).count();
        let inferred_count = graph.edges.len() - observed_count;

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg())
            .text_color(theme::text())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(theme::border())
                    .child("Causal Dependency Graph")
                    .child(div().flex_1().child(format!(
                        "Nodes: {} | Edges: {} (observed: {}, inferred: {})",
                        graph.nodes.len(),
                        graph.edges.len(),
                        observed_count,
                        inferred_count
                    ))),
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
            .child(div().flex().flex_col().children(nodes.iter().map(|node| {
                table::body_row().child(format!("{} [{}]", node.label, node.node_type))
            })))
    }

    fn render_edges(edges: &[CausalEdge]) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child("Edges:")
            .child(div().flex().flex_col().children(edges.iter().map(|edge| {
                let _color = if edge.observed {
                    theme::accent() // cyan for observed
                } else {
                    theme::warn() // amber for inferred
                };
                let type_label = match edge.edge_type {
                    EdgeType::Combinational => "Comb",
                    EdgeType::Sequential => "Seq",
                    EdgeType::Clock => "Clk",
                    EdgeType::Reset => "Rst",
                };
                table::body_row()
                    .child(format!("{} → {} [{}]", edge.from, edge.to, type_label))
                    .child(if edge.observed {
                        "observed"
                    } else {
                        "inferred"
                    })
                    .text_color(if edge.observed {
                        theme::success()
                    } else {
                        theme::warn()
                    })
            })))
    }
}
