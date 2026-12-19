//! `synth` (alias `msynth`) — Mivon Synthesis (SYNTHESIS.md §15).
//!
//! RTL → SIR → netlist gate-level:
//! - `--check-only`: analisis sintesizability (SYN-1..9) tanpa netlist.
//! - `--dump-sir`: dump SIR node-based (fase RTL→SIR, `mivon-sir`).
//! - default: SYN check + inferensi netlist pra-map + emit `.mvnet` + report
//!   utilisasi (estimasi S1).

use std::path::PathBuf;

use crate::{kv, section};
use mivon_core::error::SimError;
use mivon_elaboration::elaborator::ElaborateMode;
use mivon_formal::sec::{
    check_equivalence, design_from_module, SecDesign, SecExpr, SecOutcome,
};
use mivon_netlist::{CellInstance, CellKind, Netlist, PortDir};
use mivon_synth::prelude::*;
use mivon_synth::DeviceKind;
use mivon_tech;
use std::collections::HashMap;

/// Opsi `synth`.
pub struct SynthArgs<'a> {
    pub targets: &'a [String],
    pub incdirs: &'a [String],
    pub defines: &'a [String],
    pub top: Option<&'a str>,
    /// Output prefix (default: nama top). Menghasilkan `<prefix>.mvnet` dst.
    pub output: Option<String>,
    /// Hanya SYN subset check.
    pub check_only: bool,
    /// Device target: "fpga-x7" (default) atau "generic".
    pub device: String,
    /// Preset pipeline: generic | fpga | asic | custom.
    pub preset: String,
    /// File library Liberty `.lib` (wajib untuk --preset asic).
    pub lib: Option<String>,
    /// Emisi `.mvnet`.
    pub emit_mvnet: bool,
    /// Dump SIR (node-based) ke stdout.
    pub dump_sir: bool,
    /// Dump SIR setelah pass optimizer.
    pub dump_sir_opt: bool,
    /// Dump netlist generik (Verilog + .mvnet) ke stdout.
    pub dump_netlist: bool,
    /// Emisi netlist ke file: <prefix>.netlist.v + .json + .mvnet.
    pub emit_netlist: bool,
    /// Tech mapping (phase 4): LUT cut + AIG dekomposisi + carry chain →
    /// <prefix>.tech.v/.json/.mvnet + report LUT/CARRY4/FF.
    pub tech_map: bool,
    /// Tulis report utilisasi ke file (opsional; tanpa ini ke stdout).
    pub report_util: Option<String>,
    /// File constraint `.mcs` (phase 5) — dipakai `--timing`.
    pub constraint: Option<String>,
    /// Static timing + area analysis (phase 5): WNS/TNS/critical path + area
    /// → <prefix>.timing.rpt / <prefix>.area.rpt.
    pub timing: bool,
    /// Laporan FSM extraction (COMP-11 tahap 2): deteksi state register +
    /// transisi dari proses Sequential.
    pub fsm_report: bool,
    /// Equivalence check RTL ↔ netlist hasil synthesis via Z3 (COMP-16 tahap 1,
    /// kombinational). Hanya untuk desain kombinational (tanpa register).
    pub equiv: bool,
    pub quiet: bool,
}

// ────────────────────────────────────────────────────────────────
// Netlist → SecDesign (equivalence check RTL ↔ netlist, COMP-16 tahap 1)
// ────────────────────────────────────────────────────────────────

/// Bangun [`SecDesign`] dari netlist gate-level.
///
/// Hanya sel kombinational didukung: Buffer, Inv, Nand2, Nor2, And2, Or2,
/// Xor2, Mux2 (ASIC, phase 7) dan Not, And, Or, Xor, Mux (generik, phase 3).
/// Register (Dff/DffR/DffE/DffRE) dan Concat output multi-bit ditolak karena
/// `SecExpr` tidak punka varian Concat dan equivalence sequential belum ada.
fn netlist_to_sec_design(nl: &Netlist) -> Result<SecDesign, String> {
    let mut cache: HashMap<usize, SecExpr> = HashMap::new();
    let mut inputs = Vec::new();
    let mut outputs = Vec::new();

    for p in &nl.ports {
        let (net_id, _net) = nl
            .nets
            .iter()
            .enumerate()
            .find(|(_, n)| n.name == p.name)
            .ok_or_else(|| format!("port {} tidak ada dalam netlist", p.name.as_str()))?;
        match p.dir {
            PortDir::Input => {
                inputs.push((p.name.as_str().to_string(), p.width as u32));
            }
            PortDir::Output => {
                let expr = sec_expr_for_net(nl, net_id, &mut cache)?;
                outputs.push((p.name.as_str().to_string(), p.width as u32, expr));
            }
            PortDir::Inout => {
                return Err(format!(
                    "port {} adalah inout — SEC tri-state belum didukung",
                    p.name.as_str()
                ));
            }
        }
    }

    Ok(SecDesign { inputs, outputs })
}

/// Ekspresi SecExpr yang menggerakkan net `net_id` (memoisasi di `cache`).
fn sec_expr_for_net(
    nl: &Netlist,
    net_id: usize,
    cache: &mut HashMap<usize, SecExpr>,
) -> Result<SecExpr, String> {
    if let Some(e) = cache.get(&net_id) {
        return Ok(e.clone());
    }
    let net = &nl.nets[net_id];

    if let Some(v) = net.const_value {
        let e = SecExpr::Const(v, net.width as u32);
        cache.insert(net_id, e.clone());
        return Ok(e);
    }

    if nl.ports
        .iter()
        .any(|p| p.name == net.name && matches!(p.dir, PortDir::Input))
    {
        let e = SecExpr::Input(net.name.as_str().to_string());
        cache.insert(net_id, e.clone());
        return Ok(e);
    }

    let driver = net
        .driver
        .as_ref()
        .ok_or_else(|| format!("net {} tidak punya driver sel", net.name.as_str()))?;
    let cell = &nl.cells[driver.cell];
    for pin in &cell.inputs {
        if pin.bit.is_some() {
            return Err(format!(
                "sel {} memakai bit-select pin {} — SEC tidak mendukung seleksi bit",
                cell.name.as_str(),
                pin.pin
            ));
        }
    }

    let e = match cell.kind {
        CellKind::Buffer => {
            let in_net = cell.inputs.first().ok_or("Buffer tanpa input")?.net;
            sec_expr_for_net(nl, in_net, cache)?
        }
        CellKind::Inv => {
            let in_net = cell.inputs.first().ok_or("Inv tanpa input")?.net;
            SecExpr::Not(Box::new(sec_expr_for_net(nl, in_net, cache)?))
        }
        CellKind::And2 => binop2(nl, cell, cache, |l, r| {
            SecExpr::And(Box::new(l), Box::new(r))
        })?,
        CellKind::Or2 => binop2(nl, cell, cache, |l, r| {
            SecExpr::Or(Box::new(l), Box::new(r))
        })?,
        CellKind::Xor2 => binop2(nl, cell, cache, |l, r| {
            SecExpr::Xor(Box::new(l), Box::new(r))
        })?,
        CellKind::Nand2 => {
            let inner = binop2(nl, cell, cache, |l, r| SecExpr::And(Box::new(l), Box::new(r)))?;
            SecExpr::Not(Box::new(inner))
        }
        CellKind::Nor2 => {
            let inner = binop2(nl, cell, cache, |l, r| SecExpr::Or(Box::new(l), Box::new(r)))?;
            SecExpr::Not(Box::new(inner))
        }
        CellKind::Mux2 => {
            let mut pins = cell.inputs.iter();
            let s = pins.next().ok_or("Mux2 tanpa sel")?.net;
            let t = pins.next().ok_or("Mux2 tanpa input then")?.net;
            let f = pins.next().ok_or("Mux2 tanpa input else")?.net;
            SecExpr::Mux(
                Box::new(sec_expr_for_net(nl, s, cache)?),
                Box::new(sec_expr_for_net(nl, t, cache)?),
                Box::new(sec_expr_for_net(nl, f, cache)?),
            )
        }
        // Generic (phase 3) cell kinds.
        CellKind::Not => {
            let in_net = cell.inputs.first().ok_or("Not tanpa input")?.net;
            SecExpr::Not(Box::new(sec_expr_for_net(nl, in_net, cache)?))
        }
        CellKind::And => binop2(nl, cell, cache, |l, r| SecExpr::And(Box::new(l), Box::new(r)))?,
        CellKind::Or => binop2(nl, cell, cache, |l, r| SecExpr::Or(Box::new(l), Box::new(r)))?,
        CellKind::Xor => binop2(nl, cell, cache, |l, r| SecExpr::Xor(Box::new(l), Box::new(r)))?,
        CellKind::Mux => {
            let mut pins = cell.inputs.iter();
            let s = pins.next().ok_or("Mux tanpa sel")?.net;
            let t = pins.next().ok_or("Mux tanpa input then")?.net;
            let f = pins.next().ok_or("Mux tanpa input else")?.net;
            SecExpr::Mux(
                Box::new(sec_expr_for_net(nl, s, cache)?),
                Box::new(sec_expr_for_net(nl, t, cache)?),
                Box::new(sec_expr_for_net(nl, f, cache)?),
            )
        }
        CellKind::Concat => {
            return Err(format!(
                "sel {} (Concat) menggerakkan output multi-bit — SEC Concat belum didukung; gunakan output 1-bit atau matikan --equiv",
                cell.name.as_str()
            ));
        }
        CellKind::Dff | CellKind::DffE | CellKind::DffR { .. } | CellKind::DffRE { .. } => {
            return Err(format!(
                "sel {} adalah register — equivalence check sequential belum didukung (COMP-16 tahap 2). Gunakan desain kombinational atau matikan --equiv.",
                cell.name.as_str()
            ));
        }
        _ => {
            return Err(format!(
                "sel {} ({}) tidak didukung untuk equivalence check",
                cell.name.as_str(),
                cell.kind.cell_name()
            ));
        }
    };
    cache.insert(net_id, e.clone());
    Ok(e)
}

/// Bangun SecExpr biner dari dua input sel.
fn binop2<F>(
    nl: &Netlist,
    cell: &CellInstance,
    cache: &mut HashMap<usize, SecExpr>,
    op: F,
) -> Result<SecExpr, String>
where
    F: FnOnce(SecExpr, SecExpr) -> SecExpr,
{
    let mut pins = cell.inputs.iter();
    let a = pins.next().ok_or("sel tanpa input a")?.net;
    let b = pins.next().ok_or("sel tanpa input b")?.net;
    Ok(op(
        sec_expr_for_net(nl, a, cache)?,
        sec_expr_for_net(nl, b, cache)?,
    ))
}

/// Jalankan `synth`.
pub fn run(args: &SynthArgs) -> Result<(), SimError> {
    let (session, _design, ir) = crate::open_elaborated(
        args.targets,
        args.incdirs,
        args.defines,
        args.top,
        ElaborateMode::AnalysisRecovery,
    )?;
    let top_name = ir.top.name.as_str().to_string();

    // ── Device ──
    let device = match args.device.as_str() {
        "fpga-x7" => DeviceKind::FpgaX7,
        "generic" => DeviceKind::Generic,
        "asic" => DeviceKind::Generic,
        other => {
            return Err(SimError::with_diag(
                mivon_core::diagnostics::DiagCode::InvalidSyntax,
                format!(
                    "device '{}' tidak dikenal — pakai 'fpga-x7' (default), 'generic' atau 'asic' (ASIC mapping menyusul S4)",
                    other
                ),
            ));
        }
    };

    // ── SYN check ──
    let check = synth_check(&ir);
    let syn_report = render_syn_report(&check);
    if !args.quiet {
        print!("{}", syn_report);
    }

    // ── FSM extraction report (COMP-11 tahap 2) ──
    if args.fsm_report {
        let fsms = mivon_synth::fsm::extract_fsms(&ir);
        let report = mivon_synth::fsm::render_fsm_report(&fsms);
        if !args.quiet {
            print!("{}", report);
        }
    }

    // ── SIR: lowering + optimizer (Phase 2, SYNTHESIS.md §4/§6) ──
    let need_sir = !args.check_only
        || args.dump_sir
        || args.dump_sir_opt
        || args.dump_netlist
        || args.emit_netlist
        || args.tech_map;
    if need_sir {
        let sir = mivon_sir::lower(&ir);
        if args.dump_sir && !args.quiet {
            section("SIR (sebelum optimasi)");
            print!("{}", mivon_sir::render_sir(&sir.module));
            if !sir.skipped.is_empty() {
                println!(
                    "  [skipped {} konstruk yang belum didukung SIR fase 1]",
                    sir.skipped.len()
                );
                for s in &sir.skipped {
                    println!("    - {s}");
                }
            }
            println!();
        }
        // Pass manager + preset.
        let mut pipeline = mivon_synth::SynthPipeline::with_preset(&args.preset)?;
        let (sir_opt, results) = pipeline.run(sir.module)?;
        if args.dump_sir_opt && !args.quiet {
            section("SIR (setelah optimasi)");
            print!("{}", mivon_sir::render_sir(&sir_opt));
            println!();
        }
        section(&format!("Optimization (preset: {})", args.preset));
        for r in &results {
            kv(
                r.name,
                format!(
                    "{} → {} node ({} rewrite)",
                    r.nodes_before, r.nodes_after, r.changed
                ),
            );
        }

        // ── Netlist: SIR → generic netlist (Phase 3, SYNTHESIS.md §11/§13) ──
        if args.dump_netlist || args.emit_netlist {
            let nl = mivon_netlist::lower_module(&sir_opt);
            section("Netlist (generic, SIR → gate-level)");
            print!("{}", mivon_netlist::emit_summary(&nl));
            let check = mivon_netlist::verify_dag(&nl);
            if !check.ok {
                if !check.double_drivers.is_empty() {
                    println!("  ⚠ double driver: {}", check.double_drivers.join(", "));
                }
                if !check.floating.is_empty() {
                    println!("  ⚠ floating net: {}", check.floating.join(", "));
                }
            }
            if args.dump_netlist && !args.quiet {
                section("netlist.v");
                print!("{}", mivon_netlist::emit_verilog(&nl));
                section(".mvnet");
                print!("{}", mivon_netlist::emit_mvnet(&nl));
            }
            if args.emit_netlist {
                let prefix = args.output.clone().unwrap_or_else(|| top_name.clone());
                let v = mivon_netlist::emit_verilog(&nl);
                let json = mivon_netlist::emit_json(&nl);
                let mvnet = mivon_netlist::emit_mvnet(&nl);
                for (suffix, content) in [
                    ("netlist.v", v),
                    ("netlist.json", json),
                    ("netlist.mvnet", mvnet),
                ] {
                    let path = PathBuf::from(format!("{}.{}", prefix, suffix));
                    std::fs::write(&path, content).map_err(|e| {
                        SimError::with_diag(
                            mivon_core::diagnostics::DiagCode::IoError,
                            format!("{}: {}", path.display(), e),
                        )
                    })?;
                    if !args.quiet {
                        println!("  netlist → {}", path.display());
                    }
                }
            }
        }

        // ── Tech mapping (Phase 4, SYNTHESIS.md §5/§12) ──
        // LUT cut (≤K input, init nyata) + AIG dekomposisi (>K input) +
        // carry chain (CARRY4) + FF per-bit. Emisi <prefix>.tech.v/.json/.mvnet
        // + report LUT/CARRY4/FF. `--device` memilih arsitektur (generic/fpga-x7).
        let mut tech_netlist: Option<mivon_netlist::Netlist> = None;
        if args.tech_map {
            if args.preset == "asic" {
                // ── ASIC cell library mapping (phase 7) ──
                // Boolean BitFn → sel library Liberty (NAND2/NOR2/INV universal
                // set + DFF). --lib wajib.
                let lib_path = args.lib.as_deref().ok_or_else(|| {
                    SimError::with_diag(
                        mivon_core::diagnostics::DiagCode::InvalidSyntax,
                        "--lib <liberty.lib> wajib untuk --preset asic".to_string(),
                    )
                })?;
                let lib_text = std::fs::read_to_string(lib_path).map_err(|e| {
                    SimError::with_diag(
                        mivon_core::diagnostics::DiagCode::IoError,
                        format!("{lib_path}: {e}"),
                    )
                })?;
                let lib = mivon_tech::liberty::parse_liberty(&lib_text).map_err(|e| {
                    SimError::with_diag(
                        mivon_core::diagnostics::DiagCode::InvalidSyntax,
                        format!("parse {lib_path}: {e}"),
                    )
                })?;
                let cells = mivon_synth::AsicCells::pick(&lib);
                let res = mivon_synth::tech_map_with_library(&sir_opt, cells);
                section(&format!("Tech Mapping (phase 7 — asic, library {})", lib.name));
                kv("cells", res.cells.len().to_string());
                kv("nets", res.nets.len().to_string());
                let dag = mivon_netlist::verify_dag(&res);
                kv("DAG", if dag.ok { "ok" } else { "violation!" });
                let prefix = args.output.clone().unwrap_or_else(|| top_name.clone());
                for (suffix, content) in [
                    ("tech.v", mivon_netlist::emit_verilog(&res)),
                    ("tech.json", mivon_netlist::emit_json(&res)),
                    ("tech.mvnet", mivon_netlist::emit_mvnet(&res)),
                ] {
                    let path = PathBuf::from(format!("{}.{}", prefix, suffix));
                    std::fs::write(&path, content).map_err(|e| {
                        SimError::with_diag(
                            mivon_core::diagnostics::DiagCode::IoError,
                            format!("{}: {}", path.display(), e),
                        )
                    })?;
                    if !args.quiet {
                        println!("  tech netlist → {}", path.display());
                    }
                }
                tech_netlist = Some(res);
            } else {
                // ── Generic/FPGA tech mapping (phase 4) ──
                let arch = mivon_tech::arch_for(match args.device.as_str() {
                    "fpga-x7" => "fpga",
                    other => other,
                })
                .expect("device punya back-end (generic/fpga/asic)");
                let res = mivon_synth::tech_map(&sir_opt, arch.as_ref());
                section(&format!("Tech Mapping (phase 4 — {})", arch.name()));
                for s in &res.skipped {
                    println!("  [skipped] {s}");
                }
                kv("LUT", res.lut_count.to_string());
                kv("CARRY4", res.carry4_count.to_string());
                kv("FF", res.ff_count.to_string());
                let dag = mivon_netlist::verify_dag(&res.netlist);
                kv("DAG", if dag.ok { "ok" } else { "violation!" });
                let prefix = args.output.clone().unwrap_or_else(|| top_name.clone());
                for (suffix, content) in [
                    ("tech.v", mivon_netlist::emit_verilog(&res.netlist)),
                    ("tech.json", mivon_netlist::emit_json(&res.netlist)),
                    ("tech.mvnet", mivon_netlist::emit_mvnet(&res.netlist)),
                ] {
                    let path = PathBuf::from(format!("{}.{}", prefix, suffix));
                    std::fs::write(&path, content).map_err(|e| {
                        SimError::with_diag(
                            mivon_core::diagnostics::DiagCode::IoError,
                            format!("{}: {}", path.display(), e),
                        )
                    })?;
                    if !args.quiet {
                        println!("  tech netlist → {}", path.display());
                    }
                }
                tech_netlist = Some(res.netlist);
            }
        }

        // ── Equivalence check RTL ↔ netlist (COMP-16 tahap 1, kombinational) ──
        // Hanya aktif bila --tech-map juga diberikan (netlist tech-mapped
        // adalah yang divisetara-kan dengan RTL).
        if args.equiv && args.tech_map {
            let rtl_sec = design_from_module(&ir.top).map_err(|e| {
                SimError::with_diag(
                    mivon_core::diagnostics::DiagCode::InvalidSyntax,
                    format!("RTL extract: {e}"),
                )
            })?;
            let net_sec = netlist_to_sec_design(
                tech_netlist.as_ref().expect("tech_netlist diset oleh --tech-map"),
            )
            .map_err(|e| {
                SimError::with_diag(
                    mivon_core::diagnostics::DiagCode::InvalidSyntax,
                    format!("netlist extract: {e}"),
                )
            })?;
            match check_equivalence(&rtl_sec, &net_sec) {
                SecOutcome::Equivalent => {
                    if !args.quiet {
                        println!("✅ equivalence OK — RTL dan netlist ekuivalen (Z3)");
                    }
                }
                SecOutcome::NotEquivalent {
                    output,
                    counterexample,
                } => {
                    let ce: String = counterexample
                        .iter()
                        .map(|(n, v)| format!("{}={:#x}", n, v))
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(SimError::with_diag(
                        mivon_core::diagnostics::DiagCode::InvalidSyntax,
                        format!(
                            "equivalence FAILED — output '{output}' berbeda, counterexample: {ce}"
                        ),
                    ));
                }
                SecOutcome::Unsupported(reason) => {
                    return Err(SimError::with_diag(
                        mivon_core::diagnostics::DiagCode::InvalidSyntax,
                        format!("equivalence tidak didukung: {reason}"),
                    ));
                }
            }
        }

        // ── Timing & Area (Phase 5, SYNTHESIS.md §15-17) ──
        // STA atas netlist: arrival/required/slack → WNS/TNS + critical path
        // + estimasi area. Netlist: tech (bila `--tech-map`) else generic.
        // Constraint `.mcs` opsional (default: period 10ns, delay 0).
        if args.timing {
            let nl = match &tech_netlist {
                Some(n) => n,
                None => {
                    let g = mivon_netlist::lower_module(&sir_opt);
                    tech_netlist.insert(g)
                }
            };
            let (constraint, cname) = match &args.constraint {
                Some(p) => {
                    let path = PathBuf::from(p);
                    let c = mivon_timing::load_constraints(&path).map_err(|e| {
                        SimError::with_diag(
                            mivon_core::diagnostics::DiagCode::IoError,
                            format!("{}: {}", path.display(), e),
                        )
                    })?;
                    (c, p.clone())
                }
                None => (
                    mivon_timing::Constraint::default(),
                    "default (10ns)".to_string(),
                ),
            };
            let rep =
                mivon_timing::analyze(nl, &constraint, &mivon_timing::TimingOptions::default());
            let area = mivon_timing::estimate_area(nl);
            let timing_rpt = mivon_timing::render_timing_report(&rep, &cname);
            let area_rpt = mivon_timing::render_area_report(&area);
            section("Timing (phase 5 — STA)");
            print!("{}", timing_rpt);
            section("Area (phase 5 — estimate)");
            print!("{}", area_rpt);
            let prefix = args.output.clone().unwrap_or_else(|| top_name.clone());
            for (suffix, content) in [("timing.rpt", timing_rpt), ("area.rpt", area_rpt)] {
                let path = PathBuf::from(format!("{}.{}", prefix, suffix));
                std::fs::write(&path, content).map_err(|e| {
                    SimError::with_diag(
                        mivon_core::diagnostics::DiagCode::IoError,
                        format!("{}: {}", path.display(), e),
                    )
                })?;
                if !args.quiet {
                    println!("  report → {}", path.display());
                }
            }
        }
    }

    if args.check_only {
        // `--check-only`: berhenti di sini; exit non-zero bila ada SYN error.
        if check.error_count() > 0 {
            let first = mivon_synth::report::first_error(&check).unwrap_or_default();
            return Err(SimError::with_diag(
                mivon_core::diagnostics::DiagCode::InvalidSyntax,
                format!(
                    "synthesis check FAILED: {} error(s) — {}",
                    check.error_count(),
                    first
                ),
            ));
        }
        println!(
            "\n✅ synthesis check OK — design sintesizable (skor {:.1}/100)",
            check.overall_score()
        );
        return Ok(());
    }

    // ── Inferensi netlist ──
    let opts = mivon_synth::SynthOpts { device };
    let out = synthesize(&ir, &opts);
    let nl = &out.netlist;

    section("Synthesis Result");
    print!("{}", emit_summary(nl));
    kv("check score", format!("{:.1}/100", check.overall_score()));
    kv("elab time", format!("{} µs", session.timing.elab_us));

    // ── Output ──
    let prefix = args.output.clone().unwrap_or_else(|| top_name.to_string());
    if args.emit_mvnet {
        let mvnet = emit_mvnet(nl, mivon_synth::VERSION);
        let path = PathBuf::from(format!("{}.mvnet", prefix));
        std::fs::write(&path, mvnet).map_err(|e| {
            SimError::with_diag(
                mivon_core::diagnostics::DiagCode::IoError,
                format!("{}: {}", path.display(), e),
            )
        })?;
        if !args.quiet {
            println!("  .mvnet → {}", path.display());
        }
    }

    // ── Report utilisasi ──
    let cap = match nl.device {
        DeviceKind::FpgaX7 => mivon_synth::DeviceCapacity::fpga_x7(),
        DeviceKind::Generic => mivon_synth::DeviceCapacity::generic(),
    };
    let util = render_util_report(nl, &cap);
    if let Some(path_str) = &args.report_util {
        let path = PathBuf::from(path_str);
        std::fs::write(&path, &util).map_err(|e| {
            SimError::with_diag(
                mivon_core::diagnostics::DiagCode::IoError,
                format!("{}: {}", path.display(), e),
            )
        })?;
        if !args.quiet {
            println!("  util report → {}", path.display());
        }
    } else if !args.quiet {
        print!("{}", util);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_device_kind_name() {
        assert_eq!(DeviceKind::FpgaX7.name(), "fpga-x7");
        assert_eq!(DeviceKind::Generic.name(), "generic");
    }
}
