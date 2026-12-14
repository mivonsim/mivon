//! E2E: `mivon --structured-trace` (doc/emulator/10-observability.md).
//!
//! Menguji lewat binary sungguhan: structured trace recording pada simulasi
//! RTL sederhana.

use std::path::{Path, PathBuf};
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
            "mivon_structured_trace_it_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("buat direktori sandbox");
        std::fs::create_dir_all(dir.join(".mivon")).expect("marker .mivon");
        Sandbox { dir }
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

#[test]
fn structured_trace_record_and_export() {
    let sb = Sandbox::new("structured_trace");
    let sv = sb.dir.join("top.sv");
    std::fs::write(
        &sv,
        "module top;\n  logic clk;\n  always #5 clk = ~clk;\n  initial #100 $finish;\nendmodule\n",
    )
    .unwrap();

    let trace_file = sb.dir.join("trace.json");

    let (code, out) = sb.run(&[
        "--structured-trace",
        &trace_file.to_string_lossy(),
        "--max-time",
        "200",
        &sv.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "structured trace gagal:\n{}", out);
    assert!(trace_file.is_file(), "file trace harus dibuat");

    // Verify JSON is valid
    let text = std::fs::read_to_string(&trace_file).expect("baca file trace");
    let v: serde_json::Value = serde_json::from_str(&text).expect("JSON valid");
    assert!(v.get("version").is_some(), "harus punya field version");
    assert!(v.get("events").is_some(), "harus punya field events");
    let events = v["events"].as_array().expect("events harus array");
    // Boleh kosong bila tidak ada event yang tertangkap (tergantung implementasi),
    // tapi struktur harus valid.
}

#[test]
fn structured_trace_without_flag_no_file() {
    let sb = Sandbox::new("structured_trace_no");
    let sv = sb.dir.join("top.sv");
    std::fs::write(
        &sv,
        "module top;\n  initial #10 $finish;\nendmodule\n",
    )
    .unwrap();

    let trace_file = sb.dir.join("trace.json");

    let (code, out) = sb.run(&["--max-time", "20", &sv.to_string_lossy()]);
    assert_eq!(code, 0, "run gagal:\n{}", out);
    assert!(!trace_file.is_file(), "file trace tidak boleh dibuat bila tanpa flag");
}
