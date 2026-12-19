//! 19 — Replay Studio: timeline scrubbing, step forward/backward, snapshot
//! state sinyal, compare recording. Data dari waveform/event simulator nyata.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::session::DesignSession;
use crate::app::MivonApp;
use crate::state::{GuiState, WaveformSignal};
use crate::theme;

use super::super::common;

pub fn render(
    state: &GuiState,
    session: &DesignSession,
    cx: &mut Context<MivonApp>,
) -> AnyElement {
    if state.waveform.is_empty() {
        return common::page(PageId::SimReplayStudio, "belum ada rekaman")
            .child(common::empty_state(
                "Belum ada rekaman sesi — jalankan simulasi (F5)",
            ))
            .into_any_element();
    }

    let times = common::event_times(&state.waveform);
    let cur = state.wave_cursor.min(state.trace_t_max);
    let snapshots = state
        .waveform
        .iter()
        .map(|w| w.trace.len())
        .sum::<usize>();

    // Snapshot state sinyal pada posisi timeline saat ini.
    let mut snapshot_col = div().flex().flex_col();
    for sig in state.waveform.iter().take(40) {
        let value = common::value_at(&sig.trace, cur);
        snapshot_col = snapshot_col.child(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(1.0))
                .child(common::col(sig.name.clone(), 160.0))
                .child(common::col(
                    if value.is_empty() { "—" } else { value },
                    100.0,
                ))
                .child(common::col(format!("{}b", sig.width), 48.0)),
        );
    }

    // Event di sekitar posisi timeline.
    let mut event_col = div().flex().flex_col();
    let near: Vec<_> = state
        .events
        .iter()
        .filter(|e| e.t <= cur)
        .rev()
        .take(8)
        .collect();
    if near.is_empty() {
        event_col = event_col.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Belum ada event sebelum posisi ini"),
        );
    } else {
        for ev in near.into_iter().rev() {
            event_col = event_col.child(common::mono(format!(
                "{:>6} ns  {} = {}",
                ev.t, ev.name, ev.value
            )));
        }
    }

    let compare_info = if state.prev_waveform.is_empty() {
        "belum ada baseline run sebelumnya".to_string()
    } else {
        let c = &state.comparison_result;
        format!(
            "{} signal berubah · {} tidak berubah (dari {} sinyal dibandingkan)",
            c.behavioral_change_count,
            c.unchanged_count,
            c.signal_diffs.len()
        )
    };

    let failure_note = if state.failures.is_empty() {
        "tidak ada failure".to_string()
    } else {
        format!(
            "{} failure tercatat; timestamp failure belum direkam engine (lihat Assertion Monitor)",
            state.failures.len()
        )
    };

    common::page(PageId::SimReplayStudio, format!(
        "{} events · {} snapshots · t={} ns",
        state.events.len(),
        snapshots,
        cur
    ))
    .child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP1))
            .flex_shrink_0()
            .px(px(theme::SP3))
            .py(px(theme::SP2))
            .child(replay_btn("⏮", cx, move |s| s.wave_cursor = 0))
            .child(replay_btn("◀ step", cx, move |s| {
                let times = common::event_times(&s.waveform);
                if let Some(t) = times.iter().rev().find(|t| **t < s.wave_cursor) {
                    s.wave_cursor = *t;
                }
            }))
            .child(replay_btn("step ▶", cx, move |s| {
                let times = common::event_times(&s.waveform);
                if let Some(t) = times.iter().find(|t| **t > s.wave_cursor) {
                    s.wave_cursor = *t;
                }
            }))
            .child(replay_btn("⏭", cx, move |s| {
                s.wave_cursor = s.trace_t_max;
            }))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!(
                        "Timeline {}/{} ns · {} transisi",
                        cur,
                        state.trace_t_max,
                        times.len()
                    )),
            ),
    )
    .child(
        div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(theme::SP3))
            .p(px(theme::SP3))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .gap(px(theme::SP3))
                    .child(common::card(
                        "Signal state reconstruction",
                        div()
                            .id("replay-snapshot-scroll")
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .child(snapshot_col),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(360.0))
                    .flex_shrink_0()
                    .min_h(px(0.0))
                    .gap(px(theme::SP3))
                    .child(common::card(
                        "Events before timeline",
                        div()
                            .id("replay-event-scroll")
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .child(event_col),
                    ))
                    .child(common::card(
                        "Recording & compare",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(theme::SP1))
                            .child(common::kv("Events", state.events.len().to_string()))
                            .child(common::kv("Snapshots", snapshots.to_string()))
                            .child(common::kv(
                                "Checkpoints",
                                "10 (derived 0..t_max)".to_string(),
                            ))
                            .child(common::kv("Source rev", format!("r{}", session.source_rev)))
                            .child(common::kv(
                                "Config",
                                format!("max_time={}", state.max_time),
                            ))
                            .child(common::kv("Compare", compare_info))
                            .child(common::kv("Failure", failure_note)),
                    )),
            ),
    )
    .into_any_element()
}

fn replay_btn(
    label: &'static str,
    cx: &mut Context<MivonApp>,
    f: impl Fn(&mut GuiState) + 'static,
) -> gpui::Div {
    div()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(3.0))
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .hover(|style| style.bg(theme::row_hover()))
        .text_color(theme::text())
        .text_size(px(theme::FONT_XS))
        .child(label)
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                f(this.state_mut());
                cx.notify();
            }),
        )
}

pub fn inspector(state: &GuiState, session: &DesignSession) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Cursor", format!("{} ns", state.wave_cursor)))
        .child(common::kv("Events", state.events.len().to_string()))
        .child(common::kv(
            "Snapshots",
            state
                .waveform
                .iter()
                .map(|w| w.trace.len())
                .sum::<usize>()
                .to_string(),
        ))
        .child(common::kv("Source rev", format!("r{}", session.source_rev)))
        .child(common::kv(
            "Baseline",
            if state.prev_waveform.is_empty() {
                "—".to_string()
            } else {
                format!("{} signals", state.prev_waveform.len())
            },
        ))
        .into_any_element()
}

#[allow(dead_code)]
fn _signal(_: &WaveformSignal) {}
