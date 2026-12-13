//! E2E: `mivon machine start --record-transactions` dan `mivon transaction analyze`
//! (`doc/emulator/10-observability.md` Transaction Analyzer).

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
            "mivon_txn_it_{}_{}_{:?}",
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
fn transaction_record_and_analyze() {
    let sb = Sandbox::new("txn");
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

    let txn_file = sb.dir.join("transactions.json");

    // Start dengan --record-transactions
    let (code, out) = sb.run(&[
        "machine",
        "start",
        "rv",
        "--root",
        &root,
        "--load-elf",
        &elf.to_string_lossy(),
        "--max-steps",
        "10",
        "--record-transactions",
        &txn_file.to_string_lossy(),
    ]);
    assert_eq!(code, 0, "start dengan record-transactions gagal:\n{}", out);
    assert!(txn_file.is_file(), "file transaksi harus dibuat");

    // Verify JSON is valid
    let text = std::fs::read_to_string(&txn_file).expect("baca file transaksi");
    let log: serde_json::Value = serde_json::from_str(&text).expect("JSON valid");
    let txns = log
        .get("transactions")
        .expect("harus punya field transactions")
        .as_array()
        .expect("transactions harus array");
    assert!(!txns.is_empty(), "harus ada transaksi");
    // Setiap transaksi punya seq, kind, addr, size, value
    for t in txns {
        assert!(t.get("seq").is_some(), "transaksi harus punya seq");
        assert!(t.get("kind").is_some(), "transaksi harus punya kind");
        assert!(t.get("addr").is_some(), "transaksi harus punya addr");
        assert!(t.get("size").is_some(), "transaksi harus punya size");
        assert!(t.get("value").is_some(), "transaksi harus punya value");
    }

    // Analyze
    let (code, out) = sb.run(&["transaction", "analyze", &txn_file.to_string_lossy()]);
    assert_eq!(code, 0, "transaction analyze gagal:\n{}", out);
    assert!(out.contains("total:"), "output harus punya total:\n{}", out);
    assert!(out.contains("reads:"), "output harus punya reads:\n{}", out);
    assert!(
        out.contains("writes:"),
        "output harus punya writes:\n{}",
        out
    );
}

#[test]
fn transaction_analyze_json_output() {
    let sb = Sandbox::new("txn_json");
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
    std::fs::write(&elf, rv32_elf_words(0x8000_0000, &[0x0010_0073])).unwrap();

    let txn_file = sb.dir.join("txn.json");
    let (code, _) = sb.run(&[
        "machine",
        "start",
        "rv",
        "--root",
        &root,
        "--load-elf",
        &elf.to_string_lossy(),
        "--max-steps",
        "10",
        "--record-transactions",
        &txn_file.to_string_lossy(),
    ]);
    assert_eq!(code, 0);

    let (code, out) = sb.run(&[
        "transaction",
        "analyze",
        &txn_file.to_string_lossy(),
        "--json",
    ]);
    assert_eq!(code, 0, "analyze --json gagal:\n{}", out);
    let v: serde_json::Value = serde_json::from_str(out.trim()).expect("JSON valid");
    assert!(
        v.get("total_transactions").is_some(),
        "harus punya total_transactions"
    );
    assert!(v.get("transactions").is_some(), "harus punya transactions");
}

#[test]
fn transaction_analyze_missing_file_errors() {
    let sb = Sandbox::new("txn_missing");
    let (code, out) = sb.run(&["transaction", "analyze", "tidak-ada.json"]);
    assert_ne!(code, 0, "file tidak ada harus gagal:\n{}", out);
}

#[test]
fn machine_start_without_record_transactions_no_file() {
    let sb = Sandbox::new("txn_no_record");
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
    std::fs::write(&elf, rv32_elf_words(0x8000_0000, &[0x0010_0073])).unwrap();

    // Tanpa --record-transactions, tidak ada file transaksi
    let (code, out) = sb.run(&[
        "machine",
        "start",
        "rv",
        "--root",
        &root,
        "--load-elf",
        &elf.to_string_lossy(),
        "--max-steps",
        "10",
    ]);
    assert_eq!(
        code, 0,
        "start tanpa record-transactions harus berhasil:\n{}",
        out
    );
}

fn root_s(root: &Path) -> String {
    root.to_string_lossy().into_owned()
}
