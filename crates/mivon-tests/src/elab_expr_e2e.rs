//! E2E regresi elaborasi ekspresi (stage `expr` dari `elaborator/expr.rs`).
//! Cakupan: ekspresi biner, unary, dan pemanggilan fungsi sistem — semua
//! melalui `simulate_signals` sehingga melintasi tahap elaborasi ekspresi.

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

/// Ekspresi biner `a + b` dan `a - b` dievaluasi pada elaborasi ekspresi.
#[test]
fn elab_expr_binary_arithmetic() {
    let source = r#"
module tb;
  logic [7:0] a, b, sum, diff;
  initial begin
    a = 8'd10;
    b = 8'd3;
    sum = a + b;
    diff = a - b;
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "sum"), 13, "a+b=13");
    assert_eq!(get_u64(&sigs, "diff"), 7, "a-b=7");
}

/// Ekspresi unary `-a` (negasi) dievaluasi dengan benar.
#[test]
fn elab_expr_unary_negate() {
    let source = r#"
module tb;
  logic signed [7:0] a, neg;
  initial begin
    a = 8'sd5;
    neg = -a;
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(
        get_u64(&sigs, "neg"),
        (!5u64 + 1) & 0xFF,
        "-a = two's complement of 5"
    );
}

/// Pemanggilan fungsi sistem `$clog2` dievaluasi saat elaborasi ekspresi.
#[test]
fn elab_expr_sysfunc_clog2() {
    let source = r#"
module tb;
  logic [7:0] n;
  initial begin
    n = $clog2(64);
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "n"), 6, "$clog2(64) = 6");
}

/// Pemanggilan fungsi sistem `$bits` pada sinyal dievaluasi saat elaborasi.
#[test]
fn elab_expr_sysfunc_bits() {
    let source = r#"
module tb;
  logic [15:0] vec;
  logic [7:0] b;
  initial begin
    b = $bits(vec);
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "b"), 16, "$bits(vec[15:0]) = 16");
}
