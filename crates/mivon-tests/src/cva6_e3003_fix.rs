//! Test untuk E3003: Division by zero dalam konstanta dan parameter not found.
//! Referensi: SYN-5, E3003.

use mivon_api::tools::synth::SynthArgs;

#[test]
fn e3003_division_by_zero_in_constant() {
    // Test case: division by zero dalam konstanta harus menghasilkan E3003
    let rtl = r#"
module top();
    localparam DIV = 1 / 0;  // division by zero
    logic out;
    assign out = DIV;
endmodule
"#;

    let dir = std::env::temp_dir().join("mivon_e3003_div_test");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("div_by_zero.sv");
    std::fs::write(&rtl_path, rtl).expect("tulis file RTL");

    let args = SynthArgs {
        targets: &[rtl_path.to_string_lossy().to_string()],
        incdirs: &[],
        defines: &[],
        top: Some("top"),
        output: None,
        check_only: true,
        device: "generic".to_string(),
        preset: "fpga".to_string(),
        lib: None,
        emit_mvnet: false,
        dump_sir: false,
        dump_sir_opt: false,
        dump_netlist: false,
        emit_netlist: false,
        tech_map: false,
        report_util: None,
        constraint: None,
        timing: false,
        fsm_report: false,
        equiv: false,
        incremental: false,
        power: false,
        quiet: true,
    };

    // Harus gagal dengan E3003 (division by zero)
    let result = mivon_api::tools::synth::run(&args);
    assert!(
        result.is_err(),
        "division by zero dalam konstanta harus gagal dengan E3003"
    );
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("division by zero") || err_msg.contains("E3003"),
        "pesan error harus menyebut division by zero: {err_msg}"
    );
}

#[test]
fn e3003_parameter_not_found_in_context() {
    // Test case: parameter yang tidak didefinisikan digunakan dalam konteks
    // konstanta harus menghasilkan E3003
    let rtl = r#"
module top();
    localparam X = UNDEFINED_PARAM + 1;
    logic out;
    assign out = X;
endmodule
"#;

    let dir = std::env::temp_dir().join("mivon_e3003_param_test");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("param_not_found.sv");
    std::fs::write(&rtl_path, rtl).expect("tulis file RTL");

    let args = SynthArgs {
        targets: &[rtl_path.to_string_lossy().to_string()],
        incdirs: &[],
        defines: &[],
        top: Some("top"),
        output: None,
        check_only: true,
        device: "generic".to_string(),
        preset: "fpga".to_string(),
        lib: None,
        emit_mvnet: false,
        dump_sir: false,
        dump_sir_opt: false,
        dump_netlist: false,
        emit_netlist: false,
        tech_map: false,
        report_util: None,
        constraint: None,
        timing: false,
        fsm_report: false,
        equiv: false,
        incremental: false,
        power: false,
        quiet: true,
    };

    // Harus gagal dengan E3003 (parameter not found)
    let result = mivon_api::tools::synth::run(&args);
    assert!(
        result.is_err(),
        "parameter not found dalam konstanta harus gagal dengan E3003"
    );
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("not found") || err_msg.contains("E3003"),
        "pesan error harus menyebut parameter not found: {err_msg}"
    );
}

#[test]
fn e3003_valid_constant_division() {
    // Test case: division by non-zero dalam konstanta harus berhasil
    let rtl = r#"
module top();
    localparam DIV = 10 / 2;  // valid
    logic out;
    assign out = DIV[0];
endmodule
"#;

    let dir = std::env::temp_dir().join("mivon_e3003_valid_test");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("valid_div.sv");
    std::fs::write(&rtl_path, rtl).expect("tulis file RTL");

    let args = SynthArgs {
        targets: &[rtl_path.to_string_lossy().to_string()],
        incdirs: &[],
        defines: &[],
        top: Some("top"),
        output: None,
        check_only: true,
        device: "generic".to_string(),
        preset: "fpga".to_string(),
        lib: None,
        emit_mvnet: false,
        dump_sir: false,
        dump_sir_opt: false,
        dump_netlist: false,
        emit_netlist: false,
        tech_map: false,
        report_util: None,
        constraint: None,
        timing: false,
        fsm_report: false,
        equiv: false,
        incremental: false,
        power: false,
        quiet: true,
    };

    // Harus berhasil
    mivon_api::tools::synth::run(&args)
        .expect("division by non-zero dalam konstanta harus berhasil");
}
