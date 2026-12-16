//! E2E: coba boot ISO RISC-V64 `ubuntu-26.04.1-live-server-riscv64.iso`.
//! Mivon saat ini hanya punya interpreter RISC-V32 (doc/emulator/11-validation-roadmap.md
//! §Yang belum ada): RISC-V64 ISO gagal boot dengan trap @0x7c59 setelah ~910 instr.
//! Tes ini MENGIKUTI perilaku saat ini (gap tercatat), bukan berasersi bahwa RISC-V64
//! sudah boot. Skip bila ISO nyata tidak ada.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_mivon")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .to_path_buf()
}

fn riscv64_iso() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MIVON_UBUNTU_RISCV64_ISO") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let pb = repo_root().join("ubuntu-26.04.1-live-server-riscv64.iso");
    if pb.is_file() {
        return Some(pb);
    }
    None
}

fn write_config(sb_dir: &Path) -> PathBuf {
    let cfg = sb_dir.join("riscv64_demo.meu");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"riscv64\"\n[memory]\nram = \"4GiB\"\n",
    )
    .expect("tulis config riscv64 demo");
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
fn riscv64_iso_halt_trap_0x7c59_gap_documented() {
    let Some(iso) = riscv64_iso() else {
        eprintln!(
            "skip: ubuntu-26.04.1-live-server-riscv64.iso tidak ada (set MIVON_UBUNTU_RISCV64_ISO)"
        );
        return;
    };
    let sb_dir = std::env::temp_dir().join(format!(
        "mivon_e2e_riscv64_{:?}",
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&sb_dir);
    std::fs::create_dir_all(&sb_dir).expect("buat sandbox");

    // `--boot-iso` selalu pakai interpreter x86 (RISC-V64 interpreter belum ada),
    // jadi ISO RISC-V64 tidak akan boot: trap di 0x7c59 setelah ~910 instr.
    let (code, out) = run_vm(&sb_dir, &iso, 5_000);

    assert_eq!(
        code, 0,
        "perintah harus exit 0 meski guest halt, output:\n{}",
        out
    );
    let lower = out.to_lowercase();
    // Bukti gap tercatat: halted dengan trap pada pc 0x7c59 (~910 instr).
    assert!(
        lower.contains("0x7c59") && (lower.contains("halted") || lower.contains("trap")),
        "RISC-V64 ISO harus berhenti trap di pc=0x7c59 (gap interpreter RV64), output:\n{}",
        out
    );
    // Belum sampai kernel / userspace (gap Phase 2 — interpreter hanya RV32).
    assert!(
        !lower.contains("userspace") && !lower.contains("long mode"),
        "RISC-V64 belum sampai userspace/long mode (gap Phase 2), output:\n{}",
        out
    );
    eprintln!("E2E riscv64 ISO (gap tercatat):\n{}", out);
}
