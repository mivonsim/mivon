//! E2E: boot ISO x86-64 `ubuntu-26.04.1-live-server-amd64.iso` dengan SMP
//! (2 core) via `SmpMachine`. Skip bila ISO nyata tidak ada di repo root.

use std::path::{Path, PathBuf};

use mivon_vm::cpu::x86::smp_ipi::{SmpIpi, IPI_VECTOR_GENERIC};
use mivon_vm::cpu::x86::smp_machine::SmpMachine;
use mivon_vm::mem::MemoryMap;

fn repo_root() -> PathBuf {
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
    let cfg = sb_dir.join("machine.toml");
    std::fs::write(
        &cfg,
        "[machine]\narchitecture = \"x86_64\"\n[memory]\nram = \"4GiB\"\n",
    )
    .expect("tulis config smp x86 demo");
    cfg
}

fn run_smp_vm(sb_dir: &Path, iso: &Path, num_cpus: u8, max_steps: u64) -> (i32, String) {
    let cfg = write_config(sb_dir);
    let opts = mivon_vm::RunOptions {
        boot_iso: Some(iso.to_path_buf()),
        load_elf: None,
        max_steps: Some(max_steps),
        num_cpus,
        serial: true,
        snapshot_load: None,
        snapshot_save: None,
        record_transactions: None,
    };
    let outcome = mivon_vm::runner::run(&sb_dir, &opts);
    match outcome {
        Ok(o) => (
            0,
            format!(
                "{} steps={} cycles={} halted={}",
                o.summary, o.steps, o.cycles, o.halted
            ),
        ),
        Err(e) => (-1, format!("runner error: {}", e)),
    }
}

#[test]
fn smp_x86_iso_2core_boots_without_fault() {
    let Some(iso) = amd64_iso() else {
        eprintln!(
            "skip: ubuntu-26.04.1-live-server-amd64.iso tidak ada (set MIVON_UBUNTU_AMD64_ISO)"
        );
        return;
    };
    let sb_dir = std::env::temp_dir().join(format!(
        "mivon_e2e_smp_x86_2core_{:?}",
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&sb_dir);
    std::fs::create_dir_all(&sb_dir).expect("buat sandbox");
    let _cfg = write_config(&sb_dir);

    // 2 core, 100k instruksi total.
    let (code, out) = run_smp_vm(&sb_dir, &iso, 2, 100_000);

    assert_eq!(
        code, 0,
        "SMP 2-core x86 boot ISO harus exit 0, output:\n{}",
        out
    );
    let lower = out.to_lowercase();
    assert!(
        !lower.contains("access fault")
            && !lower.contains("unmapped")
            && !lower.contains("x86 fault")
            && !lower.contains("not a bootable disk"),
        "SMP 2-core boot ISO tidak boleh fault, output:\n{}",
        out
    );
    assert!(
        lower.contains("max-steps reached") || lower.contains("halted"),
        "SMP boot image harus mengeksekusi instruksi, output:\n{}",
        out
    );
    eprintln!("E2E SMP 2-core x86 amd64 ISO:\n{}", out);
}

#[test]
fn smp_x86_iso_2core_ap_active_after_sipi() {
    let mem = MemoryMap::new();
    let mut smp = SmpMachine::new(2, mem, 10_000);

    // BSP kirim SIPI ke AP (cpu_id 1) → pending_ipi tersimpan.
    let res = SmpIpi::send_sipi(&mut smp.smp, 0, 1, 0x00);
    assert_eq!(res, mivon_vm::cpu::x86::smp_ipi::IpiResult::Delivered);
    assert!(smp.smp.get(1).unwrap().pending_ipi.is_some());

    // Wake AP (seperti SIPI diterima) lalu jalankan run.
    smp.smp.wake_ap(1).unwrap();
    let result = smp.run().unwrap();

    // Setelah run, pending_ipi diambil oleh step_one AP.
    assert!(smp.smp.get(1).unwrap().pending_ipi.is_none());
    // AP aktif (tidak halted karena sudah wake_ap).
    assert!(!smp.smp.get(1).unwrap().halted);
    // 2 core terlibat: steps_per_core panjang 2.
    assert_eq!(result.steps_per_core.len(), 2);
    // BSP (id 0) harus memiliki steps > 0.
    assert!(result.steps_per_core[0] > 0);
    eprintln!("SMP 2-core AP active: {:?}", result.steps_per_core);
}

#[test]
fn smp_x86_iso_single_core_still_works() {
    let Some(iso) = amd64_iso() else {
        eprintln!(
            "skip: ubuntu-26.04.1-live-server-amd64.iso tidak ada (set MIVON_UBUNTU_AMD64_ISO)"
        );
        return;
    };
    let sb_dir = std::env::temp_dir().join(format!(
        "mivon_e2e_smp_x86_1core_{:?}",
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&sb_dir);
    std::fs::create_dir_all(&sb_dir).expect("buat sandbox");
    let _cfg = write_config(&sb_dir);

    // 1 core (single, path lama via Machine) — regresi.
    let opts = mivon_vm::RunOptions {
        boot_iso: Some(iso.to_path_buf()),
        load_elf: None,
        max_steps: Some(50_000),
        num_cpus: 1,
        serial: true,
        snapshot_load: None,
        snapshot_save: None,
        record_transactions: None,
    };
    let outcome = mivon_vm::runner::run(&sb_dir, &opts);
    assert!(
        outcome.is_ok(),
        "single-core x86 boot ISO harus berhasil, error: {:?}",
        outcome.err()
    );
    let o = outcome.unwrap();
    let lower = o.summary.to_lowercase();
    assert!(
        !lower.contains("access fault") && !lower.contains("unmapped"),
        "single-core boot ISO tidak boleh fault, output:\n{}",
        o.summary
    );
    eprintln!("E2E single-core x86 amd64 ISO (regresi):\n{}", o.summary);
}
