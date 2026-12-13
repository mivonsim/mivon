//! E2E: `mivon --system-profiler` (doc/emulator/10-observability.md).
//!
//! Menguji lewat binary sungguhan: system profiler melacak siklus per
//! komponen, akses memori, utilisasi device, dan hot path.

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
            "mivon_sysprof_it_{}_{}_{:?}",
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
fn system_profiler_output() {
    let sb = Sandbox::new("sysprof");
    let sv = sb.dir.join("top.sv");
    std::fs::write(
        &sv,
        "module top;\n  logic clk;\n  always #5 clk = ~clk;\n  initial #100 $finish;\nendmodule\n",
    )
    .unwrap();

    let (code, out) = sb.run(&[
        "--system-profiler",
        "--max-time",
        "200",
        &sv.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "system profiler gagal:\n{}", out);
    assert!(out.contains("System Profiler"), "output profiler:\n{}", out);
    assert!(out.contains("Per-component"), "per-component:\n{}", out);
    assert!(out.contains("Memory access"), "memory access:\n{}", out);
    assert!(out.contains("Hot path breakdown"), "hot path:\n{}", out);
}

#[test]
fn system_profiler_without_flag_no_output() {
    let sb = Sandbox::new("sysprof_no");
    let sv = sb.dir.join("top.sv");
    std::fs::write(&sv, "module top;\n  initial #10 $finish;\nendmodule\n").unwrap();

    let (code, out) = sb.run(&["--max-time", "20", &sv.to_string_lossy()]);
    assert_eq!(code, 0, "run gagal:\n{}", out);
    assert!(
        !out.contains("System Profiler"),
        "profiler tidak aktif:\n{}",
        out
    );
}
