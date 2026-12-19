//! Workspace SYNTHESIS — 14 halaman (21–34).

use gpui::{AnyElement, Context};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::MivonApp;
use crate::state::GuiState;

use super::common;

pub fn render(
    page: PageId,
    _state: &mut GuiState,
    _cx: &mut Context<MivonApp>,
) -> AnyElement {
    common::not_implemented(page)
}

pub fn inspector(
    page: PageId,
    _state: &GuiState,
    session: &DesignSession,
) -> AnyElement {
    common::placeholder_inspector(page, session)
}
