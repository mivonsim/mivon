//! Helper layout bersama untuk halaman workspace (header halaman, kartu,
//! empty state, baris tabel, placeholder inspector).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Div, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::{ArtifactKind, DesignSession};
use crate::theme;
use crate::ui;

/// Kerangka halaman: latar `bg`, header tipis (judul + nomor + subtitle),
/// lalu body yang diisi pemanggil dengan `.child(...)`.
pub fn page(page: PageId, subtitle: impl Into<String>) -> Div {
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
                .items_center()
                .gap(px(theme::SP2))
                .flex_shrink_0()
                .px(px(theme::SP3))
                .py(px(theme::SP2))
                .bg(theme::surface())
                .border_b_1()
                .border_color(theme::border())
                .child(
                    div()
                        .text_color(theme::text_dim())
                        .text_size(px(theme::FONT_XS))
                        .child(format!("{:02}", page.number())),
                )
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_MD))
                        .child(page.label()),
                )
                .child(div().flex_1().min_w(px(0.0)))
                .child(
                    div()
                        .text_color(theme::text_dim())
                        .text_size(px(theme::FONT_XS))
                        .child(subtitle.into()),
                ),
        )
}

/// Kartu panel berjudul dengan isi.
pub fn card(title: impl Into<String>, body: impl IntoElement) -> Div {
    ui::panel(title, None, body)
}

/// Empty state jujur (bukan data dummy).
pub fn empty_state(message: impl Into<String>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .items_center()
        .justify_center()
        .py(px(theme::SP4))
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child(message.into()),
        )
}

/// Baris key-value memakai `ui::stat_row`.
pub fn kv(label: impl Into<String>, value: impl Into<String>) -> Div {
    ui::stat_row(label, value)
}

/// Baris monospace (kode, log, path).
pub fn mono(text: impl Into<String>) -> Div {
    div()
        .flex_shrink_0()
        .py(px(1.0))
        .text_color(theme::text_muted())
        .text_size(px(theme::FONT_SM))
        .child(text.into())
}

/// Halaman belum diimplementasikan pada tahap ini (placeholder jujur).
pub fn not_implemented(page_id: PageId) -> AnyElement {
    page(page_id, "tahap implementasi berikutnya")
        .child(empty_state(format!(
            "Halaman {:02} {} belum diimplementasikan pada tahap ini",
            page_id.number(),
            page_id.label()
        )))
        .into_any_element()
}

/// Inspector placeholder: ringkasan session + halaman.
pub fn placeholder_inspector(
    page: PageId,
    session: &DesignSession,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP2))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(format!("{:02} {}", page.number(), page.label())),
        )
        .child(kv("Workspace", page.workspace().tag()))
        .child(kv("Project", session.project_id.clone()))
        .child(kv("Source rev", format!("r{}", session.source_rev)))
        .child(kv(
            "Elaborated",
            artifact_label(session, ArtifactKind::Elaborated),
        ))
        .child(kv(
            "Simulation",
            artifact_label(session, ArtifactKind::Simulation),
        ))
        .child(kv("Netlist", artifact_label(session, ArtifactKind::Netlist)))
        .child(kv("VM", artifact_label(session, ArtifactKind::Vm)))
        .into_any_element()
}

fn artifact_label(session: &DesignSession, kind: ArtifactKind) -> String {
    match session.revision_of(kind) {
        Some(rev) => format!(
            "r{}{}",
            rev,
            if session.is_stale(kind) {
                " (stale)"
            } else {
                ""
            }
        ),
        None => "—".to_string(),
    }
}

/// Sel tabel dengan lebar tetap.
pub fn col(label: impl Into<String>, width: f32) -> Div {
    div()
        .w(px(width))
        .flex_shrink_0()
        .truncate()
        .child(label.into())
}

/// Sel tabel fleksibel (mengisi sisa lebar).
pub fn flex_cell(text: impl Into<String>) -> Div {
    div()
        .flex_1()
        .min_w(px(0.0))
        .truncate()
        .child(text.into())
}

/// Kumpulkan path file dari pohon `FileNode` (DFS, dibatasi `limit`).
pub fn collect_files(
    nodes: &[crate::backend::FileNode],
    out: &mut Vec<std::path::PathBuf>,
    limit: usize,
) {
    if out.len() >= limit {
        return;
    }
    for node in nodes {
        if out.len() >= limit {
            return;
        }
        if node.is_dir {
            collect_files(&node.children, out, limit);
        } else {
            out.push(node.path.clone());
        }
    }
}

/// Label relatif terhadap project root (fallback path penuh).
pub fn rel_path(
    path: &std::path::Path,
    root: Option<&std::path::Path>,
) -> String {
    root.and_then(|r| path.strip_prefix(r).ok())
        .unwrap_or(path)
        .display()
        .to_string()
}

/// Role ringkas file untuk badge (berdasarkan nama ekstensi & heuristik).
pub fn file_role(path: &std::path::Path) -> &'static str {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if ext == "svh" || ext == "vh" || ext == "h" {
        "inc"
    } else if name.starts_with("tb") || name.contains("testbench") || name.contains("_tb") {
        "tb"
    } else if name.contains("pkg") {
        "pkg"
    } else if ext == "sv" || ext == "v" {
        "rtl"
    } else {
        "file"
    }
}
