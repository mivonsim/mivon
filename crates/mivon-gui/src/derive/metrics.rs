//! Derivasi metrik runtime (profiler) dan perbandingan dua run.

use std::collections::HashMap;

use crate::state::{
    ComparisonResult, MemoryMetric, ProfilerResult, RegressionType, SchedulerMetric, SignalDiff,
    SimInfo, WaveformSignal,
};

/// Bangun hasil profiler dari metrik simulasi nyata + RSS proses.
///
/// CPU per-module tidak diukur engine, jadi `cpu_metrics` dibiarkan kosong
/// (bukan angka karangan). Scheduler metric memakai counter engine nyata.
pub fn profiler(sim: &SimInfo) -> ProfilerResult {
    let (rss_mb, peak_rss_mb) = process_rss_mb();

    let scheduler_metrics = vec![SchedulerMetric {
        name: "event-loop".to_string(),
        event_count: sim.events_processed,
        event_rate: sim.events_per_delta,
        delta_cycle: sim.delta_cycles,
        queue_depth: sim.sensitive_triggers,
        wakeup_freq: sim.processes_evaluated,
    }];

    let memory_metrics = if rss_mb > 0.0 {
        vec![MemoryMetric {
            name: "process".to_string(),
            current_rss_mb: rss_mb,
            peak_rss_mb,
            heap_alloc_mb: 0.0,
            allocation_count: 0,
        }]
    } else {
        Vec::new()
    };

    let mut anomaly_flags = Vec::new();
    if sim.delta_cycles > 10_000 {
        anomaly_flags.push(format!("delta cycles tinggi: {}", sim.delta_cycles));
    }
    if sim.events_per_delta > 100_000.0 {
        anomaly_flags.push(format!("events/delta tinggi: {:.0}", sim.events_per_delta));
    }

    ProfilerResult {
        cpu_metrics: Vec::new(),
        memory_metrics,
        scheduler_metrics,
        total_runtime_ms: sim.sim_time_ms,
        total_rss_mb: rss_mb,
        total_cpu_percent: 0.0,
        anomaly_flags,
    }
}

/// Bandingkan waveform run sebelumnya dengan run sekarang.
///
/// Hanya sinyal yang ada di kedua run yang dibandingkan. Tanpa baseline,
/// kembalikan hasil kosong agar UI menampilkan "belum ada perbandingan".
pub fn comparison(prev: &[WaveformSignal], cur: &[WaveformSignal]) -> ComparisonResult {
    if prev.is_empty() || cur.is_empty() {
        return ComparisonResult::default();
    }

    let prev_map: HashMap<&str, &WaveformSignal> =
        prev.iter().map(|w| (w.name.as_str(), w)).collect();

    let mut diffs: Vec<SignalDiff> = Vec::new();
    let mut unchanged = 0usize;
    let mut behavioral = 0usize;

    for w in cur {
        let Some(p) = prev_map.get(w.name.as_str()) else {
            continue;
        };
        let value_a = p.trace.last().map(|(_, v)| v.clone()).unwrap_or_default();
        let value_b = w.trace.last().map(|(_, v)| v.clone()).unwrap_or_default();
        let changed = value_a != value_b;
        let regression_type = if changed {
            behavioral += 1;
            RegressionType::BehavioralChange
        } else {
            unchanged += 1;
            RegressionType::Unchanged
        };
        diffs.push(SignalDiff {
            name: w.name.clone(),
            path: w.name.clone(),
            width: w.width,
            value_a,
            value_b,
            changed,
            regression_type,
        });
    }

    diffs.sort_by(|a, b| a.name.cmp(&b.name));

    ComparisonResult {
        run_a_name: "previous".to_string(),
        run_b_name: "current".to_string(),
        signal_diffs: diffs,
        timing_deltas: Vec::new(),
        assertion_diffs: Vec::new(),
        coverage_delta: 0.0,
        regression_count: 0,
        improvement_count: 0,
        behavioral_change_count: behavioral,
        unchanged_count: unchanged,
    }
}

/// RSS proses saat ini dan puncaknya (MB), dibaca dari `/proc/self/status`.
/// Mengembalikan `(0.0, 0.0)` bila tidak tersedia (non-Linux).
fn process_rss_mb() -> (f64, f64) {
    let Ok(text) = std::fs::read_to_string("/proc/self/status") else {
        return (0.0, 0.0);
    };
    let mut rss = 0.0;
    let mut peak = 0.0;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            peak = parse_kb(rest);
        }
    }
    (rss, peak)
}

fn parse_kb(rest: &str) -> f64 {
    rest.split_whitespace()
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .map(|kb| kb / 1024.0)
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wf(name: &str, trace: Vec<(u64, &str)>) -> WaveformSignal {
        WaveformSignal {
            name: name.into(),
            width: 1,
            trace: trace.into_iter().map(|(t, v)| (t, v.to_string())).collect(),
        }
    }

    #[test]
    fn comparison_without_baseline_is_empty() {
        let cur = vec![wf("a", vec![(0, "0"), (5, "1")])];
        let result = comparison(&[], &cur);
        assert!(result.signal_diffs.is_empty());
    }

    #[test]
    fn comparison_detects_changed_signal() {
        let prev = vec![wf("a", vec![(0, "0")]), wf("b", vec![(0, "1")])];
        let cur = vec![wf("a", vec![(0, "1")]), wf("b", vec![(0, "1")])];
        let result = comparison(&prev, &cur);
        assert_eq!(result.signal_diffs.len(), 2);
        assert_eq!(result.behavioral_change_count, 1);
        assert_eq!(result.unchanged_count, 1);
    }

    #[test]
    fn profiler_uses_real_counters() {
        let sim = SimInfo {
            signals: Vec::new(),
            cycles: 10,
            sim_time_ms: 12.5,
            waveform: Vec::new(),
            delta_cycles: 20_000,
            events_processed: 42,
            processes_evaluated: 7,
            nba_commits: 3,
            sensitive_triggers: 9,
            events_per_delta: 2.1,
            coverage: crate::state::CoverageInfo::default(),
            coverage_line_hits: HashMap::new(),
            assertions: Vec::new(),
            debug_events: Vec::new(),
        };
        let p = profiler(&sim);
        assert_eq!(p.total_runtime_ms, 12.5);
        assert_eq!(p.scheduler_metrics[0].event_count, 42);
        assert!(p.anomaly_flags.iter().any(|f| f.contains("delta cycles")));
    }
}
