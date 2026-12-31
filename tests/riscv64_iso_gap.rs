//! E2E: coba boot ISO RISC-V64 `ubuntu-26.04.1-live-server-riscv64.iso`.
//!
//! Jalur `--boot-iso` untuk riscv64 sekarang mengekstrak boot image via
//! El Torito (parse_eltorito + read_boot_image) alih-alih membaca seluruh ISO
//! sebagai PE32+. Boot image Ubuntu riscv64 adalah FAT16 ESP (kosong, tidak
//! ada berkas EFI BOOTRISCV64.EFI di dalamnya), sehingga `load_pe` gagal dan
//! gap tercatat dengan jelas: butuh parser FAT + ekstraksi biner EFI + loader
//! RISC-V64 EFI (Phase 2 multi-arch).
//!
//! Tes ini MENGIKUTI perilaku saat ini (gap tercatat), bukan berasersi bahwa
//! RISC-V64 sudah boot. Skip bila ISO nyata tidak ada.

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
fn riscv64_iso_el_torito_extract_gap_documented() {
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

    // `--boot-iso` riscv64: Ekspor boot image lewat El Torito, deteksi FAT ESP
    // (bukan PE32+), laporkan gap dengan jelas, exit 0 (tidak crash).
    let (code, out) = run_vm(&sb_dir, &iso, 5_000);

    assert_eq!(code, 0, "perintah harus exit 0 meski gap, output:\n{}", out);
    let lower = out.to_lowercase();
    // Bukti El Torito dieksekusi: catalog ditemukan + boot image di-ekstrak.
    assert!(
        lower.contains("eltorito") || lower.contains("boot image") || lower.contains("lba"),
        "El Torito harus dieksekusi untuk ISO riscv64, output:\n{}",
        out
    );
    // Bukti gap tercatat: boot image adalah FAT ESP, bukan PE32+ EFI stub.
    assert!(
        lower.contains("fat")
            || lower.contains("esp")
            || lower.contains("pe32")
            || lower.contains("gap"),
        "gap harus dicatat dengan jelas (FAT ESP / PE32+ / gap), output:\n{}",
        out
    );
    // Tidak boleh crash/fault keras (bukan panic / access fault / x86 fault).
    assert!(
        !lower.contains("access fault")
            && !lower.contains("unmapped")
            && !lower.contains("x86 fault")
            && !lower.contains("panicked")
            && !lower.contains("thread 'main' panicked"),
        "riscv64 ISO tidak boleh crash/fault keras, output:\n{}",
        out
    );
    // Belum sampai kernel / userspace (gap Phase 2 — butuh parser FAT + EFI loader).
    assert!(
        !lower.contains("userspace") && !lower.contains("long mode"),
        "RISC-V64 belum sampai userspace/long mode (gap Phase 2), output:\n{}",
        out
    );
    eprintln!(
        "E2E riscv64 ISO (El Torito extract + gap tercatat):\n{}",
        out
    );
}
