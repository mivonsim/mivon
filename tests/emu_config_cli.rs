//! E2E: konfigurasi mesin (`doc/emulator/08-configuration.md`) → runtime.
//!
//! Menguji lewat binary `mivon` sungguhan bahwa:
//! 1. `[memory] ram = "4MiB"` diparse dan menjadi region RAM host.
//! 2. Base default mengikuti arsitektur (`[machine] architecture`).
//! 3. Environment (`MIVON_ARCH`) menimpa TOML.
//! 4. Bentuk legacy `[ram]` tetap bekerja (tanpa regresi).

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
            "mivon_emu_cfg_it_{}_{}_{:?}",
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

    fn run_env(&self, args: &[&str], envs: &[(&str, &str)]) -> (i32, String) {
        let mut cmd = Command::new(bin());
        cmd.args(args)
            .current_dir(&self.dir)
            .env("MIVON_NODE_CACHE_DIR", self.dir.join("node_cache"));
        for (k, v) in envs {
            cmd.env(k, v);
        }
        let out = cmd.output().expect("jalankan binary mivon");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.code().unwrap_or(-1), text)
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        self.run_env(args, &[])
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const TOP: &str = "module top;\nendmodule\n";

#[test]
fn memory_section_size_and_arch_base_reach_runtime() {
    let sb = Sandbox::new("mem");
    let top = sb.write("top.sv", TOP);
    let cfg = sb.write(
        "soc.meu",
        r#"
[machine]
name = "cfg-test"
architecture = "riscv64"

[memory]
ram = "4MiB"
"#,
    );

    let (code, out) = sb.run(&["emu", "--config", &cfg, "--dump-memory-map", &top]);
    assert_eq!(code, 0, "output:\n{}", out);
    // RISCV default base 0x8000_0000, 4 MiB = 0x0040_0000.
    assert!(
        out.contains("0x80000000-0x803fffff"),
        "region RAM 4MiB @0x80000000 tidak tampil:\n{}",
        out
    );
    assert!(out.contains("(4194304)"), "ukuran byte salah:\n{}", out);
}

#[test]
fn env_arch_overrides_toml() {
    let sb = Sandbox::new("env");
    let top = sb.write("top.sv", TOP);
    let cfg = sb.write(
        "soc.meu",
        r#"
[machine]
architecture = "riscv64"

[memory]
ram = "4MiB"
"#,
    );

    // TOML = riscv64 (0x80000000); env menimpa ke aarch64 (0x40000000).
    let (code, out) = sb.run_env(
        &["emu", "--config", &cfg, "--dump-memory-map", &top],
        &[("MIVON_ARCH", "aarch64")],
    );
    assert_eq!(code, 0, "output:\n{}", out);
    assert!(
        out.contains("0x40000000-0x403fffff"),
        "env MIVON_ARCH tidak menimpa TOML:\n{}",
        out
    );
    assert!(
        !out.contains("0x80000000-0x803fffff"),
        "base TOML masih dipakai:\n{}",
        out
    );
}

#[test]
fn legacy_ram_section_still_works() {
    let sb = Sandbox::new("legacy");
    let top = sb.write("top.sv", TOP);
    let cfg = sb.write(
        "legacy.meu",
        r#"
top = "top"

[ram]
base = 0x90000000
size = 0x2000
"#,
    );

    let (code, out) = sb.run(&["emu", "--config", &cfg, "--dump-memory-map", &top]);
    assert_eq!(code, 0, "output:\n{}", out);
    assert!(
        out.contains("0x90000000-0x90001fff"),
        "legacy [ram] tidak dipakai:\n{}",
        out
    );
}

#[test]
fn invalid_memory_size_is_reported() {
    let sb = Sandbox::new("bad");
    let top = sb.write("top.sv", TOP);
    let cfg = sb.write(
        "bad.meu",
        r#"
[memory]
ram = "banyak"
"#,
    );

    let (code, out) = sb.run(&["emu", "--config", &cfg, "--dump-memory-map", &top]);
    assert_ne!(code, 0, "ukuran tidak valid harus gagal:\n{}", out);
    assert!(
        out.contains("tidak valid") || out.contains("suffix"),
        "pesan error tidak jelas:\n{}",
        out
    );
}
