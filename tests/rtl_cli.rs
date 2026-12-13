//! E2E: `mivon rtl inspect/validate` (doc/emulator/09-cli.md).
//!
//! Inspect memakai jalur MHIR yang sudah ada; validate hanya parse+elaborate.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_mivon")
}

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "mivon_rtl_it_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("buat direktori sandbox");
        std::fs::create_dir_all(dir.join(".mivon")).expect("marker .mivon");
        Sandbox { dir }
    }

    fn write(&self, name: &str, src: &str) -> String {
        let path = self.dir.join(name);
        std::fs::write(&path, src).expect("tulis fixture");
        path.to_string_lossy().into_owned()
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(bin())
            .args(args)
            .current_dir(&self.dir)
            .env("MIVON_NODE_CACHE_DIR", self.dir.join("node_cache"))
            .output()
            .expect("jalankan binary mivon");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const SOC: &str = r#"
module soc(input logic clk, input logic rst, output logic [7:0] q);
  logic [7:0] mem [0:15];
  always_ff @(posedge clk) begin
    if (rst) q <= 8'h00;
    else q <= mem[0];
  end
endmodule
"#;

#[test]
fn inspect_prints_mhir_and_memory_map() {
    let sb = Sandbox::new("inspect");
    let top = sb.write("soc.sv", SOC);

    let (code, out, err) = sb.run(&["rtl", "inspect", &top, "--top", "soc"]);
    assert_eq!(code, 0, "inspect gagal:\n{}\n{}", out, err);
    assert!(out.contains("MHIR"), "output MHIR:\n{}", out);
    assert!(out.contains("top: soc"), "top harus soc:\n{}", out);

    let (code, out, err) = sb.run(&["rtl", "inspect", &top, "--top", "soc", "--memory-map"]);
    assert_eq!(code, 0, "inspect --memory-map gagal:\n{}\n{}", out, err);
    assert!(out.contains("Memory map"), "output map:\n{}", out);
    assert!(!out.contains("MHIR —"), "mode map saja:\n{}", out);
}

#[test]
fn validate_json_reports_top_and_modules() {
    let sb = Sandbox::new("validate");
    let top = sb.write("soc.sv", SOC);

    let (code, out, err) = sb.run(&["rtl", "validate", &top, "--top", "soc", "--json"]);
    assert_eq!(code, 0, "validate gagal:\n{}\n{}", out, err);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("JSON valid");
    assert_eq!(v["valid"], true);
    assert_eq!(v["top"], "soc");
    assert!(
        v["modules"].as_u64().unwrap_or(0) >= 1,
        "modules: {}",
        v["modules"]
    );
}

#[test]
fn validate_invalid_rtl_fails() {
    let sb = Sandbox::new("bad");
    let bad = sb.write("bad.sv", "module bad( ;\n");
    let (code, out, err) = sb.run(&["rtl", "validate", &bad]);
    assert_ne!(code, 0, "RTL invalid harus gagal:\n{}\n{}", out, err);
}
