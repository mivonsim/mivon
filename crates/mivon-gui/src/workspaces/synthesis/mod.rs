//! Workspace SYNTHESIS — 14 halaman (21–34).

use gpui::{AnyElement, Context};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::GuiState;

use super::common;

pub fn render(
    page: PageId,
    _state: &mut GuiState,
    _shell: &WorkspaceShell,
    _session: &DesignSession,
    _cx: &mut Context<MivonApp>,
) -> AnyElement {
    common::not_implemented(page)
}

pub fn inspector(
    page: PageId,
    _state: &GuiState,
    _shell: &WorkspaceShell,
    session: &DesignSession,
) -> AnyElement {
    common::placeholder_inspector(page, session)
}
