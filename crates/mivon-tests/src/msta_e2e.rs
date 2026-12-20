//! E2E `mivon msta` — Static Timing Analysis mandiri (SYNTHESIS.md §10.2,
//! phase 8). Uji file output timing.rpt/area.rpt dan nilai WNS/TNS yang
//! sesuai model delay manual (mirip phase 5, lewat tool msta).

use std::collections::HashMap;
use std::path::PathBuf;

use mivon_api::tools::msta::{self, MstaArgs};

fn example(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/synth");
    std::fs::read_to_string(std::path::Path::new(dir).join(name))
        .unwrap_or_else(|e| panic!("baca examples/synth/{name}: {e}"))
}

#[test]
fn msta_tool_writes_timing_and_area_report() {
    let dir = std::env::temp_dir().join("mivon_msta_e2e");
    std::fs::create_dir_all(&dir).ok();
    let prefix = dir.join("counter_msta");
    let counter_path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/synth/counter.sv"
    ))
    .to_string_lossy()
    .to_string();
    let args = MstaArgs {
        targets: &[counter_path],
        incdirs: &[],
        defines: &[],
        top: Some("counter"),
        output: Some(prefix.to_string_lossy().to_string()),
        constraint: None,
        cdc_report: false,
        quiet: true,
    };
    msta::run(&args).expect("mivon msta");
    assert!(
        dir.join("counter_msta.timing.rpt").exists(),
        "timing report ditulis"
    );
    assert!(
        dir.join("counter_msta.area.rpt").exists(),
        "area report ditulis"
    );
    let timing = std::fs::read_to_string(dir.join("counter_msta.timing.rpt")).unwrap();
    assert!(timing.contains("WNS"), "timing report ada WNS");
    assert!(timing.contains("TNS"), "timing report ada TNS");
    let area = std::fs::read_to_string(dir.join("counter_msta.area.rpt")).unwrap();
    assert!(area.contains("Area"), "area report");
}

#[test]
fn msta_counter_wns_positive_default_constraint() {
    let dir = std::env::temp_dir().join("mivon_msta_counter");
    std::fs::create_dir_all(&dir).ok();
    let prefix = dir.join("counter_msta");
    let counter_path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/synth/counter.sv"
    ))
    .to_string_lossy()
    .to_string();
    let args = MstaArgs {
        targets: &[counter_path],
        incdirs: &[],
        defines: &[],
        top: Some("counter"),
        output: Some(prefix.to_string_lossy().to_string()),
        constraint: None,
        cdc_report: false,
        quiet: true,
    };
    msta::run(&args).expect("mivon msta");
    let timing = std::fs::read_to_string(dir.join("counter_msta.timing.rpt")).unwrap();
    // WNS harus positif (periode 10ns cukup untuk counter 8-bit).
    let wns = parse_wns(&timing);
    assert!(wns > 0.0, "WNS counter harus positif, dapat {wns}");
}

/// Ekstrak nilai WNS dari baris `  WNS          +5.60 ns`.
fn parse_wns(timing: &str) -> f64 {
    let line = timing
        .lines()
        .find(|l| l.contains("WNS"))
        .expect("baris WNS ada");
    let rest = line.split_once("WNS").map(|(_, r)| r).expect("WNS token");
    let num = rest
        .trim()
        .trim_start_matches('+')
        .trim_end_matches(" ns")
        .trim();
    num.parse::<f64>().expect("WNS berupa angka: {line}")
}

#[test]
fn msta_alu_wns_matches_manual() {
    // alu + chip.mcs (input_delay 2ns, output_delay 1ns, period 10ns):
    // WNS manual = 5.60 ns (SYNTHESIS.md §10 / phase 5).
    let dir = std::env::temp_dir().join("mivon_msta_alu");
    std::fs::create_dir_all(&dir).ok();
    let prefix = dir.join("alu_msta");
    let alu_path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/synth/alu.sv"
    ))
    .to_string_lossy()
    .to_string();
    let mcs_path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/synth/chip.mcs"
    ))
    .to_string_lossy()
    .to_string();
    let args = MstaArgs {
        targets: &[alu_path],
        incdirs: &[],
        defines: &[],
        top: Some("alu"),
        output: Some(prefix.to_string_lossy().to_string()),
        constraint: Some(mcs_path),
        cdc_report: false,
        quiet: true,
    };
    msta::run(&args).expect("mivon msta alu");
    let timing = std::fs::read_to_string(dir.join("alu_msta.timing.rpt")).unwrap();
    let wns = parse_wns(&timing);
    assert!(
        (wns - 5.60).abs() < 1e-3,
        "WNS alu = 5.60 (manual), dapat {wns}"
    );
}

#[test]
fn msta_constraint_file() {
    let dir = std::env::temp_dir().join("mivon_msta_constraint");
    std::fs::create_dir_all(&dir).ok();
    let prefix = dir.join("counter_msta_c");
    let counter_path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/synth/counter.sv"
    ))
    .to_string_lossy()
    .to_string();
    let mcs_path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/synth/chip.mcs"
    ))
    .to_string_lossy()
    .to_string();
    let args = MstaArgs {
        targets: &[counter_path],
        incdirs: &[],
        defines: &[],
        top: Some("counter"),
        output: Some(prefix.to_string_lossy().to_string()),
        constraint: Some(mcs_path),
        cdc_report: false,
        quiet: true,
    };
    msta::run(&args).expect("mivon msta dengan constraint");
    assert!(
        dir.join("counter_msta_c.timing.rpt").exists(),
        "timing report dengan constraint"
    );
}
