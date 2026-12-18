//! E2E phase 7 — ASIC mapping preset (SYNTHESIS.md §12, phase 7).
//! `--preset asic --lib <lib>` tidak lagi error: `arch_for("asic")`
//! mengembalikan `Some(AsicArch)` (2-input gate, K=2, tanpa carry chain).
//! Netlist ASIC (LUT1/LUT2 = gate 1/2 input, ripple adder) disimulasikan
//! engine Mivon dan hasilnya DIBANDINGKAN dengan sim RTL asli.

use std::collections::HashMap;

/// Path absolut contoh RTL di `examples/synth/` (cwd test = crate root).
fn example(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/synth");
    std::fs::read_to_string(std::path::Path::new(dir).join(name))
        .unwrap_or_else(|e| panic!("baca examples/synth/{name}: {e}"))
}

/// Pipeline RTL → netlist tech-mapped dengan arsitektur ASIC (K=2, ripple).
fn rtl_to_asic_netlist(source: &str) -> mivon_synth::TechMapResult {
    let ir = mivon_api::compile_str(source).expect("compile RTL");
    let lower = mivon_sir::lower(&ir);
    assert!(
        lower.skipped.is_empty(),
        "SIR lowering tidak boleh skip: {:?}",
        lower.skipped
    );
    let mut pipeline = mivon_synth::SynthPipeline::with_preset("fpga").expect("preset");
    let (sir_opt, _results) = pipeline.run(lower.module).expect("optimizer SIR");
    mivon_synth::tech_map(&sir_opt, &mivon_tech::AsicArch)
}

/// Signal final (u64) dari simulasi source (top module).
fn sim_final(source: &str, max_time: u64) -> HashMap<String, u64> {
    let sigs = mivon_api::simulate_signals(source, max_time).expect("simulasi");
    sigs.into_iter()
        .map(|(name, lv)| (name, lv.to_u64()))
        .collect()
}

/// Testbench counter 8-bit.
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
fn asic_preset_no_longer_errors() {
    // Sebelum phase 7: `arch_for("asic")` → None → mivon synth --preset asic
    // gagal. Setelah phase 7: back-end ASIC tersedia.
    assert!(
        mivon_tech::arch_for("asic").is_some(),
        "preset asic harus punya back-end"
    );
    assert!(
        mivon_tech::arch_for("custom").is_none(),
        "custom masih menyusul"
    );
}

#[test]
fn asic_tech_map_counter_dag_no_skip() {
    let rtl = example("counter.sv");
    let res = rtl_to_asic_netlist(&rtl);
    assert!(
        res.skipped.is_empty(),
        "tech map ASIC tidak boleh skip: {:?}",
        res.skipped
    );
    let check = mivon_netlist::verify_dag(&res.netlist);
    assert!(check.ok, "netlist ASIC harus DAG bersih: {:?}", check);
    // ASIC: 2-input gate, tanpa carry chain.
    assert_eq!(res.carry4_count, 0, "ASIC tanpa CARRY4");
    assert_eq!(res.ff_count, 8, "counter 8-bit → 8 FF bit");
    assert!(res.lut_count > 0, "ASIC menghasilkan gate LUT1/LUT2");
}

#[test]
fn asic_mapped_counter_sim_equals_rtl() {
    let rtl = example("counter.sv");
    let res = rtl_to_asic_netlist(&rtl);
    let netlist_v = mivon_netlist::emit_verilog(&res.netlist);
    let check = mivon_netlist::verify_dag(&res.netlist);
    assert!(check.ok, "DAG: {:?}", check);

    let rtl_sim = sim_final(&format!("{rtl}\n{TB_COUNTER}"), 310);
    let net_sim = sim_final(&format!("{netlist_v}\n{TB_COUNTER}"), 310);

    let rtl_count = rtl_sim.get("count").expect("count di RTL");
    let net_count = net_sim.get("count").expect("count di netlist ASIC");
    assert_eq!(
        net_count, rtl_count,
        "count netlist ASIC != count RTL — netlist={net_count} rtl={rtl_count}"
    );
    assert_eq!(*rtl_count, 30, "30 hitungan setelah reset");
}

#[test]
fn asic_tech_map_is_deterministic() {
    let rtl = example("counter.sv");
    let a = rtl_to_asic_netlist(&rtl);
    let b = rtl_to_asic_netlist(&rtl);
    // Netlist (cell/nets) harus identik antar run.
    assert_eq!(
        format!("{a:?}"),
        format!("{b:?}"),
        "netlist ASIC harus deterministik"
    );
}
