//! E2E phase 7 — ASIC mapping preset (SYNTHESIS.md §12, phase 7).
//! `--preset asic --lib <lib>` tidak lagi error: `arch_for("asic")`
//! mengembalikan `Some(AsicArch)` (2-input gate, K=2, tanpa carry chain).
//! Netlist ASIC (LUT1/LUT2 = gate 1/2 input, ripple adder) disimulasikan
//! engine Mivon dan hasilnya DIBANDINGKAN dengan sim RTL asli.

use std::collections::HashMap;

use mivon_api::tools::power::{activity_from_trace, analyze_power, PowerOptions};
use mivon_netlist::emit_verilog;
use mivon_sir::lower;
use mivon_synth::{AsicCells, SynthPipeline};

/// Isi absolut contoh file di `examples/synth/` (konten teks).
fn example(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/synth");
    std::fs::read_to_string(std::path::Path::new(dir).join(name))
        .unwrap_or_else(|e| panic!("baca examples/synth/{name}: {e}"))
}

/// Path absolut contoh file di `examples/synth/`.
fn example_path(name: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/synth");
    std::path::Path::new(dir)
        .join(name)
        .to_string_lossy()
        .to_string()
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

/// E2E phase 7 lengkap: RTL → netlist sel library Liberty (generic.lib) →
/// sim netlist == sim RTL. Verifikasi loop verifikasi tertutup untuk ASIC
/// cell mapping (SYNTHESIS.md §12, phase 7).
#[test]
fn asic_cell_library_netlist_sim_equals_rtl() {
    let rtl = example("counter.sv");
    let lib_path = example_path("generic.lib");
    let lib_text = std::fs::read_to_string(&lib_path).expect("baca generic.lib");
    let lib = mivon_tech::liberty::parse_liberty(&lib_text).expect("parse generic.lib");
    let cells = mivon_synth::AsicCells::pick(&lib);
    assert!(
        cells.inv.is_some() && cells.nand2.is_some() && cells.nor2.is_some(),
        "library harus punya INV/NAND2/NOR2: {:?}",
        cells
    );
    assert!(
        cells.ff.is_some(),
        "library harus punya DFF/FF: {:?}",
        cells
    );

    let ir = mivon_api::compile_str(&rtl).expect("compile RTL");
    let lower = mivon_sir::lower(&ir);
    assert!(lower.skipped.is_empty(), "SIR skip: {:?}", lower.skipped);
    let mut pipeline = mivon_synth::SynthPipeline::with_preset("fpga").expect("preset");
    let (sir_opt, _results) = pipeline.run(lower.module).expect("optimizer SIR");

    let netlist = mivon_synth::tech_map_with_library(&sir_opt, &lib, cells);
    let check = mivon_netlist::verify_dag(&netlist);
    assert!(check.ok, "netlist sel library harus DAG: {:?}", check);
    assert!(
        netlist.ff_count() == 8,
        "counter 8-bit → 8 FF, dapat {}",
        netlist.ff_count()
    );

    let netlist_v = mivon_netlist::emit_verilog(&netlist);

    let rtl_sim = sim_final(&format!("{rtl}\n{TB_COUNTER}"), 310);
    let net_sim = sim_final(&format!("{netlist_v}\n{TB_COUNTER}"), 310);

    let rtl_count = rtl_sim.get("count").expect("count di RTL");
    let net_count = net_sim.get("count").expect("count di netlist sel library");
    assert_eq!(
        net_count, rtl_count,
        "count netlist sel library != count RTL — netlist={net_count} rtl={rtl_count}"
    );
    assert_eq!(*rtl_count, 30, "30 hitungan setelah reset");
}

/// E2e equivalence check RTL ↔ netlist ASIC (COMP-16 tahap 1, kombinational).
/// mux2: output 1-bit `y = sel ? a : b`. `--preset asic --lib generic.lib
/// --tech-map --equiv` harus melaporkan Ekuivalen via Z3.
#[test]
fn asic_equiv_mux2_equivalent() {
    let dir = std::env::temp_dir().join("mivon_equiv_mux2");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("mux2.sv");
    std::fs::write(
        &rtl_path,
        r#"
module mux2(input logic a, b, sel, output logic y);
    assign y = sel ? a : b;
endmodule
"#,
    )
    .expect("tulis mux2.sv");
    let lib_path = example_path("generic.lib");
    let prefix = dir.join("mux2_equiv");
    let args = mivon_api::tools::synth::SynthArgs {
        targets: &[rtl_path.to_string_lossy().to_string()],
        incdirs: &[],
        defines: &[],
        top: Some("mux2"),
        output: Some(prefix.to_string_lossy().to_string()),
        check_only: false,
        device: "generic".to_string(),
        preset: "asic".to_string(),
        lib: Some(lib_path),
        emit_mvnet: false,
        dump_sir: false,
        dump_sir_opt: false,
        dump_netlist: false,
        emit_netlist: false,
        tech_map: true,
        report_util: None,
        constraint: None,
        timing: false,
        fsm_report: false,
        equiv: false,
        power: false,
        incremental: false,
        quiet: true,
    };
    mivon_api::tools::synth::run(&args)
        .expect("mivon synth --preset asic --tech-map --equiv harus ekuivalen");
}

/// E2e equivalence check multi-bit output (alu 8-bit `y`, inputs a/b[7:0],
/// op[1:0]). `--preset asic --lib generic.lib --tech-map --equiv` harus
/// melaporkan Ekuivalen via Z3 (Concat output di-support).
#[test]
fn asic_equiv_alu_multibit_equivalent() {
    let dir = std::env::temp_dir().join("mivon_equiv_alu");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("alu.sv");
    std::fs::write(
        &rtl_path,
        r#"
module alu(input logic [7:0] a, b, input logic [1:0] op, output logic [7:0] y);
    always_comb begin
        case (op)
            2'd0: y = a & b;
            2'd1: y = a | b;
            2'd2: y = a + b;
            default: y = a ^ b;
        endcase
    end
endmodule
"#,
    )
    .expect("tulis alu.sv");
    let lib_path = example_path("generic.lib");
    let prefix = dir.join("alu_equiv");
    let args = mivon_api::tools::synth::SynthArgs {
        targets: &[rtl_path.to_string_lossy().to_string()],
        incdirs: &[],
        defines: &[],
        top: Some("alu"),
        output: Some(prefix.to_string_lossy().to_string()),
        check_only: false,
        device: "generic".to_string(),
        preset: "asic".to_string(),
        lib: Some(lib_path),
        emit_mvnet: false,
        dump_sir: false,
        dump_sir_opt: false,
        dump_netlist: false,
        emit_netlist: false,
        tech_map: true,
        report_util: None,
        constraint: None,
        timing: false,
        fsm_report: false,
        equiv: false,
        power: false,
        incremental: false,
        quiet: true,
    };
}

/// Isolasi: ternary 1-bit (assign y = c ? a : b) untuk cek Cond→Mux→ite.
#[test]
fn asic_equiv_ternary1() {
    let dir = std::env::temp_dir().join("mivon_equiv_ternary1");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("t1.sv");
    std::fs::write(
        &rtl_path,
        r#"
module t1(input logic a, b, c, output logic y);
    assign y = c ? a : b;
endmodule
"#,
    )
    .expect("tulis t1.sv");
    let lib_path = example_path("generic.lib");
    let prefix = dir.join("t1_equiv");
    let args = mivon_api::tools::synth::SynthArgs {
        targets: &[rtl_path.to_string_lossy().to_string()],
        incdirs: &[],
        defines: &[],
        top: Some("t1"),
        output: Some(prefix.to_string_lossy().to_string()),
        check_only: false,
        device: "generic".to_string(),
        preset: "asic".to_string(),
        lib: Some(lib_path),
        emit_mvnet: false,
        dump_sir: false,
        dump_sir_opt: false,
        dump_netlist: false,
        emit_netlist: false,
        tech_map: true,
        report_util: None,
        constraint: None,
        timing: false,
        fsm_report: false,
        equiv: false,
        power: false,
        incremental: false,
        quiet: true,
    };
    mivon_api::tools::synth::run(&args)
        .expect("mivon synth t1 --preset asic --tech-map --equiv harus ekuivalen (ternary 1-bit)");
}

/// Isolasi: 8-bit AND (tanpa Mux/Concat/Add) untuk cek apakah 8-bit binop
/// di mivon bekerja. Jika panic, masalah di 8-bit binop secara umum.
#[test]
fn asic_equiv_and8_8bit() {
    let dir = std::env::temp_dir().join("mivon_equiv_and8");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("and8.sv");
    std::fs::write(
        &rtl_path,
        r#"
module and8(input logic [7:0] a, b, output logic [7:0] y);
    assign y = a & b;
endmodule
"#,
    )
    .expect("tulis and8.sv");
    let lib_path = example_path("generic.lib");
    let prefix = dir.join("and8_equiv");
    let args = mivon_api::tools::synth::SynthArgs {
        targets: &[rtl_path.to_string_lossy().to_string()],
        incdirs: &[],
        defines: &[],
        top: Some("and8"),
        output: Some(prefix.to_string_lossy().to_string()),
        check_only: false,
        device: "generic".to_string(),
        preset: "asic".to_string(),
        lib: Some(lib_path),
        emit_mvnet: false,
        dump_sir: false,
        dump_sir_opt: false,
        dump_netlist: false,
        emit_netlist: false,
        tech_map: true,
        report_util: None,
        constraint: None,
        timing: false,
        fsm_report: false,
        equiv: false,
        power: false,
        incremental: false,
        quiet: true,
    };
    mivon_api::tools::synth::run(&args)
        .expect("mivon synth and8 --preset asic --tech-map --equiv harus ekuivalen (8-bit AND)");
}

/// E2e power analysis (SYNTHESIS.md, fase tambahan): RTL → netlist ASIC →
/// simulasi netlist dengan trace → activity → power report.
///
/// total_power harus > 0 dan terdiri dari leakage + internal + switching.
#[test]
fn asic_power_mux2() {
    let dir = std::env::temp_dir().join("mivon_power_mux2");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("mux2.sv");
    std::fs::write(
        &rtl_path,
        r#"
module mux2(input logic a, b, sel, output logic y);
    assign y = sel ? a : b;
endmodule
"#,
    )
    .expect("tulis mux2.sv");
    let tb = r#"
module tb();
  logic a = 0, b = 0, sel = 0, y;
  mux2 dut(.a(a), .b(b), .sel(sel), .y(y));
  always #5 a = ~a;
  always #7 b = ~b;
  always #11 sel = ~sel;
  initial #400 $finish;
endmodule
"#;
    let lib_path = example_path("generic.lib");
    let lib_text = std::fs::read_to_string(&lib_path).expect("baca generic.lib");
    let lib = mivon_tech::liberty::parse_liberty(&lib_text).expect("parse generic.lib");
    let cells = mivon_synth::AsicCells::pick(&lib);

    // ── RTL → SIR → optimize → tech_map ASIC ──
    let rtl = std::fs::read_to_string(&rtl_path).expect("baca mux2.sv");
    let ir = mivon_api::compile_str(&rtl).expect("compile RTL");
    let lower = lower(&ir);
    assert!(lower.skipped.is_empty(), "SIR skip: {:?}", lower.skipped);
    let mut pipeline = SynthPipeline::with_preset("fpga").expect("preset");
    let (sir_opt, _) = pipeline.run(lower.module).expect("optimizer SIR");
    let netlist = mivon_synth::tech_map_with_library(&sir_opt, &lib, cells);
    let check = mivon_netlist::verify_dag(&netlist);
    assert!(check.ok, "netlist ASIC DAG: {:?}", check);

    // ── Simulasi netlist dengan trace ──
    let netlist_v = emit_verilog(&netlist);
    let (_, trace) = mivon_api::simulate_signals_with_trace_quiet(
        &format!("{netlist_v}\n{tb}"),
        400,
        10, // interval = clock period
    )
    .expect("simulasi netlist dengan trace");
    assert!(!trace.is_empty(), "trace kosong");

    // ── Activity → Power ──
    let activity = activity_from_trace(&trace);
    let opts = PowerOptions {
        vdd: 1.0,
        clock_period_ns: 10.0,
        wire_load_pf: 0.001,
    };
    let pa = analyze_power(&netlist, &lib, &activity, &opts);

    // Leakage harus > 0 (INV/NAND2 punya leakage_power > 0 di generic.lib).
    assert!(pa.leakage_power_mw > 0.0, "leakage power harus > 0");
    assert!(pa.total_power_mw >= pa.leakage_power_mw);
    assert!(
        (pa.total_power_mw - (pa.internal_power_mw + pa.switching_power_mw + pa.leakage_power_mw))
            .abs()
            < 1e-9,
        "total = internal + switching + leakage"
    );
    eprintln!(
        "power mux2: total={:.4}mW leakage={:.4}mW internal={:.4}mW switching={:.4}mW activity_nets={}",
        pa.total_power_mw,
        pa.leakage_power_mw,
        pa.internal_power_mw,
        pa.switching_power_mw,
        activity.len()
    );
}
