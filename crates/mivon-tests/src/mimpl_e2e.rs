//! E2E `mivon mimpl` — Place & Route FPGA (SYNTHESIS.md §10.2, phase 8).
//! Setiap tahap: uji file output, lokasi sel, determinisme, dan sim netlist
//! routed == sim RTL (loop verifikasi tertutup).

use std::collections::HashMap;
use std::path::PathBuf;

use mivon_api::tools::mimpl::{self, MimplArgs, place_and_route};
use mivon_sir;
use mivon_synth;
use mivon_tech;

fn example(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/synth");
    std::fs::read_to_string(std::path::Path::new(dir).join(name))
        .unwrap_or_else(|e| panic!("baca examples/synth/{name}: {e}"))
}

fn sim_final(source: &str, max_time: u64) -> HashMap<String, u64> {
    let sigs = mivon_api::simulate_signals(source, max_time).expect("simulasi");
    sigs.into_iter()
        .map(|(name, lv)| (name, lv.to_u64()))
        .collect()
}

/// Bangun netlist routed (in-memory) dari RTL: lower → optimize → tech_map →
/// place_and_route. Digunakan uji sim + determinisme tanpa menulis file.
fn routed_netlist(source: &str) -> mivon_netlist::Netlist {
    let ir = mivon_api::compile_str(source).expect("compile RTL");
    let lower = mivon_sir::lower(&ir);
    assert!(lower.skipped.is_empty(), "lower skip: {:?}", lower.skipped);
    let mut pipeline = mivon_synth::SynthPipeline::with_preset("fpga").unwrap();
    let (sir_opt, _) = pipeline.run(lower.module).unwrap();
    let res = mivon_synth::tech_map(&sir_opt, &mivon_tech::FpgaX7Arch);
    assert!(res.skipped.is_empty(), "tech map skip: {:?}", res.skipped);
    let grid = mivon_api::tools::mimpl::Grid { cols: 64, rows: 64 };
    place_and_route(&res.netlist, &grid, 0).unwrap().netlist
}

const TB_COUNTER: &str = r#"
module tb_counter();
  logic clk = 0;
  logic rst_n = 0;
  logic enable = 0;
  logic [7:0] count;
  counter dut(.clk(clk), .rst_n(rst_n), .enable(enable), .count(count));
  always #5 clk = ~clk;
  initial begin
    #10 rst_n = 1;
    enable = 1;
    #300;
    $finish;
  end
endmodule
"#;

#[test]
fn mimpl_tool_writes_routed_and_place_report() {
    let dir = std::env::temp_dir().join("mivon_mimpl_e2e");
    std::fs::create_dir_all(&dir).ok();
    let prefix = dir.join("counter_mimpl");
    let counter_path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/synth/counter.sv"
    ))
    .to_string_lossy()
    .to_string();
    let args = MimplArgs {
        targets: &[counter_path],
        incdirs: &[],
        defines: &[],
        top: Some("counter"),
        output: Some(prefix.to_string_lossy().to_string()),
        grid: "64x64".to_string(),
        seed: 0,
        report_timing: false,
        constraint: None,
        quiet: true,
    };
    mimpl::run(&args).expect("mivon mimpl");
    assert!(
        dir.join("counter_mimpl.routed.mvnet").exists(),
        "routed mvnet ditulis"
    );
    assert!(
        dir.join("counter_mimpl.place.rpt").exists(),
        "place report ditulis"
    );
    let mvnet = std::fs::read_to_string(dir.join("counter_mimpl.routed.mvnet")).unwrap();
    // Setiap inst harus memiliki lokasi @(baris,kolom).
    let inst_lines: Vec<&str> = mvnet.lines().filter(|l| l.starts_with("inst ")).collect();
    assert!(!inst_lines.is_empty(), "ada setidaknya satu inst");
    for line in &inst_lines {
        assert!(
            line.contains('@'),
            "inst harus punya lokasi @(r,c): {line}"
        );
    }
    let place_rpt = std::fs::read_to_string(dir.join("counter_mimpl.place.rpt")).unwrap();
    assert!(place_rpt.contains("Place & Route Report"), "place report");
    assert!(place_rpt.contains("Sel ditempatkan:"), "statistik place");
}

#[test]
fn mimpl_routed_netlist_all_cells_placed() {
    let rtl = example("counter.sv");
    let nl = routed_netlist(&rtl);
    for cell in &nl.cells {
        assert!(
            cell.loc.is_some(),
            "sel {} harus ditempatkan",
            cell.name.as_str()
        );
    }
    // Setiap net yang punya driver harus punya wire delay (route).
    for net in &nl.nets {
        if net.driver.is_some() {
            assert!(
                net.wire_delay_ps.is_some(),
                "net {} harus di-routing (wire delay)",
                net.name.as_str()
            );
        }
    }
}

#[test]
fn mimpl_routed_sim_equals_rtl() {
    let rtl = example("counter.sv");
    let nl = routed_netlist(&rtl);
    let netlist_v = mivon_netlist::emit_verilog(&nl);
    let check = mivon_netlist::verify_dag(&nl);
    assert!(check.ok, "routed netlist DAG: {:?}", check);

    let rtl_sim = sim_final(&format!("{rtl}\n{TB_COUNTER}"), 310);
    let net_sim = sim_final(&format!("{netlist_v}\n{TB_COUNTER}"), 310);

    let rtl_count = rtl_sim.get("count").expect("count RTL");
    let net_count = net_sim.get("count").expect("count routed");
    assert_eq!(
        net_count, rtl_count,
        "count routed != count RTL — routed={net_count} rtl={rtl_count}"
    );
    assert_eq!(*rtl_count, 30, "30 hitungan setelah reset");
}

#[test]
fn mimpl_deterministic() {
    let rtl = example("counter.sv");
    let a = routed_netlist(&rtl);
    let b = routed_netlist(&rtl);
    // Bandingkan emitted routed mvnet via representasi internal: cell loc +
    // net wire delay harus sama.
    for (ca, cb) in a.cells.iter().zip(b.cells.iter()) {
        assert_eq!(ca.loc, cb.loc, "lokasi sel harus deterministik");
    }
    for (na, nb) in a.nets.iter().zip(b.nets.iter()) {
        assert_eq!(
            na.wire_delay_ps,
            nb.wire_delay_ps,
            "wire delay net harus deterministik"
        );
    }
}
