//! Power analysis engine (SYNTHESIS.md, fase tambahan).
//!
//! Menghitung tiga komponen power dari netlist gate-level + Liberty library
//! + switching activity:
//!
//!   * Leakage power  = Σ cell.leakage_power × width
//!   * Internal power = Σ cell × (Σ input_pin.capacitance) × V² × f × activity
//!   * Switching power= Σ output_net.capacitance × V² × f × activity
//!
//! Kapasitas pin dalam pF (Liberty), Vdd dalam volt, frekuensi dalam Hz →
//! hasil dalam µW, dikonversi ke mW untuk report. Wire load default 1 fF
//! (0.001 pF) per net bila tidak diketahui.
//!
//! Aktivitas (transition per cycle) dihitung caller dari trace simulasi
//! (`mivon_api::simulate_signals_with_trace_quiet`), agar engine itu sendiri
//! tidak perlu bergantung pada mivon-api (hindari ketergantungan silang).

use std::collections::HashMap;

use mivon_netlist::Netlist;
use mivon_tech::liberty::LibertyLibrary;

/// Hasil analisis power (mW).
#[derive(Debug, Clone, PartialEq)]
pub struct PowerAnalysis {
    pub leakage_power_mw: f64,
    pub internal_power_mw: f64,
    pub switching_power_mw: f64,
    pub total_power_mw: f64,
}

impl PowerAnalysis {
    pub fn into_report(self) -> super::synth_interface::PowerReport {
        super::synth_interface::PowerReport {
            total_power: self.total_power_mw,
            internal_power: self.internal_power_mw,
            switching_power: self.switching_power_mw,
            leakage_power: self.leakage_power_mw,
        }
    }
}

/// Opsi analisis power.
pub struct PowerOptions {
    /// Supply voltage (volt). Default 1.0 V.
    pub vdd: f64,
    /// Periode clock (ns). Digunakan f = 1e9 / period. Default 10 ns (100 MHz).
    pub clock_period_ns: f64,
    /// Wire load default (pF) per net bila tidak diketahui. Default 0.001 pF.
    pub wire_load_pf: f64,
}

/// Aktivitas switching per net: transition count / jumlah sampling.
pub type ActivityMap = HashMap<String, f64>;

/// Hitung kapasitas output total (driver pin + wire load + semua input pin load).
fn output_load_pf(nl: &Netlist, lib: &LibertyLibrary, net_name: &str) -> f64 {
    let mut load = 0.0;
    for cell in &nl.cells {
        for pin in &cell.inputs {
            if nl.nets[pin.net].name.as_str() == net_name {
                if let Some(lc) = lib.cell(&cell.kind.cell_name()) {
                    if let Some(pin_lc) = lc.pin(&pin.pin) {
                        load += pin_lc.capacitance;
                    }
                }
            }
        }
    }
    load
}

/// Aktivitas output untuk net: activity dari driver cell output = activity input net
/// (asumsi propagasi 1:1 untuk gate non-inverting; inverter juga 1:1 transition).
/// Untuk input port, activity langsung dari activity map.
pub fn analyze_power(
    nl: &Netlist,
    lib: &LibertyLibrary,
    activity: &ActivityMap,
    opts: &PowerOptions,
) -> PowerAnalysis {
    let f = if opts.clock_period_ns > 0.0 {
        1e9 / opts.clock_period_ns
    } else {
        1e8
    }; // default 100 MHz
    let v2 = opts.vdd * opts.vdd;

    let mut leakage = 0.0;
    let mut internal = 0.0;
    let mut switching = 0.0;

    for cell in &nl.cells {
        let lc = match cell
            .lib_cell
            .as_deref()
            .and_then(|n| lib.cell(n))
            .or_else(|| lib.cell(&cell.kind.cell_name()))
        {
            Some(c) => c,
            None => continue, // cell tidak ada di library → skip
        };
        let width = cell.width.max(1) as f64;

        // Leakage: per cell × width.
        leakage += lc.leakage_power * width;

        // Internal: Σ input_pin.capacitance × V² × f × activity_input × width.
        let mut input_cap = 0.0;
        let mut input_act = 0.0;
        let mut n_inputs = 0usize;
        for pin in &cell.inputs {
            if let Some(pin_lc) = lc.pin(&pin.pin) {
                input_cap += pin_lc.capacitance;
                let act = activity
                    .get(nl.nets[pin.net].name.as_str())
                    .copied()
                    .unwrap_or(0.0);
                input_act += act;
                n_inputs += 1;
            }
        }
        if n_inputs > 0 {
            let avg_act = input_act / n_inputs as f64;
            internal += input_cap * v2 * f * avg_act * width;
        }

        // Switching: output load × V² × f × activity_output × width.
        for pin in &cell.outputs {
            let net_name = nl.nets[pin.net].name.as_str();
            let act = activity.get(net_name).copied().unwrap_or(0.0);
            let load = output_load_pf(nl, lib, net_name) + opts.wire_load_pf;
            switching += load * v2 * f * act * width;
        }
    }

    let leakage_mw = leakage / 1000.0; // µW → mW
    let internal_mw = internal / 1000.0;
    let switching_mw = switching / 1000.0;
    let total = leakage_mw + internal_mw + switching_mw;

    PowerAnalysis {
        leakage_power_mw: leakage_mw,
        internal_power_mw: internal_mw,
        switching_power_mw: switching_mw,
        total_power_mw: total,
    }
}

/// Hitung activity (transition per cycle) dari trace snapshots simulasi.
///
/// Format snapshot: `t<time>:name1=val1,name2=val2,...` (dari
/// `mivon_api::simulate_signals_with_trace_quiet`).
///
/// Nilai dibandingkan antar snapshot consecutive; jika berbeda → transition.
/// Activity = transition_count / (num_snapshots - 1).
pub fn activity_from_trace(trace: &[String]) -> ActivityMap {
    let mut prev: Option<HashMap<String, bool>> = None;
    let mut trans_count: HashMap<String, usize> = HashMap::new();
    let mut samples = 0usize;

    for line in trace {
        let Some((_t, rest)) = line.split_once(':') else {
            continue;
        };
        let mut cur: HashMap<String, bool> = HashMap::new();
        for part in rest.split(',') {
            let Some((name, val)) = part.split_once('=') else {
                continue;
            };
            let high = match val {
                "1" | "h" | "H" => true,
                "0" | "l" | "L" => false,
                _ => false, // x/z treated as low for switching activity
            };
            cur.insert(name.to_string(), high);
        }
        if let Some(p) = &prev {
            for (name, high) in &cur {
                if let Some(&prev_high) = p.get(name) {
                    if prev_high != *high {
                        *trans_count.entry(name.clone()).or_insert(0) += 1;
                    }
                }
            }
        }
        samples += 1;
        prev = Some(cur);
    }

    if samples <= 1 {
        return HashMap::new();
    }
    let cycles = (samples - 1) as f64;
    trans_count
        .into_iter()
        .map(|(n, c)| (n, c as f64 / cycles))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> LibertyLibrary {
        LibertyLibrary {
            name: "test".into(),
            delay_model: "table_lookup".into(),
            time_unit: "1ns".into(),
            cells: vec![
                mivon_tech::liberty::LibertyCell {
                    name: "INV_X1".into(),
                    area: 1.0,
                    leakage_power: 0.5,
                    footprint: None,
                    pins: vec![
                        mivon_tech::liberty::LibertyPin {
                            name: "a".into(),
                            direction: mivon_tech::liberty::PinDir::Input,
                            capacitance: 0.002,
                            function: Some("~A".into()),
                            timings: Vec::new(),
                        },
                        mivon_tech::liberty::LibertyPin {
                            name: "y".into(),
                            direction: mivon_tech::liberty::PinDir::Output,
                            capacitance: 0.0,
                            function: None,
                            timings: Vec::new(),
                        },
                    ],
                },
                mivon_tech::liberty::LibertyCell {
                    name: "NAND2_X1".into(),
                    area: 1.5,
                    leakage_power: 0.8,
                    footprint: None,
                    pins: vec![
                        mivon_tech::liberty::LibertyPin {
                            name: "a".into(),
                            direction: mivon_tech::liberty::PinDir::Input,
                            capacitance: 0.003,
                            function: Some("~(A & B)".into()),
                            timings: Vec::new(),
                        },
                        mivon_tech::liberty::LibertyPin {
                            name: "b".into(),
                            direction: mivon_tech::liberty::PinDir::Input,
                            capacitance: 0.003,
                            function: Some("~(A & B)".into()),
                            timings: Vec::new(),
                        },
                        mivon_tech::liberty::LibertyPin {
                            name: "y".into(),
                            direction: mivon_tech::liberty::PinDir::Output,
                            capacitance: 0.0,
                            function: None,
                            timings: Vec::new(),
                        },
                    ],
                },
            ],
        }
    }

    #[test]
    fn activity_from_trace_simple() {
        let trace = vec![
            "t0:a=0,b=1".into(),
            "t1:a=1,b=1".into(), // a transition
            "t2:a=1,b=0".into(), // b transition
        ];
        let act = activity_from_trace(&trace);
        assert!((act.get("a").copied().unwrap_or(0.0) - 0.5).abs() < 1e-9);
        assert!((act.get("b").copied().unwrap_or(0.0) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn analyze_power_leakage_only() {
        let lib = lib();
        let mut nl = Netlist::new(mivon_core::intern::Symbol::intern("top"));
        let _ = nl.add_port(
            mivon_core::intern::Symbol::intern("a"),
            mivon_netlist::PortDir::Input,
            1,
        );
        let _ = nl.add_port(
            mivon_core::intern::Symbol::intern("y"),
            mivon_netlist::PortDir::Output,
            1,
        );
        // INV_X1 instance.
        let inv_net = nl.add_net(mivon_core::intern::Symbol::intern("n1"), 1);
        let mut ci = mivon_netlist::CellInstance::new(
            mivon_core::intern::Symbol::intern("u1"),
            mivon_netlist::CellKind::Inv,
            1,
        );
        ci.inputs = vec![mivon_netlist::PinConn {
            net: inv_net,
            pin: "a".into(),
            bit: None,
        }];
        ci.outputs = vec![mivon_netlist::PinConn {
            net: nl.add_net(mivon_core::intern::Symbol::intern("y"), 1),
            pin: "y".into(),
            bit: None,
        }];
        ci.lib_cell = Some("INV_X1".into());
        nl.add_cell(ci);

        let act = HashMap::from([("n1".into(), 0.5)]);
        let opts = PowerOptions {
            vdd: 1.0,
            clock_period_ns: 10.0,
            wire_load_pf: 0.001,
        };
        let pa = analyze_power(&nl, &lib, &act, &opts);
        // Leakage = 0.5 µW = 0.0005 mW.
        assert!((pa.leakage_power_mw - 0.0005).abs() < 1e-9);
        assert!(pa.total_power_mw >= pa.leakage_power_mw);
    }
}
