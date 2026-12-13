//! E2E: `mivon benchmark run` (doc/emulator/09-cli.md).
//!
//! Menguji lewat binary sungguhan: benchmark elaborasi + simulasi pada
//! file RTL sederhana.

use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_mivon")
}

struct Sandbox {
    dir: std::path::PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "mivon_bench_it_{}_{}_{:?}",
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

    fn run(&self, args: &[&str]) -> (i32, String) {
        let out = Command::new(bin())
            .args(args)
            .current_dir(&self.dir)
            .env("MIVON_NODE_CACHE_DIR", self.dir.join("node_cache"))
            .output()
            .expect("jalankan binary mivon");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.code().unwrap_or(-1), text)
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
fn benchmark_run_reports_metrics() {
    let sb = Sandbox::new("bench");
    let top = sb.write("soc.sv", SOC);

    let (code, out) = sb.run(&[
        "benchmark",
        "run",
        &top,
    ]);
    assert_eq!(code, 0, "benchmark run gagal:\n{}", out);
    assert!(out.contains("benchmark:"), "output:\n{}", out);
    assert!(out.contains("modules:"), "modules:\n{}", out);
    assert!(out.contains("signals:"), "signals:\n{}", out);
    assert!(out.contains("elaborate (best):"), "elaborate:\n{}", out);
    assert!(out.contains("runs:"), "runs:\n{}", out);
}

#[test]
fn benchmark_run_json_output() {
    let sb = Sandbox::new("bench_json");
    let top = sb.write("soc.sv", SOC);

    let (code, out) = sb.run(&[
        "benchmark",
        "run",
        &top,
        "--json",
    ]);
    assert_eq!(code, 0, "benchmark run --json gagal:\n{}", out);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("JSON valid");
    assert_eq!(v["modules"].as_u64().unwrap_or(0), 1);
    assert!(v["signals"].as_u64().unwrap_or(0) > 0);
    assert!(v["elab_us"].as_u64().unwrap_or(0) > 0);
}

#[test]
fn benchmark_run_missing_file_errors() {
    let sb = Sandbox::new("bench_missing");
    let (code, out) = sb.run(&[
        "benchmark",
        "run",
        "tidak-ada.sv",
    ]);
    assert_ne!(code, 0, "file tidak ada harus gagal:\n{}", out);
}
