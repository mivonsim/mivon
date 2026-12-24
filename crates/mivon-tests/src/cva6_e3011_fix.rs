//! Test untuk E3011: Duplicate instance detection untuk generate for loop.
//! Setiap iterasi generate for loop memiliki scope tersendiri, jadi instance
//! dengan nama yang sama di iterasi berbeda adalah LEGAL di SystemVerilog.
//! Referensi: LRM §23.3.2.

use mivon_api::tools::synth::SynthArgs;

#[test]
fn e3011_generate_for_loop_duplicate_instance_ok() {
    // Test case: generate for loop dengan instance yang sama di setiap iterasi
    // Harus TIDAK menghasilkan E3011 karena setiap iterasi memiliki scope tersendiri
    let rtl = r#"
module top();
    genvar i;
    generate
        for (i = 0; i < 4; i = i + 1) begin : gen_loop
            buf u_buf (.y(out[i]), .a(in[i]));
        end
    endgenerate
    logic [3:0] in, out;
endmodule
"#;

    let dir = std::env::temp_dir().join("mivon_e3011_test");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("gen_for_test.sv");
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

    // Harus berhasil tanpa E3011
    mivon_api::tools::synth::run(&args)
        .expect("generate for loop dengan instance yang sama di setiap iterasi harus berhasil");
}

#[test]
fn e3011_duplicate_instance_same_scope_rejected() {
    // Test case: dua instance dengan nama yang sama di scope yang sama
    // Harus menghasilkan E3011
    let rtl = r#"
module top();
    logic a, y1, y2;
    and u_buf (y1, a, a);
    and u_buf (y2, a, a);
endmodule
"#;

    let dir = std::env::temp_dir().join("mivon_e3011_dup_test");
    std::fs::create_dir_all(&dir).ok();
    let rtl_path = dir.join("dup_test.sv");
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

    // Harus gagal dengan E3011
    let result = mivon_api::tools::synth::run(&args);
    assert!(
        result.is_err(),
        "duplicate instance dalam scope yang sama harus gagal dengan E3011"
    );
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("sudah dideklarasikan") || err_msg.contains("E3011"),
        "pesan error harus menyebut duplikasi instance: {err_msg}"
    );
}
