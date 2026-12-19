//! Workspace SYNTHESIS — 14 halaman (21–34).
//!
//! Semua halaman memakai data nyata dari `IrDesign` (hasil compile) dan
//! `SynthData` (hasil pipeline synthesis di worker thread). Label `EST`
//! menandai angka estimasi model; tidak ada angka sign-off palsu.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::workspace::WorkspaceShell;
use crate::app::MivonApp;
use crate::state::{GuiEvent, GuiState};
use crate::theme;

use super::common;

pub mod area;
pub mod boolean;
pub mod elaboration;
pub mod fsm;
pub mod hierarchy;
pub mod lowering;
pub mod mapping;
pub mod netlist;
pub mod optimization;
pub mod overview;
pub mod power;
pub mod reports;
pub mod source_analysis;
pub mod timing;

pub fn render(
    page: PageId,
    state: &mut GuiState,
    _shell: &WorkspaceShell,
    session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> AnyElement {
    match page {
        PageId::SynthOverview => overview::render(state, session, cx),
        PageId::SynthSourceAnalysis => source_analysis::render(state, cx),
        PageId::SynthElaboration => elaboration::render(state, cx),
        PageId::SynthDesignHierarchy => hierarchy::render(state, cx),
        PageId::SynthProcessLowering => lowering::render(state, cx),
        PageId::SynthLogicOptimization => optimization::render(state, cx),
        PageId::SynthBooleanAnalysis => boolean::render(state, cx),
        PageId::SynthFsmExtraction => fsm::render(state, cx),
        PageId::SynthTechnologyMapping => mapping::render(state, cx),
        PageId::SynthNetlistViewer => netlist::render(state, cx),
        PageId::SynthTimingAnalysis => timing::render(state, cx),
        PageId::SynthAreaAnalysis => area::render(state, cx),
        PageId::SynthPowerAnalysis => power::render(state, cx),
        PageId::SynthReports => reports::render(state, session, cx),
        _ => common::not_implemented(page),
    }
}

pub fn inspector(
    page: PageId,
    state: &GuiState,
    _shell: &WorkspaceShell,
    session: &DesignSession,
) -> AnyElement {
    match page {
        PageId::SynthOverview => overview::inspector(state, session),
        PageId::SynthSourceAnalysis => source_analysis::inspector(state),
        PageId::SynthElaboration => elaboration::inspector(state),
        PageId::SynthDesignHierarchy => hierarchy::inspector(state),
        PageId::SynthProcessLowering => lowering::inspector(state),
        PageId::SynthLogicOptimization => optimization::inspector(state),
        PageId::SynthBooleanAnalysis => boolean::inspector(state),
        PageId::SynthFsmExtraction => fsm::inspector(state),
        PageId::SynthTechnologyMapping => mapping::inspector(state),
        PageId::SynthNetlistViewer => netlist::inspector(state),
        PageId::SynthTimingAnalysis => timing::inspector(state),
        PageId::SynthAreaAnalysis => area::inspector(state),
        PageId::SynthPowerAnalysis => power::inspector(state),
        PageId::SynthReports => reports::inspector(state, session),
        _ => common::placeholder_inspector(page, session),
    }
}

/// Tombol "Run synthesis" (F6).
pub fn run_button(cx: &mut Context<MivonApp>) -> gpui::Div {
    common::action_button("Run synthesis", "F6", GuiEvent::SynthRequested, cx)
}

/// Empty state bila design belum di-compile.
pub fn no_design(page: PageId) -> AnyElement {
    common::page(page, "belum ada design")
        .child(common::empty_state(
            "Belum ada design ter-elaborasi — Compile dulu (F7)",
        ))
        .into_any_element()
}

/// Empty state bila design ada tetapi sintesis belum dijalankan.
pub fn no_synth(page: PageId, cx: &mut Context<MivonApp>) -> AnyElement {
    common::page(page, "belum ada hasil sintesis")
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SP2))
                .flex_shrink_0()
                .px(px(theme::SP3))
                .py(px(theme::SP2))
                .child(run_button(cx)),
        )
        .child(common::empty_state(
            "Jalankan sintesis dulu (F6 Run synthesis)",
        ))
        .into_any_element()
}

/// Baris toolbar standar halaman synthesis (aksi + info kanan).
pub fn toolbar(
    info: impl Into<String>,
    extra: impl IntoElement,
) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SP2))
        .flex_shrink_0()
        .px(px(theme::SP3))
        .py(px(theme::SP2))
        .child(extra)
        .child(div().flex_1().min_w(px(0.0)))
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(info.into()),
        )
}

/// Kotak filter (read-only display — input teks belum tersedia).
pub fn filter_box(value: &str) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(0.0))
        .px(px(theme::SP2))
        .py(px(4.0))
        .rounded_lg()
        .bg(theme::card_alt())
        .border_1()
        .border_color(theme::border())
        .text_color(theme::text_muted())
        .text_size(px(theme::FONT_SM))
        .child(if value.is_empty() {
            "Filter…".to_string()
        } else {
            format!("Filter: {}", value)
        })
}

/// Scroll container body halaman.
pub fn scroll_body(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .px(px(theme::SP3))
}
