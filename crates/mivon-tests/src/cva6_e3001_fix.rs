//! Test untuk E3001: Module not found handling yang graceful.
//! Referensi: SYN-5, E3001.

use mivon_api::tools::synth::SynthArgs;

#[test]
fn e3001_module_not_found() {
    // Test case: instantiate module yang tidak ada harus menghasilkan E3001
    let rtl = r#"
module top();
    nonexistent_module u_inst (.a(a), .b(b));
    logic a, b;
endmodule
"#;

    let dir = std::env::temp_dir().join("mivon_e3001_test");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("module_not_found.sv");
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

    // Harus gagal dengan E3001 (module not found)
    let result = mivon_api::tools::synth::run(&args);
    assert!(result.is_err(), "module not found harus gagal dengan E3001");
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("not found") || err_msg.contains("E3001"),
        "pesan error harus menyebut module not found: {err_msg}"
    );
}

#[test]
fn e3001_valid_module_instantiation() {
    // Test case: instantiate module yang ada harus berhasil
    let rtl = r#"
module sub_module(input logic a, output logic b);
    assign b = a;
endmodule

module top();
    logic a, b;
    sub_module u_sub (.a(a), .b(b));
endmodule
"#;

    let dir = std::env::temp_dir().join("mivon_e3001_valid_test");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("valid_module.sv");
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
    mivon_api::tools::synth::run(&args).expect("module instantiation yang valid harus berhasil");
}
