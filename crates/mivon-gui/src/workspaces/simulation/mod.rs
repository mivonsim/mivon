//! Workspace SIMULATION — 12 halaman (09–20).

use gpui::{AnyElement, Context};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::GuiState;

pub mod assertions;
pub mod coverage;
pub mod events;
pub mod overview;
pub mod processes;
pub mod replay;
pub mod reports;
pub mod run_control;
pub mod signals;
pub mod testbench;
pub mod time_controller;
pub mod waveform;

pub fn render(
    page: PageId,
    state: &mut GuiState,
    shell: &WorkspaceShell,
    session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> AnyElement {
    match page {
        PageId::SimOverview => overview::render(state, session, cx),
        PageId::SimRunControl => run_control::render(state, cx),
        PageId::SimTestbench => testbench::render(state, shell, cx),
        PageId::SimWaveform => waveform::render(state, cx),
        PageId::SimSignalBrowser => signals::render(state, cx),
        PageId::SimTimeController => time_controller::render(state, cx),
        PageId::SimEventInspector => events::render(state, cx),
        PageId::SimProcessMonitor => processes::render(state, cx),
        PageId::SimAssertionMonitor => assertions::render(state, cx),
        PageId::SimCoverage => coverage::render(state, cx),
        PageId::SimReplayStudio => replay::render(state, session, cx),
        PageId::SimReports => reports::render(state, session, cx),
        _ => super::common::not_implemented(page),
    }
}

pub fn inspector(
    page: PageId,
    state: &GuiState,
    _shell: &WorkspaceShell,
    session: &DesignSession,
) -> AnyElement {
    match page {
        PageId::SimOverview => overview::inspector(state, session),
        PageId::SimRunControl => run_control::inspector(state),
        PageId::SimTestbench => testbench::inspector(state),
        PageId::SimWaveform => waveform::inspector(state),
        PageId::SimSignalBrowser => signals::inspector(state),
        PageId::SimTimeController => time_controller::inspector(state),
        PageId::SimEventInspector => events::inspector(state),
        PageId::SimProcessMonitor => processes::inspector(state),
        PageId::SimAssertionMonitor => assertions::inspector(state),
        PageId::SimCoverage => coverage::inspector(state),
        PageId::SimReplayStudio => replay::inspector(state, session),
        PageId::SimReports => reports::inspector(state),
        _ => super::common::placeholder_inspector(page, session),
    }
}
