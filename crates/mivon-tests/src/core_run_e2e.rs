//! E2E regresi engine simulasi inti (stage `core` dari `simulator/engine/core.rs`).
//! Cakupan: jalankan simulasi lengkap lewat `run()` (event loop, penjadwalan
//! proses, dan evaluasi) melalui `simulate_signals`.

use super::*;

fn sim(source: &str, max_time: u64) -> Vec<(String, mivon_ir::LogicVec)> {
    simulate_signals(source, max_time).unwrap_or_else(|e| panic!("sim gagal: {e}\n{source}"))
}

fn get_u64(sigs: &[(String, mivon_ir::LogicVec)], name: &str) -> u64 {
    sigs.iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("signal tidak ada: {name}"))
        .1
        .to_u64()
}

/// Simulasi dengan clock + counter sekuensial — melintasi run loop, event
/// scheduling, dan evaluasi proses sequential setiap posedge.
#[test]
fn core_run_clocked_counter() {
    let source = r#"
module tb;
  logic clk;
  logic [7:0] cnt;
  initial begin
    clk = 0; cnt = 0;
    repeat (20) #5 clk = ~clk;
    #1 $finish;
  end
  always_ff @(posedge clk) cnt <= cnt + 8'd1;
endmodule
"#;
    let sigs = sim(source, 150);
    // 20 toggles = 10 posedge → cnt = 10
    assert_eq!(get_u64(&sigs, "cnt"), 10, "cnt=10 setelah 10 posedge");
}

/// Proses kombinasial reaktif menanggapi perubahan sinyal saat evaluasi.
#[test]
fn core_run_comb_reactive() {
    let source = r#"
module tb;
  logic [7:0] a, b, sum;
  initial begin
    a = 8'd7; b = 8'd5;
    #1 $finish;
  end
  assign sum = a + b;
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "sum"), 12, "sum = a + b = 12");
}
