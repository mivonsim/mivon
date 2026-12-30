//! E2E regresi elaborasi parameter (stage `elab_params` dari `mod.rs`).
//! Cakupan: override parameter instance via `#()` yang mengubah sinyal
//! diamati, semua melalui `simulate_signals`.

use super::*;

/// Child: param W mengontrol nilai output yang diamati langsung.
const CHILD: &str = r#"
module child #(parameter W = 4);
  logic [15:0] val;
  assign val = W;
endmodule
"#;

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

/// Override parameter instance via `#(.W(8))` — u1 beda dari u0 default.
#[test]
fn elab_params_instance_override_changes_signal() {
    let source = format!(
        "{CHILD}
module top;
  child u0();
  child u1 #(.W(8));
  initial #1 $finish;
endmodule
"
    );
    let sigs = sim(&source, 5);
    assert_eq!(get_u64(&sigs, "u0.val"), 4, "u0 tetap default W=4");
    assert_eq!(get_u64(&sigs, "u1.val"), 8, "u1 di-override #(.W(8)) → 8");
}

/// Override parameter instance bernilai berbeda dari default.
#[test]
fn elab_params_param_value_override() {
    let source = format!(
        "{CHILD}
module top;
  child #(.W(6)) u1();
  initial #1 $finish;
endmodule
"
    );
    let sigs = sim(&source, 5);
    assert_eq!(get_u64(&sigs, "u1.val"), 6, "u1 val=W=6");
}
