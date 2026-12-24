//! `mivon msta` — Static Timing Analysis mandiri (SYNTHESIS.md §10.2, phase 8).
//!
//! Membaca RTL + constraint `.mcs`, membangun netlist melalui pipeline
//! synthesis (SIR → optimizer → tech_map), lalu menjalankan STA (arrival /
//! required / slack → WNS / TNS / critical path) dan menulis
//! `<prefix>.timing.rpt` + `<prefix>.area.rpt`.
//!
//! Mirip `mivon synth --timing` sebagai tool mandiri: STA pada netlist
//! tech-mapped (delay sel + fanout; wire delay dari `mivon mimpl` dicatat pada
//! netlist namun belum mempengaruhi STA pada fase ini).

use std::path::PathBuf;

use mivon_core::error::SimError;
use mivon_elaboration::elaborator::ElaborateMode;
use mivon_sir;
use mivon_synth;
use mivon_tech;
use mivon_timing;

/// Opsi `msta`.
pub struct MstaArgs<'a> {
    pub targets: &'a [String],
    pub incdirs: &'a [String],
    pub defines: &'a [String],
    pub top: Option<&'a str>,
    /// Output prefix (default: nama top). Menghasilkan `<prefix>.timing.rpt`
    /// + `<prefix>.area.rpt`.
    pub output: Option<String>,
    /// File constraint `.mcs` (default: period 10ns, delay 0).
    pub constraint: Option<String>,
    /// Jalankan CDC analysis & tulis `<prefix>.cdc.rpt`.
    pub cdc_report: bool,
    pub quiet: bool,
}

/// Jalankan `msta`.
pub fn run(args: &MstaArgs) -> Result<(), SimError> {
    let (_session, _design, ir) = crate::open_elaborated(
        args.targets,
        args.incdirs,
        args.defines,
        args.top,
        ElaborateMode::AnalysisRecovery,
    )?;

    let _ = _session;
    let top_name = ir.top.name.as_str().to_string();

    // ── SIR: lowering + optimizer (fpga) ──
    let lower = mivon_sir::lower(&ir);
    if !lower.skipped.is_empty() && !args.quiet {
        eprintln!(
            "  [msta] {} konstruk dilewati lowering SIR",
            lower.skipped.len()
        );
    }
    let mut pipeline = mivon_synth::SynthPipeline::with_preset("fpga")?;
    let (sir_opt, _results) = pipeline.run(lower.module)?;

    // ── Tech mapping ──
    let arch = mivon_tech::arch_for("fpga").expect("fpga back-end harus ada");
    let res = mivon_synth::tech_map(&sir_opt, arch.as_ref());
    let nl = &res.netlist;

    // ── STA ──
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
    let rep = mivon_timing::analyze(nl, &constraint, &mivon_timing::TimingOptions::default());
    let area = mivon_timing::estimate_area(nl);

    let timing_rpt = mivon_timing::render_timing_report(&rep, &cname);
    let area_rpt = mivon_timing::render_area_report(&area);

    // ── Output ──
    let prefix = args.output.clone().unwrap_or_else(|| top_name.to_string());

    let tpath = PathBuf::from(format!("{prefix}.timing.rpt"));
    std::fs::write(&tpath, &timing_rpt).map_err(|e| {
        SimError::with_diag(
            mivon_core::diagnostics::DiagCode::IoError,
            format!("{}: {}", tpath.display(), e),
        )
    })?;
    if !args.quiet {
        println!("  timing report → {}", tpath.display());
    }

    let apath = PathBuf::from(format!("{prefix}.area.rpt"));
    std::fs::write(&apath, &area_rpt).map_err(|e| {
        SimError::with_diag(
            mivon_core::diagnostics::DiagCode::IoError,
            format!("{}: {}", apath.display(), e),
        )
    })?;
    if !args.quiet {
        println!("  area report → {}", apath.display());
        println!("  WNS = {:.3} ns  TNS = {:.3} ns", rep.wns_ns, rep.tns_ns);
    }

    // ── CDC analysis ──
    if args.cdc_report {
        let cdc = mivon_timing::analyze_cdc(nl);
        let cdc_rpt = mivon_timing::render_cdc_report(&cdc);
        let cpath = PathBuf::from(format!("{prefix}.cdc.rpt"));
        std::fs::write(&cpath, &cdc_rpt).map_err(|e| {
            SimError::with_diag(
                mivon_core::diagnostics::DiagCode::IoError,
                format!("{}: {}", cpath.display(), e),
            )
        })?;
        if !args.quiet {
            println!("  CDC report → {}", cpath.display());
            println!(
                "  CDC domains={} crossings={} violations={}",
                cdc.domain_count, cdc.crossing_count, cdc.violation_count
            );
        }
    }

    Ok(())
}
