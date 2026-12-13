//! Menjalankan satu machine dari `machine.toml` (slice: RV32 ELF + x86 ISO)
//! plus checkpoint (`MIVSNAP1`) sebelum/sesudah run.
//!
//! Runner ini sengaja tipis: ia hanya menyusun CPU + memori dari konfigurasi,
//! lalu menyerahkan eksekusi ke `mivon_emu::machine::Machine`. Semua detail
//! CPU/device tetap milik RTL Runtime (`mivon-emu`), bukan manager.

use std::path::{Path, PathBuf};

use mivon_core::intern::Symbol;
use mivon_emu::config::EmuConfig;
use mivon_emu::cpu::x86::{FileDisk, X86Cpu};
use mivon_emu::cpu::{CpuCore, Rv32Cpu};
use mivon_emu::elf::{load_elf, parse_elf};
use mivon_emu::iso::{parse_eltorito, read_boot_image};
use mivon_emu::machine::{Machine, MachineResult};
use mivon_emu::mem::{MemoryMap, RamRegion, RegionKind};
use mivon_emu::snapshot::MachineSnapshot;

/// Opsi satu kali `machine start`/`snapshot`/`restore`.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub load_elf: Option<PathBuf>,
    pub boot_iso: Option<PathBuf>,
    pub max_steps: Option<u64>,
    /// Stream console UART/BIOS ke stdout (jalur x86).
    pub serial: bool,
    /// Restore checkpoint SEBELUM run.
    pub snapshot_load: Option<PathBuf>,
    /// Simpan checkpoint SETELAH run.
    pub snapshot_save: Option<PathBuf>,
    /// Rekam transaksi bus ke file JSON setelah run.
    pub record_transactions: Option<PathBuf>,
}

/// Ringkasan hasil run (tidak mencetak sendiri).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    pub summary: String,
    pub steps: u64,
    pub cycles: u64,
    pub halted: bool,
    pub console: Vec<u8>,
    pub serial: Vec<u8>,
    /// Path snapshot yang disimpan (bila `snapshot_save` dipakai).
    pub snapshot_saved: Option<PathBuf>,
    /// Path file transaksi bus yang diekspor (bila `record_transactions` dipakai).
    pub transactions_exported: Option<PathBuf>,
}

/// Jalankan machine di `dir` (berisi `machine.toml`).
pub fn run(dir: &Path, opts: &RunOptions) -> Result<RunOutcome, String> {
    let (cpu, mut mem, default_max) = build(dir, opts)?;
    let max_steps = opts.max_steps.unwrap_or(default_max);

    // Aktifkan pencatatan transaksi bus jika diminta.
    if opts.record_transactions.is_some() {
        mem.enable_transaction_recording();
    }

    let mut machine = Machine::new(cpu, mem, max_steps);

    if let Some(path) = &opts.snapshot_load {
        let snap = MachineSnapshot::load_file(path)
            .map_err(|e| format!("snapshot '{}': {}", path.display(), e))?;
        machine
            .restore(&snap)
            .map_err(|e| format!("snapshot '{}': {}", path.display(), e))?;
    }

    let result = machine.run().map_err(|e| format!("machine fault: {}", e))?;

    let snapshot_saved = match &opts.snapshot_save {
        Some(path) => {
            let snap = machine.snapshot()?;
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(|e| {
                        format!("buat direktori snapshot '{}': {}", parent.display(), e)
                    })?;
                }
            }
            snap.save_file(path)
                .map_err(|e| format!("simpan snapshot '{}': {}", path.display(), e))?;
            Some(path.clone())
        }
        None => None,
    };

    // Ekspor log transaksi bus jika diminta.
    let transactions_exported = match &opts.record_transactions {
        Some(path) => {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(|e| {
                        format!("buat direktori transaksi '{}': {}", parent.display(), e)
                    })?;
                }
            }
            let log = machine
                .mem
                .take_transactions()
                .unwrap_or_else(mivon_emu::transaction::TransactionLog::new);
            let json = log
                .export_json()
                .map_err(|e| format!("export transaksi: {}", e))?;
            std::fs::write(path, &json)
                .map_err(|e| format!("tulis transaksi '{}': {}", path.display(), e))?;
            Some(path.clone())
        }
        None => None,
    };

    let mut outcome = outcome(result, opts.serial);
    outcome.snapshot_saved = snapshot_saved;
    outcome.transactions_exported = transactions_exported;
    Ok(outcome)
}

/// Susun CPU + memori + batas langkah default dari konfigurasi.
fn build(dir: &Path, opts: &RunOptions) -> Result<(Box<dyn CpuCore>, MemoryMap, u64), String> {
    let cfg_path = dir.join("machine.toml");
    let cfg = EmuConfig::load_file(&cfg_path)?;
    let resolved = cfg.resolve()?;

    let (base, size) = match (resolved.ram_base, resolved.ram_size) {
        (Some(base), Some(size)) => (base, size),
        _ => {
            return Err(
                "machine tidak punya RAM — tambahkan [memory] ram = \"...\" di machine.toml".into(),
            )
        }
    };
    let mut mem = MemoryMap::new();
    mem.add(RamRegion::new(
        Symbol::intern("ram"),
        base,
        size,
        RegionKind::Ram,
        true,
    )?)
    .map_err(|e| format!("memory map: {}", e))?;

    // Media boot: CLI menang atas `iso` legacy di konfigurasi.
    let iso = opts
        .boot_iso
        .clone()
        .or_else(|| cfg.iso.as_ref().map(PathBuf::from));
    if let Some(iso) = iso {
        let (cpu, mem) = build_x86(mem, &iso, opts)?;
        return Ok((cpu, mem, 50_000));
    }
    if let Some(elf) = &opts.load_elf {
        let (cpu, mem) = build_rv32(mem, elf)?;
        return Ok((cpu, mem, 1_000_000));
    }

    Err(
        "tidak ada media boot — berikan `machine start <name> --load-elf <elf>` atau \
         `--boot-iso <iso>` (atau set iso = \"...\" di machine.toml)"
            .into(),
    )
}

fn build_rv32(mut mem: MemoryMap, elf: &Path) -> Result<(Box<dyn CpuCore>, MemoryMap), String> {
    let bytes =
        std::fs::read(elf).map_err(|e| format!("cannot read '{}': {}", elf.display(), e))?;
    let (hdr, _) = parse_elf(&bytes).map_err(|e| format!("ELF '{}': {}", elf.display(), e))?;
    if hdr.class == 2 {
        return Err(
            "ELF64 (RV64) belum didukung `machine start` — pakai `mivon emu --rtl-cpu`".into(),
        );
    }
    let entry =
        load_elf(&bytes, &mut mem).map_err(|e| format!("ELF '{}': {}", elf.display(), e))?;

    let mut cpu = Rv32Cpu::new();
    cpu.set_pc(entry);
    Ok((Box::new(cpu), mem))
}

fn build_x86(
    mut mem: MemoryMap,
    iso: &Path,
    opts: &RunOptions,
) -> Result<(Box<dyn CpuCore>, MemoryMap), String> {
    let iso_str = iso.to_string_lossy().into_owned();
    let mut f =
        std::fs::File::open(iso).map_err(|e| format!("cannot read '{}': {}", iso.display(), e))?;
    let eltorito = parse_eltorito(&mut f).map_err(|e| format!("ISO '{}': {}", iso.display(), e))?;
    if eltorito.entry.media_type != 0 {
        return Err(format!(
            "boot image ISO media type {} bukan no-emulation (0)",
            eltorito.entry.media_type
        ));
    }
    let bytes = read_boot_image(&mut f, &eltorito.entry, 0x10000)
        .map_err(|e| format!("ISO '{}': {}", iso.display(), e))?;
    if bytes.len() < 512 {
        return Err("ISO terlalu kecil (min 512 byte)".into());
    }

    let mut cpu = X86Cpu::new();
    cpu.set_serial_stdio(opts.serial);
    cpu.disk = Some(Box::new(FileDisk::open(&iso_str)?));
    cpu.load_boot_image(&mut mem, &bytes, 0xE0)
        .map_err(|e| format!("boot image: {}", e.reason))?;
    Ok((Box::new(cpu), mem))
}

fn outcome(result: MachineResult, serial_stdio: bool) -> RunOutcome {
    let summary = if serial_stdio {
        result.summary_without_console()
    } else {
        result.summary()
    };
    RunOutcome {
        summary,
        steps: result.steps,
        cycles: result.cycles,
        halted: result.halted,
        console: result.console,
        serial: result.serial,
        snapshot_saved: None,
        transactions_exported: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mivon_runner_{}_{}_{:?}",
            tag,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn run_without_media_reports_clear_error() {
        let dir = temp_dir("nomedia");
        std::fs::write(
            dir.join("machine.toml"),
            "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
        )
        .unwrap();
        let err = run(&dir, &RunOptions::default()).unwrap_err();
        assert!(err.contains("tidak ada media boot"), "pesan: {}", err);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_without_ram_reports_clear_error() {
        let dir = temp_dir("noram");
        std::fs::write(dir.join("machine.toml"), "[machine]\nname = \"x\"\n").unwrap();
        let err = run(&dir, &RunOptions::default()).unwrap_err();
        assert!(err.contains("tidak punya RAM"), "pesan: {}", err);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ELF32 LE minimal: `addi x1,x0,1; addi x1,x1,1; ebreak`.
    fn prog_elf() -> Vec<u8> {
        let words = [0x0010_0093u32, 0x0010_8093, 0x0010_0073];
        let entry = 0x8000_0000u32;
        let mut b = vec![0u8; 0x100 + words.len() * 4];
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

    #[test]
    fn snapshot_then_restore_resumes_deterministically() {
        let dir = temp_dir("snap");
        std::fs::write(
            dir.join("machine.toml"),
            "[machine]\narchitecture = \"riscv32\"\n[memory]\nram = \"1MiB\"\n",
        )
        .unwrap();
        let elf = dir.join("prog.elf");
        std::fs::write(&elf, prog_elf()).unwrap();
        let snap = dir.join("snapshots/one.mivsnap");

        // 1 instruksi lalu snapshot.
        let o1 = run(
            &dir,
            &RunOptions {
                load_elf: Some(elf.clone()),
                max_steps: Some(1),
                snapshot_save: Some(snap.clone()),
                ..Default::default()
            },
        )
        .expect("snapshot");
        assert_eq!(o1.steps, 1);
        assert!(snap.is_file(), "snapshot harus tersimpan");

        // Restore lalu lanjut sampai ebreak.
        let o2 = run(
            &dir,
            &RunOptions {
                load_elf: Some(elf),
                max_steps: Some(10),
                snapshot_load: Some(snap),
                ..Default::default()
            },
        )
        .expect("restore+run");
        assert!(o2.halted, "harus berhenti di ebreak");
        assert_eq!(o2.steps, 3, "1 sebelum snapshot + 2 sesudah");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
