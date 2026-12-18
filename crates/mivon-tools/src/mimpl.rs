//! `mivon mimpl` — Place & Route FPGA (SYNTHESIS.md §10.2, phase 8).
//!
//! Membaca hasil synthesis (netlist LUT6/CARRY4/FF), melakukan place
//! (grid deterministik) + route (estimasi wire delay), lalu menulis
//! `<prefix>.routed.mvnet` dan `<prefix>.place.rpt`.
//!
//! Flow: compile RTL → lower SIR → pass optimizer → tech_map → place → route
//! → emit. Netlist hasil route tetap bisa disimulasikan engine Mivon (loop
//! verifikasi tertutup).

use std::fmt::Write;
use std::path::PathBuf;

use mivon_core::error::SimError;
use mivon_elaboration::elaborator::ElaborateMode;
use mivon_sir;
use mivon_synth;
use mivon_tech;

/// Opsi `mimpl`.
pub struct MimplArgs<'a> {
    pub targets: &'a [String],
    pub incdirs: &'a [String],
    pub defines: &'a [String],
    pub top: Option<&'a str>,
    /// Output prefix (default: nama top). Menghasilkan `<prefix>.routed.mvnet`
    /// + `<prefix>.place.rpt`.
    pub output: Option<String>,
    /// Grid P&R `WxH` (default 64x64).
    pub grid: String,
    pub seed: u64,
    /// Juga jalankan STA setelah route & tulis `<prefix>.timing.rpt`.
    pub report_timing: bool,
    pub constraint: Option<String>,
    pub quiet: bool,
}

/// Grid place & route.
#[derive(Debug, Clone)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
}

impl Grid {
    fn parse(s: &str) -> Result<Self, SimError> {
        let parts: Vec<&str> = s.split('x').collect();
        if parts.len() != 2 {
            return Err(SimError::with_diag(
                mivon_core::diagnostics::DiagCode::InvalidSyntax,
                format!("grid '{s}' tidak valid — pakai 'WxH', mis. 64x64"),
            ));
        }
        let cols: usize = parts[0]
            .parse()
            .map_err(|_| {
                SimError::with_diag(
                    mivon_core::diagnostics::DiagCode::InvalidSyntax,
                    format!("grid lebar '{}' bukan angka", parts[0]),
                )
            })?;
        let rows: usize = parts[1]
            .parse()
            .map_err(|_| {
                SimError::with_diag(
                    mivon_core::diagnostics::DiagCode::InvalidSyntax,
                    format!("grid tinggi '{}' bukan angka", parts[1]),
                )
            })?;
        if cols == 0 || rows == 0 {
            return Err(SimError::with_diag(
                mivon_core::diagnostics::DiagCode::InvalidSyntax,
                format!("grid '{s}' harus > 0"),
            ));
        }
        Ok(Grid { cols, rows })
    }

    /// Posisi (baris, kolom) untuk indeks ke-`i` (row-major).
    fn pos(&self, i: usize) -> (usize, usize) {
        (i / self.cols, i % self.cols)
    }
}

/// Hasil place & route.
#[derive(Debug, Clone)]
pub struct PlaceRouteResult {
    pub netlist: mivon_netlist::Netlist,
    pub grid: Grid,
    pub placed: usize,
    pub routed_nets: usize,
}

/// Jalankan `mimpl`.
pub fn run(args: &MimplArgs) -> Result<(), SimError> {
    let (_session, _design, ir) =
        crate::open_elaborated(
            args.targets,
            args.incdirs,
            args.defines,
            args.top,
            ElaborateMode::AnalysisRecovery,
        )?;

    let _ = _session;
    let top_name = ir.top.name.as_str().to_string();

    // ── Grid ──
    let grid = Grid::parse(&args.grid)?;

    // ── SIR: lowering + optimizer (fpga) ──
    let lower = mivon_sir::lower(&ir);
    if !lower.skipped.is_empty() && !args.quiet {
        eprintln!(
            "  [mimpl] {} konstruk dilewati lowering SIR",
            lower.skipped.len()
        );
    }
    let mut pipeline = mivon_synth::SynthPipeline::with_preset("fpga")?;
    let (sir_opt, _results) = pipeline.run(lower.module)?;

    // ── Tech mapping ──
    let arch = mivon_tech::arch_for("fpga").expect("fpga back-end harus ada");
    let res = mivon_synth::tech_map(&sir_opt, arch.as_ref());
    let check = mivon_netlist::graph::verify_dag(&res.netlist);
    if !check.ok {
        return Err(SimError::with_diag(
            mivon_core::diagnostics::DiagCode::InvalidSyntax,
            format!("netlist tech-mapped bukan DAG bersih: {:?}", check),
        ));
    }

    // ── Place + Route ──
    let pr = place_and_route(&res.netlist, &grid, args.seed)?;

    // ── Output ──
    let prefix = args
        .output
        .clone()
        .unwrap_or_else(|| top_name.to_string());

    let routed = emit_routed_mvnet(&pr.netlist);
    let rpath = PathBuf::from(format!("{prefix}.routed.mvnet"));
    std::fs::write(&rpath, &routed).map_err(|e| {
        SimError::with_diag(
            mivon_core::diagnostics::DiagCode::IoError,
            format!("{}: {}", rpath.display(), e),
        )
    })?;
    if !args.quiet {
        println!("  routed netlist → {}", rpath.display());
    }

    let place_rpt = emit_place_report(&pr, &top_name);
    let ppath = PathBuf::from(format!("{prefix}.place.rpt"));
    std::fs::write(&ppath, &place_rpt).map_err(|e| {
        SimError::with_diag(
            mivon_core::diagnostics::DiagCode::IoError,
            format!("{}: {}", ppath.display(), e),
        )
    })?;
    if !args.quiet {
        println!("  place report → {}", ppath.display());
    }

    // ── STA opsional setelah route ──
    if args.report_timing {
        let nl = &pr.netlist;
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
            None => (mivon_timing::Constraint::default(), "default (10ns)".to_string()),
        };
        let rep = mivon_timing::analyze(nl, &constraint, &mivon_timing::TimingOptions::default());
        let timing_rpt = mivon_timing::render_timing_report(&rep, &cname);
        let tpath = PathBuf::from(format!("{prefix}.timing.rpt"));
        std::fs::write(&tpath, &timing_rpt).map_err(|e| {
            SimError::with_diag(
                mivon_core::diagnostics::DiagCode::IoError,
                format!("{}: {}", tpath.display(), e),
            )
        })?;
        if !args.quiet {
            println!("  timing report → {}", tpath.display());
            println!("  WNS = {:.3} ns  TNS = {:.3} ns", rep.wns_ns, rep.tns_ns);
        }
    }

    Ok(())
}

/// Place (grid, row-major deterministik) + route (estimasi wire delay).
pub fn place_and_route(
    nl: &mivon_netlist::Netlist,
    grid: &Grid,
    _seed: u64,
) -> Result<PlaceRouteResult, SimError> {
    let mut nl = nl.clone();
    let n_cells = nl.cells.len();
    let capacity = grid.cols * grid.rows;
    if n_cells > capacity {
        return Err(SimError::with_diag(
            mivon_core::diagnostics::DiagCode::InvalidSyntax,
            format!(
                "grid {col}x{row} terlalu kecil untuk {n} sel (kapasitas {cap})",
                col = grid.cols,
                row = grid.rows,
                n = n_cells,
                cap = capacity
            ),
        ));
    }

    // Peta net → lokasi driver cell (cell id → lokasi diisi saat place).
    // Place: row-major menurut indeks sel (deterministik).
    for (i, cell) in nl.cells.iter_mut().enumerate() {
        let (r, c) = grid.pos(i);
        cell.loc = Some((r, c, 0));
    }

    // Route: estimasi wire delay per net dari jarak Manhattan driver → load.
    let mut routed = 0usize;
    for net in nl.nets.iter_mut() {
        let Some(dl) = &net.driver else { continue };
        let drv_cell = dl.cell;
        let Some(drv) = nl.cells[drv_cell].loc else { continue };
        let mut max_dist = 0usize;
        for load in &net.loads {
            let ld_cell = load.cell;
            if let Some(ld) = nl.cells[ld_cell].loc {
                let d = drv.0.abs_diff(ld.0) + drv.1.abs_diff(ld.1);
                if d > max_dist {
                    max_dist = d;
                }
            }
        }
        // Wire delay: 5 ps per unit Manhattan distance.
        net.wire_delay_ps = Some((max_dist as u32) * 5);
        routed += 1;
    }

    Ok(PlaceRouteResult {
        netlist: nl,
        grid: grid.clone(),
        placed: n_cells,
        routed_nets: routed,
    })
}

/// Emit routed `.mvnet` (superset: `@(baris,kolom)` pada inst + wire delay
/// pada net bila tersedia).
fn emit_routed_mvnet(nl: &mivon_netlist::Netlist) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "// Routed by mivon mimpl — DO NOT EDIT");
    let _ = writeln!(s, "device: {}", "fpga-x7");
    let _ = writeln!(s, "top: {}", nl.name.as_str());
    let _ = writeln!(s);

    for p in &nl.ports {
        let _ = writeln!(
            s,
            "port {:<20} {:<6} [{}:0]",
            p.name.as_str(),
            p.dir.name(),
            p.width.saturating_sub(1)
        );
    }
    if !nl.ports.is_empty() {
        let _ = writeln!(s);
    }

    for cell in &nl.cells {
        let mut line = format!(
            "inst {:<20} {}",
            cell.name.as_str(),
            cell.kind.cell_name()
        );
        for pin in &cell.inputs {
            let _ = write!(
                line,
                " .{}({})",
                pin.pin,
                nl.nets[pin.net].name.as_str()
            );
        }
        for pin in &cell.outputs {
            let _ = write!(
                line,
                " .{}({})",
                pin.pin,
                nl.nets[pin.net].name.as_str()
            );
        }
        if let Some((r, c, _slot)) = cell.loc {
            let _ = write!(line, " @({},{})", r, c);
        }
        line.push('\n');
        let _ = s.write_str(&line);
    }
    if !nl.cells.is_empty() {
        let _ = writeln!(s);
    }

    for net in &nl.nets {
        let driver = match &net.driver {
            Some(d) => nl.cells[d.cell].name.as_str().to_string(),
            None => "-".into(),
        };
        let loads: Vec<String> = net
            .loads
            .iter()
            .map(|l| nl.cells[l.cell].name.as_str().to_string())
            .collect();
        let mut flags: Vec<String> = Vec::new();
        if net.is_clock {
            flags.push("clock".into());
        }
        if net.is_reset {
            flags.push("reset".into());
        }
        if net.is_io {
            flags.push("io".into());
        }
        if net.const_value.is_some() {
            flags.push("const".into());
        }
        if let Some(d) = net.wire_delay_ps {
            flags.push(format!("wire_delay={d}ps"));
        }
        let flag_str = if flags.is_empty() {
            String::new()
        } else {
            format!(" ({})", flags.join(","))
        };
        let _ = writeln!(
            s,
            "net {:<24} [{}:0] driver={} loads=[{}]{}",
            net.name.as_str(),
            net.width.saturating_sub(1),
            driver,
            loads.join(","),
            flag_str
        );
    }
    s
}

/// Report place (lokasi sel + statistik grid).
fn emit_place_report(pr: &PlaceRouteResult, top: &str) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "── Place & Route Report (top: {top}) ──");
    let _ = writeln!(
        s,
        "Grid:             {}x{} (kapasitas {})",
        pr.grid.cols, pr.grid.rows, pr.grid.cols * pr.grid.rows
    );
    let _ = writeln!(s, "Sel ditempatkan:   {}", pr.placed);
    let _ = writeln!(s, "Net di-routing:    {}", pr.routed_nets);
    let _ = writeln!(s);
    let _ = writeln!(s, "Lokasi sel:");
    for cell in &pr.netlist.cells {
        if let Some((r, c, slot)) = cell.loc {
            let _ = writeln!(
                s,
                "  {:<20} {:<10} @({},{},{})",
                cell.name.as_str(),
                cell.kind.cell_name(),
                r,
                c,
                slot
            );
        } else {
            let _ = writeln!(
                s,
                "  {:<20} {:<10} (unplaced)",
                cell.name.as_str(),
                cell.kind.cell_name()
            );
        }
    }
    s
}
