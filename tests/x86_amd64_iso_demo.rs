//! E2E: demo boot ISO x86-64 `ubuntu-26.04.1-live-server-amd64.iso`
//! (doc/emulator/11-validation-roadmap.md §Demo ISO).
//! Memanggil binary `mivon` sungguhan: `--boot-iso` + interpreter x86 real-mode.
//! Tes ini skip bila ISO nyata tidak ada di repo root (bila ingin paksa,
//! set `MIVON_UBUNTU_AMD64_ISO`).

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_mivon")
}

fn repo_root() -> PathBuf {
    // CARGO_MANIFEST_DIR sudah = root workspace (/home/whale-d/mivon) untuk
    // integration test di tests/. Jangan naik dua level (→ /home), itulah
    // sebabnya ISO tak pernah ditemukan dan tes jadi no-op (skip tanpa assert).
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn amd64_iso() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MIVON_UBUNTU_AMD64_ISO") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let pb = repo_root().join("ubuntu-26.04.1-live-server-amd64.iso");
    if pb.is_file() {
        return Some(pb);
    }
    None
}

fn write_config(sb_dir: &Path) -> PathBuf {
    let cfg = sb_dir.join("x86_demo.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"x86_64\"\n[memory]\nram = \"4GiB\"\n",
    )
    .expect("tulis config x86 demo");
    cfg
}

fn run_vm(sb_dir: &Path, iso: &Path, max_steps: u64) -> (i32, String) {
    let cfg = write_config(sb_dir);
    let out = Command::new(bin())
        .args([
            "vm",
            "--config",
            cfg.to_str().unwrap(),
            "--boot-iso",
            iso.to_str().unwrap(),
            "--max-steps",
            &max_steps.to_string(),
            "--serial",
            "stdio",
        ])
        .current_dir(sb_dir)
        .env("MIVON_NODE_CACHE_DIR", sb_dir.join("node_cache"))
        .output()
        .expect("jalankan binary mivon");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}

#[test]
fn x86_amd64_iso_boots_without_fault() {
    let Some(iso) = amd64_iso() else {
        eprintln!(
            "skip: ubuntu-26.04.1-live-server-amd64.iso tidak ada (set MIVON_UBUNTU_AMD64_ISO)"
        );
        return;
    };
    let sb_dir = std::env::temp_dir().join(format!(
        "mivon_e2e_x86_amd64_{:?}",
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&sb_dir);
    std::fs::create_dir_all(&sb_dir).expect("buat sandbox");

    let (code, out) = run_vm(&sb_dir, &iso, 100_000);

    // Harus selesai dengan kode 0 (boot image / GRUB dieksekusi, tidak fault).
    assert_eq!(code, 0, "x86 boot ISO harus exit 0, output:\n{}", out);
    // Tanpa crash/fault hardware: tidak ada access fault / unmapped / x86 fault.
    let lower = out.to_lowercase();
    assert!(
        !lower.contains("access fault")
            && !lower.contains("unmapped")
            && !lower.contains("x86 fault")
            && !lower.contains("not a bootable disk"),
        "x86 boot ISO tidak boleh fault/kernel-panic, output:\n{}",
        out
    );
    // Bukti progres: boot image dieksekusi (max-steps tercapai atau halted).
    assert!(
        lower.contains("max-steps reached") || lower.contains("halted"),
        "boot image x86 harus mengeksekusi instruksi, output:\n{}",
        out
    );
    eprintln!("E2E x86 amd64 ISO:\n{}", out);
}

#[test]
fn x86_amd64_iso_500k_instr_no_fault() {
    let Some(iso) = amd64_iso() else {
        eprintln!(
            "skip: ubuntu-26.04.1-live-server-amd64.iso tidak ada (set MIVON_UBUNTU_AMD64_ISO)"
        );
        return;
    };
    let sb_dir = std::env::temp_dir().join(format!(
        "mivon_e2e_x86_amd64_500k_{:?}",
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&sb_dir);
    std::fs::create_dir_all(&sb_dir).expect("buat sandbox");

    let (code, out) = run_vm(&sb_dir, &iso, 500_000);

    assert_eq!(code, 0, "x86 boot ISO 500k harus exit 0, output:\n{}", out);
    let lower = out.to_lowercase();
    assert!(
        !lower.contains("access fault")
            && !lower.contains("unmapped")
            && !lower.contains("x86 fault")
            && !lower.contains("not a bootable disk"),
        "x86 boot ISO 500k tidak boleh fault/kernel-panic, output:\n{}",
        out
    );
    assert!(
        lower.contains("max-steps reached") || lower.contains("halted"),
        "boot image x86 500k harus mengeksekusi instruksi, output:\n{}",
        out
    );
    eprintln!("E2E x86 amd64 ISO 500k instr:\n{}", out);
}
