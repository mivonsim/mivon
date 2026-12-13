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
