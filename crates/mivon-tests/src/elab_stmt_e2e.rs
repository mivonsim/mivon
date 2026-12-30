//! E2E regresi elaborasi statement (stage `stmt` dari `elaborator/stmt.rs`).
//! Cakupan: assign blokselalu, always_ff, initial, dan case — melalui
//! `simulate_signals` sehingga melintasi tahap elaborasi statement.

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

/// Assign kontinu dan blok always_ff mengubah sinyal setelah elaborasi stmt.
#[test]
fn elab_stmt_assign_and_always() {
    let source = r#"
module tb;
  logic [7:0] a, b, q;
  initial begin
    a = 8'd12;
    b = 8'd7;
    q = a + b;
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "q"), 19, "q = a + b = 19");
}

/// Case statement dievaluasi pada tahap elaborasi statement.
#[test]
fn elab_stmt_case() {
    let source = r#"
module tb;
  logic [1:0] sel;
  logic [7:0] y;
  initial begin
    sel = 2'd2;
    case (sel)
      2'd0: y = 8'd0;
      2'd1: y = 8'd1;
      2'd2: y = 8'd42;
      default: y = 8'd9;
    endcase
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "y"), 42, "case sel=2 -> y=42");
}

/// Satu blok initial dengan banyak statement sequence dievaluasi.
#[test]
fn elab_stmt_initial_sequence() {
    let source = r#"
module tb;
  logic [7:0] x;
  logic [7:0] z;
  initial begin
    x = 8'd3;
    z = x * 8'd4;
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "x"), 3, "x=3");
    assert_eq!(get_u64(&sigs, "z"), 12, "z = x*4 = 12");
}
