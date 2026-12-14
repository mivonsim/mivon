//! Derivasi data nyata dari sinyal & waveform hasil simulasi.

use std::collections::HashMap;

use crate::state::{
    CdcInfo, ClockInfo, ClockResetInfo, CompileInfo, ResetInfo, SignalInfo, SignalKind, SignalRow,
    WaveformSignal,
};

/// Bangun daftar `SignalInfo` dari deklarasi compile + nilai simulasi.
///
/// Sumber nyata: `compile_info.signal_info` (kind/width), `ref_counts`
/// (fanout), dan transisi `waveform` (event count & activity). Driver tidak
/// dilacak per-sinyal, jadi dibiarkan `None` — bukan nilai karangan.
pub fn signal_infos(
    compile: Option<&CompileInfo>,
    signals: &[SignalRow],
    waveform: &[WaveformSignal],
) -> Vec<SignalInfo> {
    let mut wf: HashMap<&str, &WaveformSignal> = HashMap::new();
    for w in waveform {
        wf.insert(w.name.as_str(), w);
    }

    let mut out: Vec<SignalInfo> = Vec::with_capacity(signals.len());
    for s in signals {
        let (kind, width, fanout) = match compile {
            Some(ci) => {
                let (kind_str, width) = ci
                    .signal_info
                    .get(&s.name)
                    .cloned()
                    .unwrap_or((s.kind.clone(), s.width));
                let fanout = ci.ref_counts.get(&s.name).copied().unwrap_or(0);
                (parse_kind(&kind_str), width, fanout)
            }
            None => (parse_kind(&s.kind), s.width, 0),
        };

        let (event_count, activity_level) = match wf.get(s.name.as_str()) {
            Some(w) => {
                let events = w.trace.len().saturating_sub(1) as u64;
                let span = w
                    .trace
                    .last()
                    .map(|(t, _)| *t)
                    .unwrap_or(0)
                    .saturating_sub(w.trace.first().map(|(t, _)| *t).unwrap_or(0));
                let activity = if span == 0 {
                    0.0
                } else {
                    (events as f32 / span as f32).clamp(0.0, 1.0)
                };
                (events, activity)
            }
            None => (0, 0.0),
        };

        out.push(SignalInfo {
            name: s.name.clone(),
            width,
            kind,
            hierarchy_path: s.name.clone(),
            driver: None,
            fanout,
            activity_level,
            event_count,
            clock_domain: if is_clock_name(&s.name) {
                Some(s.name.clone())
            } else {
                None
            },
            reset_dependency: is_reset_name(&s.name),
        });
    }

    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Analisis clock/reset dari nama sinyal dan transisi waveform.
///
/// CDC tidak dilacak (butuh analisis lint), jadi `cdc_paths` dibiarkan kosong.
pub fn clock_reset(signals: &[SignalRow], waveform: &[WaveformSignal]) -> ClockResetInfo {
    let mut clocks = Vec::new();
    let mut resets = Vec::new();

    for s in signals {
        if is_clock_name(&s.name) {
            let trace = waveform.iter().find(|w| w.name == s.name);
            let (frequency_mhz, period_ns, duty_cycle_percent, is_stable, missing_edges) =
                clock_metrics(trace);
            clocks.push(ClockInfo {
                name: s.name.clone(),
                path: s.name.clone(),
                frequency_mhz,
                period_ns,
                duty_cycle_percent,
                activity_level: if is_stable { 1.0 } else { 0.0 },
                is_stable,
                missing_edges,
                gating_active: false,
            });
        }

        if is_reset_name(&s.name) {
            let active_low = is_active_low(&s.name);
            let asserted_level = if active_low { "0" } else { "1" };
            resets.push(ResetInfo {
                name: s.name.clone(),
                path: s.name.clone(),
                polarity: if active_low {
                    "active_low"
                } else {
                    "active_high"
                }
                .to_string(),
                source: "signal".to_string(),
                is_asserted: s.value == asserted_level,
                release_time_ns: None,
                affected_signals: Vec::new(),
                reset_domain: "default".to_string(),
            });
        }
    }

    ClockResetInfo {
        total_clocks: clocks.len(),
        total_resets: resets.len(),
        unstable_clocks: clocks.iter().filter(|c| !c.is_stable).count(),
        asserted_resets: resets.iter().filter(|r| r.is_asserted).count(),
        clocks,
        resets,
        cdc_paths: Vec::<CdcInfo>::new(),
    }
}

/// Nama sinyal terlihat seperti clock.
pub fn is_clock_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("clk") || lower.contains("clock") || lower.ends_with("_ck")
}

/// Nama sinyal terlihat seperti reset.
pub fn is_reset_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("rst") || lower.contains("reset")
}

fn is_active_low(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with("_n")
        || lower.ends_with("_b")
        || lower.starts_with("nrst")
        || lower.starts_with("n_rst")
}

fn parse_kind(kind: &str) -> SignalKind {
    match kind.to_ascii_lowercase().as_str() {
        "wire" => SignalKind::Wire,
        "reg" => SignalKind::Reg,
        "input" => SignalKind::Input,
        "output" => SignalKind::Output,
        "inout" => SignalKind::Inout,
        _ => SignalKind::Logic,
    }
}

/// Hitung frekuensi (MHz), periode (ns), duty cycle (%), kestabilan, dan
/// jumlah rising edge dari trace clock nyata.
fn clock_metrics(trace: Option<&WaveformSignal>) -> (f64, f64, f64, bool, u64) {
    let Some(w) = trace else {
        return (0.0, 0.0, 0.0, false, 0);
    };

    let mut rises: Vec<u64> = Vec::new();
    let mut prev: Option<&str> = None;
    let mut high_time: u64 = 0;
    let mut high_spans: u64 = 0;
    let mut rise_at: Option<u64> = None;

    for (t, v) in &w.trace {
        if v == "1" && prev != Some("1") {
            rises.push(*t);
            if rise_at.is_none() {
                rise_at = Some(*t);
            }
        } else if v != "1" {
            if let Some(r) = rise_at.take() {
                high_time += t.saturating_sub(r);
                high_spans += 1;
            }
        }
        prev = Some(v.as_str());
    }

    let edges = rises.len() as u64;
    if rises.len() < 2 {
        return (0.0, 0.0, 0.0, false, edges);
    }

    let mut diffs: Vec<u64> = rises
        .windows(2)
        .map(|w| w[1].saturating_sub(w[0]))
        .filter(|d| *d > 0)
        .collect();
    if diffs.is_empty() {
        return (0.0, 0.0, 0.0, false, edges);
    }
    diffs.sort_unstable();
    let period = diffs[diffs.len() / 2] as f64;
    if period <= 0.0 {
        return (0.0, 0.0, 0.0, false, edges);
    }

    let duty = if high_spans > 0 {
        (high_time as f64 / high_spans as f64) / period * 100.0
    } else {
        0.0
    };
    let frequency_mhz = 1000.0 / period;
    (frequency_mhz, period, duty.clamp(0.0, 100.0), true, edges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(name: &str, width: usize, value: &str) -> SignalRow {
        SignalRow {
            name: name.into(),
            width,
            value: value.into(),
            kind: "logic".into(),
        }
    }

    fn wf(name: &str, width: usize, trace: Vec<(u64, &str)>) -> WaveformSignal {
        WaveformSignal {
            name: name.into(),
            width,
            trace: trace.into_iter().map(|(t, v)| (t, v.to_string())).collect(),
        }
    }

    #[test]
    fn signal_infos_counts_events_and_fanout() {
        let mut compile = CompileInfo::default();
        compile
            .signal_info
            .insert("clk".into(), ("logic".into(), 1));
        compile.ref_counts.insert("clk".into(), 7);
        let signals = vec![sig("clk", 1, "1")];
        let waveform = vec![wf("clk", 1, vec![(0, "0"), (5, "1"), (10, "0")])];

        let infos = signal_infos(Some(&compile), &signals, &waveform);
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].fanout, 7);
        assert_eq!(infos[0].event_count, 2);
        assert!(infos[0].clock_domain.is_some());
    }

    #[test]
    fn clock_metrics_detects_period() {
        // Toggle tiap 10 ns → periode 20 ns, 50 MHz.
        let waveform = vec![wf(
            "clk",
            1,
            vec![(0, "0"), (10, "1"), (20, "0"), (30, "1"), (40, "0")],
        )];
        let info = clock_reset(&[sig("clk", 1, "0")], &waveform);
        assert_eq!(info.total_clocks, 1);
        let c = &info.clocks[0];
        assert!(c.is_stable);
        assert!((c.period_ns - 20.0).abs() < 0.001);
        assert!((c.frequency_mhz - 50.0).abs() < 0.001);
    }

    #[test]
    fn reset_detected_with_polarity() {
        let info = clock_reset(&[sig("rst_n", 1, "0"), sig("clk", 1, "0")], &[]);
        assert_eq!(info.total_resets, 1);
        assert_eq!(info.asserted_resets, 1);
        assert_eq!(info.resets[0].polarity, "active_low");
    }
}
