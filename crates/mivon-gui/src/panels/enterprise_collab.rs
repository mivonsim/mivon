//! Enterprise Workflow & Team Collaboration panel — shared investigation, run references,
//! evidence linking, review comments, finding assignment, status workflow, workspace profiles,
//! baseline management, history, audit trail, export package, reproducibility.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct EnterpriseCollabPanel;

impl EnterpriseCollabPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let collab = &state.enterprise_collab;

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
                    .child("Enterprise Workflow & Team Collaboration")
                    .child(div().flex_1().child(""))
                    .child(format!(
                        "Shared Investigations: {}",
                        collab.shared_investigation.len()
                    ))
                    .child(format!("Run References: {}", collab.run_references.len()))
                    .child(format!("Audit Trail: {}", collab.audit_trail.len())),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Shared Investigation:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.shared_investigation.iter().map(|inv| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {} ({})", inv.investigation_id, inv.title))
                                .child(div().flex_1().child(""))
                                .child(if inv.can_edit {
                                    "Editable"
                                } else {
                                    "Read-only"
                                })
                        }),
                    ))
                    .child("")
                    .child("Run References:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.run_references.iter().map(|ref_| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {} ({})", ref_.run_id, ref_.run_name))
                                .child(div().flex_1().child(""))
                                .child(format!("{} references", ref_.reference_count))
                        }),
                    ))
                    .child("")
                    .child("Evidence Linking:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.evidence_linking.iter().map(|ev| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!(
                                    "• {} → {} ({})",
                                    ev.evidence_id, ev.linked_to, ev.link_type
                                ))
                        }),
                    ))
                    .child("")
                    .child("Review Comments:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.review_comments.iter().map(|c| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {}: {}", c.author, c.comment))
                                .child(div().flex_1().child(""))
                                .child(c.finding_id.clone())
                        }),
                    ))
                    .child("")
                    .child("Finding Assignment:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.finding_assignment.iter().map(|f| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {} → {}", f.finding_id, f.assigned_to))
                                .child(div().flex_1().child(""))
                                .child(f.status.clone())
                        }),
                    ))
                    .child("")
                    .child("Status Workflow:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.status_workflow.iter().map(|w| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {}: {}", w.finding_id, w.current_status))
                        }),
                    ))
                    .child("")
                    .child("Workspace Profiles:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.workspace_profiles.iter().map(|p| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {} ({})", p.profile_name, p.owner))
                                .child(div().flex_1().child(""))
                                .child(if p.is_shared { "Shared" } else { "Private" })
                        }),
                    ))
                    .child("")
                    .child("Baseline Management:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.baseline_management.iter().map(|b| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {} ({})", b.baseline_id, b.baseline_name))
                                .child(div().flex_1().child(""))
                                .child(format!("{} runs", b.run_count))
                        }),
                    ))
                    .child("")
                    .child("History:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.history.iter().map(|h| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {}: {} by {}", h.action, h.entry_id, h.actor))
                        }),
                    ))
                    .child("")
                    .child("Audit Trail:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.audit_trail.iter().map(|a| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {}: {} by {}", a.action, a.resource, a.actor))
                        }),
                    ))
                    .child("")
                    .child("Export Package:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.export_package.iter().map(|p| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {} ({} MB)", p.package_name, p.size_mb))
                                .child(div().flex_1().child(""))
                                .child(format!("format: {}", p.format))
                        }),
                    ))
                    .child("")
                    .child("Reproducibility:")
                    .child(div().flex().flex_col().gap(px(2.0)).children(
                        collab.reproducibility.iter().map(|r| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("• {} ({})", r.run_id, r.record_id))
                                .child(div().flex_1().child(""))
                                .child(if r.is_reproducible {
                                    "Reproducible"
                                } else {
                                    "Not Reproducible"
                                })
                        }),
                    )),
            )
    }
}
