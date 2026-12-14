//! Tool & Environment Manager panel — melihat semua dependency dalam simulation workflow.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

pub struct ToolEnvironmentPanel;

impl ToolEnvironmentPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let env = &state.tool_environment;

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
                    .child("Tool & Environment Manager")
                    .child(div().flex_1().child(""))
                    .child(format!("Simulator: {}", env.simulator.version)),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Simulator:")
                    .child(format!("  Version: {}", env.simulator.version))
                    .child(format!(
                        "  Capabilities: {}",
                        env.simulator.capabilities.len()
                    ))
                    .child(format!("  Enabled: {}", env.simulator.enabled))
                    .child("")
                    .child("Analysis Tools:")
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(env.analysis.iter().map(|t| {
                                table::body_row()
                                    .child(format!("• {} v{}", t.name, t.version))
                                    .child(div().flex_1().child(""))
                                    .child(format!("{} capabilities", t.capabilities.len()))
                            })),
                    )
                    .child("")
                    .child("Integrations:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        env.integrations.iter().map(|i| {
                            table::body_row()
                                .child(format!("• {} ({})", i.name, i.supported_formats.join(", ")))
                                .child(div().flex_1().child(""))
                                .child(if i.enabled { "Enabled" } else { "Disabled" })
                        }),
                    ))
                    .child("")
                    .child("System:")
                    .child(format!("  CPU Cores: {}", env.system.cpu_cores))
                    .child(format!("  Memory: {:.1} GB", env.system.memory_gb))
                    .child(format!("  Threads: {}", env.system.threads))
                    .child(format!("  Storage: {:.1} GB", env.system.storage_gb))
                    .child(format!("  OS: {}", env.system.os))
                    .child("")
                    .child("Configuration:")
                    .child(format!("  Profile: {}", env.configuration.profile))
                    .child(format!("  Policy: {}", env.configuration.policy))
                    .child(format!("  Preference: {}", env.configuration.preference))
                    .child(format!("  Workspace: {}", env.configuration.workspace))
                    .child("")
                    .child("Environment:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        env.environment.iter().map(|e| {
                            table::body_row()
                                .child(format!("• {} v{} ({})", e.name, e.version, e.build_id))
                        }),
                    )),
            )
    }
}
