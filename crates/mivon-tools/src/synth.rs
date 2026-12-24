//! `synth` (alias `msynth`) — Mivon Synthesis (SYNTHESIS.md §15).
//!
//! RTL → SIR → netlist gate-level:
//! - `--check-only`: analisis sintesizability (SYN-1..9) tanpa netlist.
//! - `--dump-sir`: dump SIR node-based (fase RTL→SIR, `mivon-sir`).
//! - default: SYN check + inferensi netlist pra-map + emit `.mvnet` + report
//!   utilisasi (estimasi S1).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::{kv, section};
use mivon_core::error::SimError;
use mivon_elaboration::elaborator::ElaborateMode;
use mivon_formal::sec::{design_from_module, SecDesign, SecOutcome};
use mivon_netlist::{CellKind, Netlist, PortDir};
use mivon_node_cache::filesystem::Layout;
use mivon_synth::prelude::*;
use mivon_synth::DeviceKind;
use mivon_tech;
use z3::{ast::Bool, ast::BV, Params, SatResult, Solver};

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
    /// Power analysis setelah tech-mapping (leakage + internal + switching
    /// power, mW). Hanya bermakna dengan --preset asic --lib.
    pub power: bool,
    /// Incremental synthesis via node_cache (phase 9): hanya re-synthesize
    /// modul yang berubah + affected region. Memerlukan --preset dan --lib
    /// (untuk asic).
    pub incremental: bool,
    pub quiet: bool,
}

// ────────────────────────────────────────────────────────────────
// Netlist → SecDesign (equivalence check RTL ↔ netlist, COMP-16 tahap 1)
// ────────────────────────────────────────────────────────────────

use crate::power::{analyze_power, PowerOptions};
// Netlist → Z3 BV (equivalence check RTL ↔ netlist, COMP-16 tahap 1)
// ────────────────────────────────────────────────────────────────
//
// Netlist dievaluasi LANGSUNG sebagai DAG ke Z3 BV (Z3 native sharing),
// BUKAN dikonversi ke SecExpr pohon. Pohon SecExpr tidak bisa mewakili
// sharing DAG → ledakan eksponensial pada rangkaian dengan reconvergent
// fanout (ripple adder, dll.). Evaluasi DAG langsung linear dalam banyaknya
// sel.

/// Evaluasi netlist DAG ke Z3 BV per output port.
fn netlist_outputs_z3(
    nl: &Netlist,
    env: &HashMap<&str, BV>,
) -> Result<HashMap<String, BV>, String> {
    let mut cache: HashMap<usize, BV> = HashMap::new();
    let mut visiting: HashSet<usize> = HashSet::new();

    fn eval_net(
        nl: &Netlist,
        net_id: usize,
        env: &HashMap<&str, BV>,
        cache: &mut HashMap<usize, BV>,
        visiting: &mut HashSet<usize>,
    ) -> Result<BV, String> {
        if let Some(bv) = cache.get(&net_id).cloned() {
            return Ok(bv);
        }
        if visiting.contains(&net_id) {
            return Err("loop kombinational di netlist".to_string());
        }
        let net = &nl.nets[net_id];

        if nl
            .ports
            .iter()
            .any(|p| p.name == net.name && matches!(p.dir, PortDir::Input))
        {
            let bv = env
                .get(net.name.as_str())
                .ok_or_else(|| format!("input {} tidak ada di environment", net.name))?
                .clone();
            cache.insert(net_id, bv.clone());
            return Ok(bv);
        }

        if let Some(v) = net.const_value {
            let bv = BV::from_u64(v, net.width as u32);
            cache.insert(net_id, bv.clone());
            return Ok(bv);
        }

        visiting.insert(net_id);
        let driver = net
            .driver
            .as_ref()
            .ok_or_else(|| format!("net {} tidak punya driver sel", net.name.as_str()))?;
        let cell = &nl.cells[driver.cell];
        let input_bvs: Vec<BV> = cell
            .inputs
            .iter()
            .map(|pin| {
                let bv = eval_net(nl, pin.net, env, cache, visiting)?;
                match pin.bit {
                    Some(bit) => Ok::<BV, String>(bv.extract(bit as u32, bit as u32)),
                    None => Ok(bv),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        visiting.remove(&net_id);

        let bv = match cell.kind {
            CellKind::Buffer => input_bvs[0].clone(),
            CellKind::Inv => input_bvs[0].bvnot(),
            CellKind::And2 => input_bvs[0].bvand(&input_bvs[1]),
            CellKind::Or2 => input_bvs[0].bvor(&input_bvs[1]),
            CellKind::Xor2 => input_bvs[0].bvxor(&input_bvs[1]),
            CellKind::Nand2 => input_bvs[0].bvand(&input_bvs[1]).bvnot(),
            CellKind::Nor2 => input_bvs[0].bvor(&input_bvs[1]).bvnot(),
            CellKind::Mux2 => {
                let zero = BV::from_u64(0, 1);
                let cond = input_bvs[0].eq(&zero).not();
                cond.ite(&input_bvs[1], &input_bvs[2])
            }
            CellKind::Concat => {
                let mut acc: Option<BV> = None;
                for bv in input_bvs {
                    let prev = acc.take();
                    acc = Some(match prev {
                        Some(a) => a.concat(&bv),
                        None => bv,
                    });
                }
                acc.expect("Concat has at least one input")
            }
            CellKind::Dff | CellKind::DffE | CellKind::DffR { .. } | CellKind::DffRE { .. } => {
                return Err(
                    "sel register di netlist — equivalence sequential belum didukung (COMP-16 tahap 2). Gunakan desain kombinational atau matikan --equiv."
                        .to_string(),
                );
            }
            _ => {
                return Err(format!(
                    "sel {} ({}) tidak didukung untuk equivalence check",
                    cell.name.as_str(),
                    cell.kind.cell_name()
                ));
            }
        };
        cache.insert(net_id, bv.clone());
        Ok(bv)
    }

    let mut result: HashMap<String, BV> = HashMap::new();
    for p in &nl.ports {
        if matches!(p.dir, PortDir::Output) {
            let net_id = nl
                .nets
                .iter()
                .position(|n| n.name == p.name)
                .ok_or_else(|| format!("port {} tidak ada dalam netlist", p.name.as_str()))?;
            let bv = eval_net(nl, net_id, env, &mut cache, &mut visiting)?;
            result.insert(p.name.as_str().to_owned(), bv);
        }
    }
    Ok(result)
}

/// Equivalence check RTL (SecDesign) ↔ netlist (DAG dievaluasi langsung ke Z3).
pub fn check_netlist_equivalence(rtl: &SecDesign, netlist: &Netlist) -> SecOutcome {
    let widths: HashMap<String, u32> = rtl.inputs.iter().map(|(n, w)| (n.clone(), *w)).collect();

    // Environment: setiap input RTL → konstanta Z3 bebas.
    let mut env: HashMap<&str, BV> = HashMap::new();
    for (name, width) in &rtl.inputs {
        env.insert(name.as_str(), BV::new_const(format!("sec_{name}"), *width));
    }

    // Evaluasi output RTL ke Z3 BV (pohon SecExpr, kecil untuk RTL).
    let mut rtl_out: HashMap<&str, BV> = HashMap::new();
    for (name, width, expr) in &rtl.outputs {
        let (bv, _w) = match mivon_formal::sec::eval(expr, &env, &widths) {
            Ok(v) => v,
            Err(e) => return SecOutcome::Unsupported(format!("RTL eval {name}: {e}")),
        };
        let bv = match mivon_formal::sec::fit_width(bv, _w, *width, expr) {
            Ok(v) => v,
            Err(e) => return SecOutcome::Unsupported(format!("RTL fit {name}: {e}")),
        };
        rtl_out.insert(name.as_str(), bv);
    }

    // Evaluasi output netlist ke Z3 BV (DAG, sharing native Z3).
    let net_out = match netlist_outputs_z3(netlist, &env) {
        Ok(v) => v,
        Err(e) => return SecOutcome::Unsupported(format!("netlist eval: {e}")),
    };

    // Miter: OR dari (rtl_out != net_out) per output.
    let solver = Solver::new();
    let mut params = Params::new();
    params.set_u32("timeout", 10_000);
    solver.set_params(&params);
    let mut diffs: Vec<Bool> = Vec::new();
    for (name, _width, _expr) in &rtl.outputs {
        let rbv = match rtl_out.get(name.as_str()) {
            Some(v) => v,
            None => return SecOutcome::Unsupported(format!("output RTL {name} hilang")),
        };
        let nbv = match net_out.get(name.as_str()) {
            Some(v) => v,
            None => return SecOutcome::Unsupported(format!("netlist output {name} hilang")),
        };
        diffs.push(rbv.eq(nbv).not());
    }

    if diffs.is_empty() {
        return SecOutcome::Equivalent;
    }

    let diff_refs: Vec<&Bool> = diffs.iter().collect();
    solver.assert(z3::ast::Bool::or(&diff_refs));
    match solver.check() {
        SatResult::Unsat => SecOutcome::Equivalent,
        SatResult::Unknown => SecOutcome::Unsupported("solver timeout / inconclusive".to_string()),
        SatResult::Sat => {
            let model = solver.get_model().unwrap();
            let mut counterexample = Vec::new();
            for (name, _) in &rtl.inputs {
                let var = env.get(name.as_str()).expect("input terdaftar");
                let Some(value) = model.eval(var, true).and_then(|v| v.as_u64()) else {
                    return SecOutcome::Unsupported(format!("model tidak memberi nilai {name}"));
                };
                counterexample.push((name.clone(), value));
            }
            SecOutcome::NotEquivalent {
                output: rtl.outputs[0].0.clone(),
                counterexample,
            }
        }
    }
}

/// Jalankan `synth`.
pub fn run(args: &SynthArgs) -> Result<(), SimError> {
    let (mut session, _design, ir) = crate::open_elaborated(
        args.targets,
        args.incdirs,
        args.defines,
        args.top,
        ElaborateMode::StrictSimulation,
    )?;
    let elab_time_us = session.timing.elab_us;
    // Lepas AST/cache elaborasi dari memori sebelum synthesis — mencegah RSS
    // membengkak hingga swap pada desain besar (CVA6).
    session.release_parse_cache();
    drop(session);
    drop(_design);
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
                let res = mivon_synth::tech_map_with_library(&sir_opt, &lib, cells);
                section(&format!(
                    "Tech Mapping (phase 7 — asic, library {})",
                    lib.name
                ));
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
                if args.power {
                    let opts = PowerOptions {
                        vdd: 1.0,
                        clock_period_ns: 10.0,
                        wire_load_pf: 0.001,
                    };
                    let pa = analyze_power(&res, &lib, &HashMap::new(), &opts);
                    let power_rpt = format!(
                        "Power Report (top: {top_name})\n\
                         Leakage:  {:.6}mW\n\
                         Internal: {:.6}mW\n\
                         Switching: {:.6}mW\n\
                         Total:    {:.6}mW\n\
                         (activity-based internal/switching power = 0 without \
                         trace-driven activity from gate-level simulation)\n",
                        pa.leakage_power_mw,
                        pa.internal_power_mw,
                        pa.switching_power_mw,
                        pa.total_power_mw
                    );
                    let power_path = PathBuf::from(format!("{}.power.rpt", prefix));
                    std::fs::write(&power_path, &power_rpt).map_err(|e| {
                        SimError::with_diag(
                            mivon_core::diagnostics::DiagCode::IoError,
                            format!("{}: {}", power_path.display(), e),
                        )
                    })?;
                    if !args.quiet {
                        println!("  power report → {}", power_path.display());
                        println!("  total power = {:.6} mW", pa.total_power_mw);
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
        // adalah yang divisetara-kan dengan RTL). Netlist dievaluasi langsung
        // ke Z3 BV (DAG dengan sharing), bukan SecExpr pohon, sehingga tidak
        // meledak eksponensial pada rangkaian dengan reconvergent fanout.
        if args.equiv && args.tech_map {
            let rtl_sec = design_from_module(&ir.top).map_err(|e| {
                SimError::with_diag(
                    mivon_core::diagnostics::DiagCode::InvalidSyntax,
                    format!("RTL extract: {e}"),
                )
            })?;
            let netlist = tech_netlist
                .as_ref()
                .expect("tech_netlist diset oleh --tech-map");
            match check_netlist_equivalence(&rtl_sec, netlist) {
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
                        .map(|(n, v)| format!("{}={}", n, v))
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
    kv("elab time", format!("{} µs", elab_time_us));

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

    // ── Incremental synthesis via node_cache (phase 9) ──
    if args.incremental {
        let pid = format!("mivon_synth_{}", top_name);
        let layout = Layout::new(std::env::temp_dir());
        let root = layout.root().join("precompiled").join(&pid);
        let mut db = mivon_node_cache::precompiled::PrecompiledDb::open(&root);
        let mut inc = mivon_synth::IncrementalSynth::new(&mut db, &args.preset, None, &top_name);
        // TODO: integrasi content_hash detection dari file system change
        // Saat ini semua modul di-cache sebagai "changed" saat pertama kali.
        let results = inc.run()?;
        if !args.quiet {
            println!("\n🔄 Incremental synthesis:");
            for r in &results {
                println!(
                    "  {}: cached={} changed={} nodes {}→{} rewrites={}",
                    r.name,
                    r.cached,
                    r.changed,
                    r.sir_nodes_before,
                    r.sir_nodes_after,
                    r.opt_rewrites
                );
            }
        }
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
