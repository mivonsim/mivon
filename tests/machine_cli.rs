//! E2E: `mivon machine` lifecycle (doc/emulator/09-cli.md).
//!
//! Menguji lewat binary sungguhan: create → list → inspect, output JSON,
//! penolakan nama tidak valid / duplikat / machine tidak ada.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_mivon")
}

struct Sandbox {
    dir: PathBuf,
    root: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "mivon_machine_it_{}_{}_{:?}",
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

fn root_s(root: &Path) -> String {
    root.to_string_lossy().into_owned()
}

#[test]
fn create_list_inspect_roundtrip() {
    let sb = Sandbox::new("lifecycle");
    let root = root_s(sb.root());

    let (code, out) = sb.run(&[
        "machine",
        "create",
        "vm1",
        "--arch",
        "riscv64",
        "--profile",
        "linux",
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "create gagal:\n{}", out);
    assert!(out.contains("vm1"), "output create:\n{}", out);
    assert!(sb.root().join("vm1/machine.toml").is_file());
    assert!(sb.root().join("vm1/state.json").is_file());

    let (code, out) = sb.run(&["machine", "list", "--json", "--root", &root]);
    assert_eq!(code, 0, "list gagal:\n{}", out);
    let list: serde_json::Value = serde_json::from_str(&out).expect("list JSON valid");
    let arr = list.as_array().expect("array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["name"], "vm1");
    assert_eq!(arr[0]["status"], "created");
    assert_eq!(arr[0]["architecture"], "riscv64");
    assert_eq!(arr[0]["profile"], "linux");

    let (code, out) = sb.run(&["machine", "inspect", "vm1", "--json", "--root", &root]);
    assert_eq!(code, 0, "inspect gagal:\n{}", out);
    let v: serde_json::Value = serde_json::from_str(&out).expect("inspect JSON valid");
    assert_eq!(v["name"], "vm1");
    assert_eq!(v["config"], "machine.toml");
}

#[test]
fn create_duplicate_and_invalid_name_fail() {
    let sb = Sandbox::new("errors");
    let root = root_s(sb.root());

    let (code, _) = sb.run(&["machine", "create", "vm1", "--root", &root]);
    assert_eq!(code, 0);

    let (code, out) = sb.run(&["machine", "create", "vm1", "--root", &root]);
    assert_ne!(code, 0, "duplikat harus gagal:\n{}", out);
    assert!(out.contains("sudah ada"), "pesan:\n{}", out);

    let (code, out) = sb.run(&["machine", "create", "../evil", "--root", &root]);
    assert_ne!(code, 0, "nama tidak valid harus gagal:\n{}", out);
    assert!(
        out.contains("hanya boleh") || out.contains("titik"),
        "pesan:\n{}",
        out
    );
}

#[test]
fn inspect_missing_machine_fails() {
    let sb = Sandbox::new("missing");
    let root = root_s(sb.root());
    let (code, out) = sb.run(&["machine", "inspect", "tidak-ada", "--root", &root]);
    assert_ne!(code, 0, "harus gagal:\n{}", out);
    assert!(out.contains("tidak ditemukan"), "pesan:\n{}", out);
}

#[test]
fn create_from_config_copies_and_resolves() {
    let sb = Sandbox::new("cfg");
    let root = root_s(sb.root());
    let cfg = sb.dir.join("soc.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"aarch64\"\n[memory]\nram = \"2MiB\"\n",
    )
    .expect("tulis config");

    let (code, out) = sb.run(&[
        "machine",
        "create",
        "arm",
        "--config",
        &cfg.to_string_lossy(),
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "create --config gagal:\n{}", out);
    assert!(sb.root().join("arm/machine.toml").is_file());

    let (code, out) = sb.run(&["machine", "inspect", "arm", "--json", "--root", &root]);
    assert_eq!(code, 0, "inspect gagal:\n{}", out);
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(v["architecture"], "aarch64");
    assert_eq!(v["ram_size"], 2 * 1024 * 1024);
}

/// ELF32 LE minimal: satu PT_LOAD berisi satu instruksi di `entry`.
fn rv32_elf(entry: u32, insn: u32) -> Vec<u8> {
    rv32_elf_words(entry, &[insn])
}

/// ELF32 LE minimal dengan beberapa instruksi berurutan.
fn rv32_elf_words(entry: u32, words: &[u32]) -> Vec<u8> {
    let bytes = (words.len() as u32) * 4;
    let mut b = vec![0u8; 0x100 + bytes as usize];
    b[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
    b[4] = 1; // ELFCLASS32
    b[5] = 1; // little-endian
    b[6] = 1; // version
    b[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    b[18..20].copy_from_slice(&243u16.to_le_bytes()); // EM_RISCV
    b[20..24].copy_from_slice(&1u32.to_le_bytes());
    b[24..28].copy_from_slice(&entry.to_le_bytes());
    b[28..32].copy_from_slice(&52u32.to_le_bytes()); // e_phoff
    b[40..42].copy_from_slice(&52u16.to_le_bytes()); // e_ehsize
    b[42..44].copy_from_slice(&32u16.to_le_bytes()); // e_phentsize
    b[44..46].copy_from_slice(&1u16.to_le_bytes()); // e_phnum
    let ph = 52;
    b[ph..ph + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    b[ph + 4..ph + 8].copy_from_slice(&0x100u32.to_le_bytes()); // p_offset
    b[ph + 8..ph + 12].copy_from_slice(&entry.to_le_bytes()); // p_vaddr
    b[ph + 12..ph + 16].copy_from_slice(&entry.to_le_bytes()); // p_paddr
    b[ph + 16..ph + 20].copy_from_slice(&bytes.to_le_bytes()); // p_filesz
    b[ph + 20..ph + 24].copy_from_slice(&bytes.to_le_bytes()); // p_memsz
    b[ph + 24..ph + 28].copy_from_slice(&5u32.to_le_bytes()); // R+X
    b[ph + 28..ph + 32].copy_from_slice(&0x1000u32.to_le_bytes());
    for (i, w) in words.iter().enumerate() {
        let off = 0x100 + i * 4;
        b[off..off + 4].copy_from_slice(&w.to_le_bytes());
    }
    b
}

#[test]
fn start_runs_rv32_elf_and_returns_stopped() {
    let sb = Sandbox::new("start");
    let root = root_s(sb.root());
    let cfg = sb.dir.join("rv32.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
    )
    .expect("tulis config");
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
    // 0x0010_0073 = ebreak.
    std::fs::write(&elf, rv32_elf(0x8000_0000, 0x0010_0073)).expect("tulis elf");

    let (code, out) = sb.run(&[
        "machine",
        "start",
        "rv",
        "--load-elf",
        &elf.to_string_lossy(),
        "--max-steps",
        "10",
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "start gagal:\n{}", out);
    assert!(out.contains("halted"), "harus berhenti di ebreak:\n{}", out);
    assert!(out.contains("selesai"), "ringkasan run:\n{}", out);

    let (code, out) = sb.run(&["machine", "inspect", "rv", "--json", "--root", &root]);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(v["status"], "stopped", "status setelah run:\n{}", out);
}

#[test]
fn start_without_media_fails_but_restores_status() {
    let sb = Sandbox::new("nomedia");
    let root = root_s(sb.root());
    let cfg = sb.dir.join("ram.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
    )
    .expect("tulis config");
    let (code, out) = sb.run(&[
        "machine",
        "create",
        "vm",
        "--config",
        &cfg.to_string_lossy(),
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "create gagal:\n{}", out);

    let (code, out) = sb.run(&["machine", "start", "vm", "--root", &root]);
    assert_ne!(code, 0, "start tanpa media harus gagal:\n{}", out);
    assert!(out.contains("tidak ada media boot"), "pesan:\n{}", out);

    let (code, out) = sb.run(&["machine", "inspect", "vm", "--json", "--root", &root]);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(v["status"], "stopped", "status harus pulih:\n{}", out);
}

#[test]
fn stop_and_reset_are_idempotent() {
    let sb = Sandbox::new("stop");
    let root = root_s(sb.root());
    let (code, _) = sb.run(&["machine", "create", "vm", "--root", &root]);
    assert_eq!(code, 0);

    let (code, out) = sb.run(&["machine", "stop", "vm", "--root", &root]);
    assert_eq!(code, 0, "stop gagal:\n{}", out);
    assert!(out.contains("stopped"), "output stop:\n{}", out);

    let (code, out) = sb.run(&["machine", "stop", "vm", "--root", &root]);
    assert_eq!(code, 0, "stop kedua harus idempoten:\n{}", out);

    let (code, out) = sb.run(&["machine", "reset", "vm", "--root", &root]);
    assert_eq!(code, 0, "reset gagal:\n{}", out);
    assert!(out.contains("di-reset"), "output reset:\n{}", out);
}

#[test]
fn snapshot_then_restore_resumes_from_checkpoint() {
    let sb = Sandbox::new("snap");
    let root = root_s(sb.root());
    let cfg = sb.dir.join("rv32.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
    )
    .expect("tulis config");
    let (code, out) = sb.run(&[
        "machine",
        "create",
        "snapvm",
        "--config",
        &cfg.to_string_lossy(),
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "create gagal:\n{}", out);

    // addi x1,x0,1 ; addi x1,x1,1 ; ebreak
    let elf = sb.dir.join("prog.elf");
    std::fs::write(
        &elf,
        rv32_elf_words(0x8000_0000, &[0x0010_0093, 0x0010_8093, 0x0010_0073]),
    )
    .expect("tulis elf");
    let snap = sb.dir.join("one.mivsnap");

    let (code, out) = sb.run(&[
        "machine",
        "snapshot",
        "snapvm",
        "--load-elf",
        &elf.to_string_lossy(),
        "--at-steps",
        "1",
        "--output",
        &snap.to_string_lossy(),
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "snapshot gagal:\n{}", out);
    assert!(out.contains("disimpan"), "output snapshot:\n{}", out);
    assert!(snap.is_file(), "file snapshot harus ada");

    let (code, out) = sb.run(&[
        "machine",
        "restore",
        "snapvm",
        "--input",
        &snap.to_string_lossy(),
        "--load-elf",
        &elf.to_string_lossy(),
        "--max-steps",
        "10",
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "restore gagal:\n{}", out);
    assert!(out.contains("halted"), "harus berhenti di ebreak:\n{}", out);
    assert!(
        out.contains("3 instr"),
        "1 sebelum snapshot + 2 sesudah:\n{}",
        out
    );

    let (code, out) = sb.run(&["machine", "inspect", "snapvm", "--json", "--root", &root]);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).expect("JSON");
    assert_eq!(v["status"], "stopped");
}

#[test]
fn machine_clone_export_import_roundtrip() {
    let sb = Sandbox::new("clone_exp_imp");
    let root = root_s(sb.root());
    let cfg = sb.dir.join("rv.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
    )
    .unwrap();

    // create
    let (code, out) = sb.run(&[
        "machine",
        "create",
        "vm1",
        "--config",
        &cfg.to_string_lossy(),
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "create gagal:\n{}", out);

    // clone
    let (code, out) = sb.run(&["machine", "clone", "vm1", "vm2", "--root", &root]);
    assert_eq!(code, 0, "clone gagal:\n{}", out);

    // export
    let export_dir = sb.dir.join("exported");
    let (code, out) = sb.run(&[
        "machine",
        "export",
        "vm1",
        "--output",
        &export_dir.to_string_lossy(),
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "export gagal:\n{}", out);
    assert!(export_dir.join("machine.toml").is_file());

    // import
    let (code, out) = sb.run(&[
        "machine",
        "import",
        &export_dir.to_string_lossy(),
        "--name",
        "vm3",
        "--root",
        &root,
    ]);
    assert_eq!(code, 0, "import gagal:\n{}", out);

    // list: vm1, vm2, vm3
    let (code, out) = sb.run(&["machine", "list", "--json", "--root", &root]);
    assert_eq!(code, 0, "list gagal:\n{}", out);
    let list: serde_json::Value = serde_json::from_str(&out).expect("list JSON valid");
    let arr = list.as_array().expect("array");
    assert_eq!(arr.len(), 3, "harus ada 3 machine:\n{}", out);

    // duplicate clone rejected
    let (code, _) = sb.run(&["machine", "clone", "vm1", "vm2", "--root", &root]);
    assert_ne!(code, 0, "clone duplikat harus gagal");
}

#[test]
fn machine_clone_missing_source_errors() {
    let sb = Sandbox::new("clone_missing");
    let root = root_s(sb.root());

    let (code, out) = sb.run(&["machine", "clone", "tidak-ada", "baru", "--root", &root]);
    assert_ne!(code, 0, "clone sumber tidak ada harus gagal:\n{}", out);
    assert!(out.contains("tidak ditemukan"), "pesan:\n{}", out);
}
