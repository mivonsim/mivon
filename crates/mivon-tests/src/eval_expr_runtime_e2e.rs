//! E2E regresi evaluasi ekspresi runtime (stage `eval/expr.rs`).
//! Cakupan: ekspresi biner, unary, dan fungsi sistem dievaluasi pada waktu
//! eksekusi (bukan hanya waktu elaborasi).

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

/// Ekspresi biner dievaluasi pada runtime setiap siklus.
#[test]
fn eval_expr_runtime_binary() {
    let source = r#"
module tb;
  logic [7:0] a, b, r;
  initial begin
    a = 8'd15;
    b = 8'd4;
    r = a * b;
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "r"), 60, "a*b=60");
}

/// Ekspresi unary bitwise NOT pada runtime.
#[test]
fn eval_expr_runtime_unary() {
    let source = r#"
module tb;
  logic [7:0] a, r;
  initial begin
    a = 8'h0F;
    r = ~a;
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "r"), 0xF0, "~0x0F = 0xF0");
}

/// Fungsi sistem $clog2 dievaluasi pada runtime.
#[test]
fn eval_expr_runtime_sysfunc() {
    let source = r#"
module tb;
  logic [7:0] n;
  initial begin
    n = $clog2(16);
    #1 $finish;
  end
endmodule
"#;
    let sigs = sim(source, 5);
    assert_eq!(get_u64(&sigs, "n"), 4, "$clog2(16) = 4");
}
