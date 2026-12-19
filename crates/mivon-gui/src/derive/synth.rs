//! Derivasi data nyata untuk workspace SYNTHESIS (halaman 21–34).
//!
//! Menjalankan pipeline synthesis lengkap di atas `IrDesign`:
//! SYN check → SIR lowering → pass optimizer → netlist generik →
//! technology mapping (fpga-x7) → STA + estimasi area → FSM extraction.
//! Semua angka adalah hasil nyata backend; tidak ada data dummy.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use mivon_ir::IrDesign;
use mivon_netlist::cell::CellKind;
use mivon_netlist::Netlist;
use mivon_synth::fsm::FsmOutputKind;
use mivon_synth::subset::SynSeverity;

use crate::state::{
    BooleanRow, NetlistCellRow, NetlistNetRow, SynthAreaData, SynthCellTypeRow, SynthCriticalPath,
    SynthData, SynthEndpointRow, SynthFsmRow, SynthIssueRow, SynthOptRow, SynthTimingData,
};

/// Jalankan pipeline synthesis dan kumpulkan semua data terstruktur.
pub fn synth_data(ir: &IrDesign, project_root: Option<&Path>) -> SynthData {
    let mut data = SynthData::default();

    // ── 1. SYN check (sintesizability) ──
    let check = mivon_synth::synth_check(ir);
    data.check_score = check.overall_score();
    data.check_errors = check.error_count();
    data.check_warnings = check.warning_count();
    let mut issues: Vec<&mivon_synth::SynIssue> = check.issues.iter().collect();
    issues.sort_by(|a, b| {
        a.module
            .as_str()
            .cmp(b.module.as_str())
            .then_with(|| a.code.cmp(b.code))
            .then_with(|| a.message.cmp(&b.message))
    });
    data.issues = issues
        .iter()
        .map(|i| SynthIssueRow {
            code: i.code.to_string(),
            severity: i.severity.name().to_string(),
            module: i.module.as_str().to_string(),
            message: i.message.clone(),
        })
        .collect();
    let mut per_module: Vec<(String, usize, usize, f64)> = check
        .per_module
        .iter()
        .map(|(name, e, w, s)| (name.as_str().to_string(), *e, *w, *s))
        .collect();
    per_module.sort_by(|a, b| a.0.cmp(&b.0));
    data.per_module = per_module;

    // ── 2. SIR lowering + optimizer ──
    let lowered = mivon_sir::lower(ir);
    data.sir_nodes_before = lowered.module.nodes.len();
    data.skipped.extend(lowered.skipped.iter().cloned());
    let sir_module = lowered.module;
    let (sir_opt, opt_results) = match mivon_synth::SynthPipeline::with_preset("fpga") {
        Ok(mut pipeline) => match pipeline.run(sir_module.clone()) {
            Ok((module, results)) => (module, results),
            Err(error) => {
                data.skipped.push(format!("optimizer: {error}"));
                (sir_module, Vec::new())
            }
        },
        Err(error) => {
            data.skipped.push(format!("pipeline: {error}"));
            (sir_module, Vec::new())
        }
    };
    data.sir_nodes_after = sir_opt.nodes.len();
    data.opt_passes = opt_results
        .iter()
        .map(|r| SynthOptRow {
            name: r.name.to_string(),
            before: r.nodes_before,
            after: r.nodes_after,
            changed: r.changed,
        })
        .collect();

    // ── 3. Netlist generik (SIR → gate-level) ──
    let generic = mivon_netlist::lower_module(&sir_opt);
    data.generic_cells = generic.cells.len();
    data.generic_nets = generic.nets.len();
    let generic_levels = mivon_netlist::combinational_levels(&generic);
    data.boolean_rows = boolean_rows(&generic, &generic_levels);

    // ── 4. Technology mapping (fpga-x7 default) ──
    let arch = mivon_tech::arch_for("fpga").or_else(|| mivon_tech::arch_for("generic"));
    let nl: Netlist = match arch {
        Some(arch) => {
            let res = mivon_synth::tech_map(&sir_opt, arch.as_ref());
            data.lut_count = res.lut_count;
            data.carry4_count = res.carry4_count;
            data.ff_count = res.ff_count;
            data.skipped.extend(res.skipped);
            res.netlist
        }
        None => {
            data.skipped.push("tech_map: arsitektur tidak tersedia".to_string());
            generic.clone()
        }
    };

    // ── 5. Verifikasi DAG + level logika ──
    let dag = mivon_netlist::verify_dag(&nl);
    data.dag_ok = dag.ok;
    for c in &dag.cycles {
        data.dag_issues.push(format!("cycle: {c}"));
    }
    for d in &dag.double_drivers {
        data.dag_issues.push(format!("double driver: {d}"));
    }
    for f in &dag.floating {
        data.dag_issues.push(format!("floating: {f}"));
    }
    let levels = mivon_netlist::combinational_levels(&nl);
    data.max_depth = levels.iter().copied().max().unwrap_or(0);
    data.port_count = nl.ports.len();

    // ── 6. Timing (STA, EST) + Area (EST) ──
    let (constraint, constraint_name) = find_constraint(project_root);
    let timing_report = mivon_timing::analyze(
        &nl,
        &constraint,
        &mivon_timing::TimingOptions::default(),
    );
    let area_report = mivon_timing::estimate_area(&nl);
    data.timing_text = mivon_timing::render_timing_report(&timing_report, &constraint_name);
    data.area_text = mivon_timing::render_area_report(&area_report);

    let critical_names: HashSet<String> = timing_report
        .critical_paths
        .iter()
        .flat_map(|p| p.cells.iter().cloned())
        .collect();
    data.timing = Some(SynthTimingData {
        wns_ns: timing_report.wns_ns,
        tns_ns: timing_report.tns_ns,
        period_ns: timing_report.period_ns,
        max_fanout: timing_report.max_fanout,
        endpoints: timing_report
            .endpoints
            .iter()
            .map(|e| SynthEndpointRow {
                name: e.name.clone(),
                from: e.from.clone(),
                arrival_ns: e.arrival_ns,
                required_ns: e.required_ns,
                slack_ns: e.slack_ns,
                kind: e.kind.to_string(),
                false_path: e.false_path,
            })
            .collect(),
        critical_paths: timing_report
            .critical_paths
            .iter()
            .map(|p| SynthCriticalPath {
                from: p.from.clone(),
                to: p.to.clone(),
                delay_ns: p.delay_ns,
                cells: p.cells.clone(),
            })
            .collect(),
        constraint_name: constraint_name.clone(),
    });
    let seq_units = 0.5 * area_report.ff as f64;
    data.area = Some(SynthAreaData {
        lut: area_report.lut,
        carry4: area_report.carry4,
        ff: area_report.ff,
        buf: area_report.buf,
        other: area_report.other,
        area_units: area_report.area_units,
        logic_units: (area_report.area_units - seq_units).max(0.0),
        seq_units,
    });

    // ── 7. Baris netlist (sel + net) ──
    data.netlist_cells = nl
        .cells
        .iter()
        .enumerate()
        .map(|(idx, c)| {
            let fanout = c
                .outputs
                .first()
                .map(|o| nl.nets[o.net].loads.len())
                .unwrap_or(0);
            NetlistCellRow {
                name: c.name.as_str().to_string(),
                kind: c.kind.cell_name(),
                width: c.width,
                inputs: c.inputs.iter().map(|p| pin_label(&nl, p)).collect(),
                outputs: c.outputs.iter().map(|p| pin_label(&nl, p)).collect(),
                fan_in: c.inputs.len(),
                fan_out: c.outputs.iter().map(|p| nl.nets[p.net].loads.len()).sum(),
                depth: levels.get(idx).copied().unwrap_or(0),
                delay_ns: cell_delay_ns(&c.kind, c.width, fanout),
                on_critical: critical_names.contains(c.name.as_str()),
            }
        })
        .collect();
    data.netlist_nets = nl
        .nets
        .iter()
        .map(|n| NetlistNetRow {
            name: n.name.as_str().to_string(),
            width: n.width,
            driver: match &n.driver {
                Some(d) => nl.cells[d.cell].name.as_str().to_string(),
                None if n.const_value.is_some() => "const".to_string(),
                None => "port".to_string(),
            },
            loads: n.loads.len(),
            const_value: n.const_value,
            is_clock: n.is_clock,
            is_reset: n.is_reset,
            is_io: n.is_io,
        })
        .collect();

    // ── 8. Ringkasan tipe sel hasil mapping ──
    let mut by_type: BTreeMap<String, (usize, f64, f64, bool)> = BTreeMap::new();
    for c in &nl.cells {
        let name = c.kind.cell_name();
        let entry = by_type.entry(name).or_insert((
            0,
            cell_area_units(&c.kind, c.width),
            0.0,
            c.kind.is_sequential(),
        ));
        entry.0 += 1;
        entry.1 += cell_area_units(&c.kind, c.width);
        entry.2 = entry.2.max(cell_delay_ns(&c.kind, c.width, 0));
    }
    data.tech_cells = by_type
        .into_iter()
        .map(|(name, (count, area, delay, sequential))| SynthCellTypeRow {
            name,
            count,
            area_units: area,
            delay_ns: delay,
            sequential,
        })
        .collect();

    // ── 9. FSM extraction ──
    data.fsms = mivon_synth::fsm::extract_fsms(ir)
        .into_iter()
        .map(|f| SynthFsmRow {
            process_name: f.process_name,
            state_signal: f.state_signal,
            state_width: f.state_width,
            states: f.states,
            transitions: f
                .transitions
                .iter()
                .map(|t| {
                    (
                        t.from
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| "default".to_string()),
                        t.to,
                    )
                })
                .collect(),
            outputs: f
                .outputs
                .iter()
                .map(|o| {
                    (
                        o.signal.clone(),
                        match o.kind {
                            FsmOutputKind::Mealy => "Mealy".to_string(),
                            FsmOutputKind::Moore => "Moore".to_string(),
                        },
                    )
                })
                .collect(),
        })
        .collect();

    data
}

fn pin_label(nl: &Netlist, pin: &mivon_netlist::PinConn) -> String {
    let name = nl.nets[pin.net].name.as_str();
    match pin.bit {
        Some(bit) => format!("{}[{}]", name, bit),
        None => name.to_string(),
    }
}

/// Delay sel (ns) — model deterministik yang sama dengan `mivon-timing`.
pub fn cell_delay_ns(kind: &CellKind, width: usize, fanout: usize) -> f64 {
    // FF = startpoint (clk→q), bukan transisi kombinasional — delay 0.
    if kind.is_sequential() {
        return 0.0;
    }
    let base = match kind {
        CellKind::Lut { .. } => 0.30,
        CellKind::Carry4 => 0.05 * width.max(1) as f64,
        CellKind::Mux => 0.12,
        CellKind::Add
        | CellKind::Sub
        | CellKind::Mul
        | CellKind::Div
        | CellKind::Mod
        | CellKind::Shl
        | CellKind::Shr
        | CellKind::Sar => 0.20 * (width.max(1) as f64 / 4.0).ceil(),
        _ => 0.10,
    };
    base + 0.05 * fanout as f64
}

/// Unit area per sel — model yang sama dengan `mivon-timing::estimate_area`.
pub fn cell_area_units(kind: &CellKind, width: usize) -> f64 {
    match kind {
        CellKind::Lut { .. } => 1.0,
        CellKind::Carry4 => 2.0 * width.max(1).div_ceil(4) as f64,
        CellKind::Dff
        | CellKind::DffE
        | CellKind::DffR { .. }
        | CellKind::DffRE { .. } => 0.5 * width.max(1) as f64,
        CellKind::Buffer => 0.10,
        _ => 0.25,
    }
}

/// Baris Boolean: satu baris per sel kombinasional netlist generik.
fn boolean_rows(nl: &Netlist, levels: &[usize]) -> Vec<BooleanRow> {
    let mut out = Vec::new();
    for (idx, c) in nl.cells.iter().enumerate() {
        if c.kind.is_sequential() {
            continue;
        }
        let inputs: Vec<String> = c
            .inputs
            .iter()
            .map(|p| pin_label(nl, p))
            .collect();
        let net = c
            .outputs
            .first()
            .map(|p| nl.nets[p.net].name.as_str().to_string())
            .unwrap_or_else(|| c.name.as_str().to_string());
        let expr = expr_for(&c.kind, &inputs);
        out.push(BooleanRow {
            net,
            literals: literal_count(&expr),
            expr,
            depth: levels.get(idx).copied().unwrap_or(0),
        });
        if out.len() >= 400 {
            break;
        }
    }
    out
}

/// Format ekspresi Boolean dari jenis sel generik + nama input.
pub fn expr_for(kind: &CellKind, ins: &[String]) -> String {
    let a = ins.first().cloned().unwrap_or_default();
    let b = ins.get(1).cloned().unwrap_or_default();
    let c = ins.get(2).cloned().unwrap_or_default();
    match kind {
        CellKind::And | CellKind::And2 => format!("({} & {})", a, b),
        CellKind::Or | CellKind::Or2 => format!("({} | {})", a, b),
        CellKind::Xor | CellKind::Xor2 => format!("({} ^ {})", a, b),
        CellKind::Not | CellKind::Inv => format!("~{}", a),
        CellKind::Nand2 => format!("~({} & {})", a, b),
        CellKind::Nor2 => format!("~({} | {})", a, b),
        CellKind::Mux | CellKind::Mux2 => format!("({} ? {} : {})", a, b, c),
        CellKind::Buffer => a,
        CellKind::Add => format!("({} + {})", a, b),
        CellKind::Sub => format!("({} - {})", a, b),
        CellKind::Mul => format!("({} * {})", a, b),
        CellKind::Div => format!("({} / {})", a, b),
        CellKind::Mod => format!("({} % {})", a, b),
        CellKind::Shl => format!("({} << {})", a, b),
        CellKind::Shr => format!("({} >> {})", a, b),
        CellKind::Sar => format!("({} >>> {})", a, b),
        CellKind::Eq => format!("({} == {})", a, b),
        CellKind::Ne => format!("({} != {})", a, b),
        CellKind::Lt => format!("({} < {})", a, b),
        CellKind::Le => format!("({} <= {})", a, b),
        CellKind::Gt => format!("({} > {})", a, b),
        CellKind::Ge => format!("({} >= {})", a, b),
        CellKind::ReduceAnd => format!("&{}", a),
        CellKind::ReduceOr => format!("|{}", a),
        CellKind::ReduceXor => format!("^{}", a),
        CellKind::Concat => format!("{{{}}}", ins.join(", ")),
        CellKind::Slice { msb, lsb } => format!("{}[{}:{}]", a, msb, lsb),
        CellKind::TriState => format!("{} ? {} : 'z", a, b),
        CellKind::Lut { init } => format!("LUT6(0x{:x})({})", init, ins.join(", ")),
        other => format!("{}({})", other.cell_name(), ins.join(", ")),
    }
}

/// Hitung jumlah literal (identifier/nilai) dalam ekspresi Boolean.
pub fn literal_count(expr: &str) -> usize {
    let bytes = expr.as_bytes();
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' {
            let start = i;
            while i < bytes.len() {
                let c = bytes[i];
                if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' {
                    i += 1;
                } else {
                    break;
                }
            }
            let tok = &expr[start..i];
            let all_digits = tok.chars().all(|c| c.is_ascii_digit());
            if !all_digits {
                count += 1;
            }
        } else {
            i += 1;
        }
    }
    count
}

/// Cari file constraint `.mcs` di project (bounded depth), lalu parse.
/// Bila tidak ada / gagal parse → constraint default 10 ns.
fn find_constraint(project_root: Option<&Path>) -> (mivon_timing::Constraint, String) {
    if let Some(root) = project_root {
        if let Some(path) = find_mcs(root, 0, 4) {
            if let Ok(constraint) = mivon_timing::load_constraints(&path) {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "constraint.mcs".to_string());
                return (constraint, name);
            }
        }
    }
    (
        mivon_timing::Constraint::default(),
        "default (10ns)".to_string(),
    )
}

fn find_mcs(dir: &Path, depth: usize, max_depth: usize) -> Option<PathBuf> {
    if depth > max_depth {
        return None;
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in &entries {
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("mcs"))
                .unwrap_or(false)
        {
            return Some(path.clone());
        }
    }
    for path in &entries {
        if path.is_dir() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if matches!(name.as_str(), "target" | ".git" | "node_modules") {
                continue;
            }
            if let Some(found) = find_mcs(path, depth + 1, max_depth) {
                return Some(found);
            }
        }
    }
    None
}

/// Ringkasan per-module untuk halaman Reports (dari `SynthData`).
pub fn issue_severity_label(severity: &str) -> &'static str {
    if severity == SynSeverity::Error.name() {
        "ERR"
    } else {
        "WARN"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_count_identifiers_only() {
        assert_eq!(literal_count("(a & b) | c"), 3);
        assert_eq!(literal_count("~(a & b)"), 2);
        assert_eq!(literal_count("(x ? 1 : 0)"), 1);
        assert_eq!(literal_count("a[3:0]"), 1);
    }

    #[test]
    fn expr_for_basic_ops() {
        let ins = vec!["a".to_string(), "b".to_string(), "s".to_string()];
        assert_eq!(expr_for(&CellKind::And, &ins), "(a & b)");
        assert_eq!(expr_for(&CellKind::Not, &ins), "~a");
        assert_eq!(expr_for(&CellKind::Mux, &ins), "(a ? b : s)");
    }

    #[test]
    fn area_and_delay_models_match_timing() {
        assert!((cell_area_units(&CellKind::Lut { init: 0 }, 1) - 1.0).abs() < 1e-9);
        assert!((cell_area_units(&CellKind::Carry4, 4) - 2.0).abs() < 1e-9);
        assert!((cell_area_units(&CellKind::Carry4, 8) - 4.0).abs() < 1e-9);
        assert!((cell_area_units(&CellKind::Dff, 1) - 0.5).abs() < 1e-9);
        assert!((cell_delay_ns(&CellKind::Lut { init: 0 }, 1, 2) - 0.40).abs() < 1e-9);
        assert!((cell_delay_ns(&CellKind::Dff, 1, 3) - 0.0).abs() < 1e-9);
    }
}
