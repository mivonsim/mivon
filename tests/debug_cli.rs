//! E2E: `mivon debug attach` (doc/emulator/09-cli.md).
//!
//! Menguji lewat binary sungguhan: debug attach pada machine RV32 ELF.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_mivon")
}

fn rv32_elf_words(entry: u32, words: &[u32]) -> Vec<u8> {
    let bytes = (words.len() as u32) * 4;
    let mut b = vec![0u8; 0x100 + bytes as usize];
    b[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    b[4] = 1;
    b[5] = 1;
    b[6] = 1;
    b[16..18].copy_from_slice(&2u16.to_le_bytes());
    b[18..20].copy_from_slice(&243u16.to_le_bytes());
    b[20..24].copy_from_slice(&1u32.to_le_bytes());
    b[24..28].copy_from_slice(&entry.to_le_bytes());
    b[28..32].copy_from_slice(&52u32.to_le_bytes());
    b[40..42].copy_from_slice(&52u16.to_le_bytes());
    b[42..44].copy_from_slice(&32u16.to_le_bytes());
    b[44..46].copy_from_slice(&1u16.to_le_bytes());
    let ph = 52;
    b[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes());
    b[ph + 4..ph + 8].copy_from_slice(&0x100u32.to_le_bytes());
    b[ph + 8..ph + 12].copy_from_slice(&entry.to_le_bytes());
    b[ph + 12..ph + 16].copy_from_slice(&entry.to_le_bytes());
    b[ph + 16..ph + 20].copy_from_slice(&(words.len() as u32 * 4).to_le_bytes());
    b[ph + 20..ph + 24].copy_from_slice(&(words.len() as u32 * 4).to_le_bytes());
    b[ph + 24..ph + 28].copy_from_slice(&5u32.to_le_bytes());
    b[ph + 28..ph + 32].copy_from_slice(&0x1000u32.to_le_bytes());
    for (i, w) in words.iter().enumerate() {
        let off = 0x100 + i * 4;
        b[off..off + 4].copy_from_slice(&w.to_le_bytes());
    }
    b
}

struct Sandbox {
    dir: PathBuf,
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "mivon_debug_it_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("buat direktori sandbox");
        std::fs::create_dir_all(dir.join(".mivon")).expect("marker .mivon");
        let root = dir.join("machines");
        Sandbox { dir, root }
    }

    fn root(&self) -> &Path {
        &self.root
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
fn debug_attach_runs_rv32_elf_and_halts() {
    let sb = Sandbox::new("debug");
    let root = root_s(sb.root());
    let cfg = sb.dir.join("rv.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
    )
    .unwrap();

    let (code, out) = sb.run(&[
        "machine",
        "create",
        "rv",
        "--config",
        &cfg.to_string_lossy(),
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "create gagal:\n{}", out);

    let elf = sb.dir.join("prog.elf");
    // addi x1,x0,1 ; addi x1,x1,1 ; ebreak  (3 instr)
    std::fs::write(
        &elf,
        rv32_elf_words(0x8000_0000, &[0x0010_0093, 0x0010_8093, 0x0010_0073]),
    )
    .unwrap();

    let (code, out) = sb.run(&[
        "debug",
        "attach",
        "rv",
        "--root",
        &root,
        "--load-elf",
        &elf.to_string_lossy(),
        "--max-steps",
        "10",
    ]);
    assert_eq!(code, 0, "debug attach gagal:\n{}", out);
    assert!(out.contains("halted"), "harus berhenti di ebreak:\n{}", out);
    assert!(out.contains("instr"), "ringkasan instruksi:\n{}", out);
}

#[test]
fn debug_attach_break_cycle_stops_early() {
    let sb = Sandbox::new("debug_break");
    let root = root_s(sb.root());
    let cfg = sb.dir.join("rv.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
    )
    .unwrap();

    let (code, _) = sb.run(&[
        "machine",
        "create",
        "rv",
        "--config",
        &cfg.to_string_lossy(),
        "--root",
        &root,
    ]);
    assert_eq!(code, 0);

    let elf = sb.dir.join("prog.elf");
    std::fs::write(
        &elf,
        rv32_elf_words(0x8000_0000, &[0x0010_0093, 0x0010_8093, 0x0010_0073]),
    )
    .unwrap();

    // break-cycle 1 → harus berhenti setelah 1 instruksi
    let (code, out) = sb.run(&[
        "debug",
        "attach",
        "rv",
        "--root",
        &root,
        "--load-elf",
        &elf.to_string_lossy(),
        "--break-cycle",
        "1",
    ]);
    assert_eq!(code, 0, "debug attach break-cycle gagal:\n{}", out);
    assert!(
        out.contains("1 cycle") || out.contains("1 instr"),
        "output:\n{}",
        out
    );
}

#[test]
fn debug_attach_missing_machine_errors() {
    let sb = Sandbox::new("debug_nomachine");
    let root = root_s(sb.root());

    let (code, out) = sb.run(&[
        "debug",
        "attach",
        "tidak-ada",
        "--root",
        &root,
        "--max-steps",
        "1",
    ]);
    assert_ne!(code, 0, "machine tidak ada harus gagal:\n{}", out);
    assert!(out.contains("tidak ditemukan"), "pesan:\n{}", out);
}

fn root_s(root: &Path) -> String {
    root.to_string_lossy().into_owned()
}
