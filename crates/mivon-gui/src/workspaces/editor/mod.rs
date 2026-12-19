//! Workspace EDITOR — 8 halaman (01–08).

use gpui::{AnyElement, Context};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::GuiState;

pub mod dependency_graph;
pub mod diagnostics;
#[allow(clippy::module_inception)]
pub mod editor;
pub mod explorer;
pub mod intelligence;
pub mod outline;
pub mod refactoring;
pub mod symbols;

pub fn render(
    page: PageId,
    state: &mut GuiState,
    shell: &WorkspaceShell,
    _session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> AnyElement {
    match page {
        PageId::EditorExplorer => explorer::render(state, shell, cx),
        PageId::EditorEditor => editor::render(state, shell, cx),
        PageId::EditorOutline => outline::render(state, shell, cx),
        PageId::EditorSymbolSearch => symbols::render(state, shell, cx),
        PageId::EditorIntelligence => intelligence::render(state, shell),
        PageId::EditorLintDiagnostics => diagnostics::render(state, cx),
        PageId::EditorDependencyGraph => dependency_graph::render(state, cx),
        PageId::EditorRefactoring => refactoring::render(state, shell),
        _ => super::common::not_implemented(page),
    }
}

pub fn inspector(
    page: PageId,
    state: &GuiState,
    shell: &WorkspaceShell,
    session: &DesignSession,
) -> AnyElement {
    match page {
        PageId::EditorExplorer => explorer::inspector(state, shell),
        PageId::EditorEditor => editor::inspector(state, shell),
        PageId::EditorOutline => outline::inspector(state, shell),
        PageId::EditorSymbolSearch => symbols::inspector(state, shell),
        PageId::EditorIntelligence => intelligence::inspector(state, shell),
        PageId::EditorLintDiagnostics => diagnostics::inspector(state),
        PageId::EditorDependencyGraph => dependency_graph::inspector(state),
        PageId::EditorRefactoring => refactoring::inspector(state, shell),
        _ => super::common::placeholder_inspector(page, session),
    }
}
