//! Dispatcher 4 workspace × 50 halaman.

pub mod common;
pub mod editor;
pub mod simulation;
pub mod synthesis;
pub mod vm;

use gpui::AnyElement;
use gpui::Context;

use crate::app::navigation::{PageId, WorkspaceId};
use crate::app::session::DesignSession;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::GuiState;

/// Render halaman aktif sesuai workspace pemiliknya.
pub fn render(
    page: PageId,
    state: &mut GuiState,
    shell: &WorkspaceShell,
    session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> AnyElement {
    match page.workspace() {
        WorkspaceId::Editor => editor::render(page, state, shell, session, cx),
        WorkspaceId::Simulation => simulation::render(page, state, shell, session, cx),
        WorkspaceId::Synthesis => synthesis::render(page, state, shell, session, cx),
        WorkspaceId::Vm => vm::render(page, state, shell, session, cx),
    }
}

/// Konten inspector untuk halaman aktif.
pub fn inspector(
    page: PageId,
    state: &GuiState,
    shell: &WorkspaceShell,
    session: &DesignSession,
) -> AnyElement {
    match page.workspace() {
        WorkspaceId::Editor => editor::inspector(page, state, shell, session),
        WorkspaceId::Simulation => simulation::inspector(page, state, shell, session),
        WorkspaceId::Synthesis => synthesis::inspector(page, state, shell, session),
        WorkspaceId::Vm => vm::inspector(page, state, shell, session),
    }
}
