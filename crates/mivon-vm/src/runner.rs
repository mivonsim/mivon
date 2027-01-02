//! Menjalankan satu machine dari `machine.toml` (slice: RV32 ELF + x86 ISO)
//! plus checkpoint (`MIVSNAP1`) sebelum/sesudah run.
//!
//! Runner ini sengaja tipis: ia hanya menyusun CPU + memori dari konfigurasi,
//! lalu menyerahkan eksekusi ke `crate::machine::Machine`. Semua detail
//! CPU/device tetap milik RTL Runtime (`mivon-emu`), bukan manager.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::config::EmuConfig;
use crate::cpu::x86::smp_machine::SmpMachine;
use crate::cpu::x86::{FileDisk, X86Cpu};
use crate::cpu::{CpuCore, Rv32Cpu, Rv64Cpu};
use crate::elf::load_elf;
use crate::iso::{parse_eltorito, read_boot_image};
use crate::machine::{Machine, MachineResult};
use crate::mem::{AccessFault, MemoryMap, MemoryPort, RamRegion, RegionKind};
use crate::mmio::MmioRegion;
use crate::pe::load_pe;
use crate::snapshot::MachineSnapshot;
use crate::virtio_blk::{VirtioBlk, VirtioBlkMmio};
use mivon_core::intern::Symbol;

/// Opsi satu kali `machine start`/`snapshot`/`restore`.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub load_elf: Option<PathBuf>,
    pub boot_iso: Option<PathBuf>,
    pub max_steps: Option<u64>,
    /// Jumlah core SMP (1 = single-core, >1 = multi-core via SmpMachine).
    pub num_cpus: u8,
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
    // SMP path (num_cpus > 1): gunakan SmpMachine (hanya x86 El Torito).
    if opts.num_cpus > 1 {
        return run_smp(dir, opts);
    }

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
                .unwrap_or_else(crate::transaction::TransactionLog::new);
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
        let arch = resolved
            .architecture
            .as_deref()
            .or(resolved.cpu.as_deref())
            .unwrap_or("");
        let is_riscv64 = arch.contains("riscv64") || arch.contains("riscv");
        let is_x86 = arch.contains("x86") || arch.contains("amd64") || arch.contains("i386");
        if is_riscv64 {
            // RISC-V64: muat PE32+ EFI stub dari ISO (fase awal multi-arch).
            return build_rv64_iso(mem, &iso, opts).map(|(cpu, mem)| (cpu, mem, 50_000u64));
        }
        if is_x86 || !is_riscv64 {
            // x86 El Torito atau fallback deteksi otomatis.
            let (cpu, mem) = build_x86(mem, &iso, opts)?;
            return Ok((cpu, mem, 50_000));
        }

        // Tidak seharusnya tercapai.
        let mut mem = MemoryMap::new();
        mem.add(RamRegion::new(
            Symbol::intern("ram"),
            base,
            size,
            RegionKind::Ram,
            true,
        )?)
        .map_err(|e| format!("memory map: {}", e))?;
        let (cpu, mem) = build_x86(mem, &iso, opts)?;
        return Ok((cpu, mem, 50_000));
    }
    if let Some(elf) = &opts.load_elf {
        let (cpu, mem) = build_riscv_elf(mem, elf)?;
        return Ok((cpu, mem, 1_000_000));
    }

    Err(
        "tidak ada media boot — berikan `machine start <name> --load-elf <elf>` atau \
         `--boot-iso <iso>` (atau set iso = \"...\" di machine.toml)"
            .into(),
    )
}

/// Muat ELF (ELF32 atau ELF64) RISC-V ke memori, jalankan Rv32Cpu/Rv64Cpu.
fn build_riscv_elf(
    mut mem: MemoryMap,
    elf: &Path,
) -> Result<(Box<dyn CpuCore>, MemoryMap), String> {
    let bytes =
        std::fs::read(elf).map_err(|e| format!("cannot read '{}': {}", elf.display(), e))?;
    let entry =
        load_elf(&bytes, &mut mem).map_err(|e| format!("ELF '{}': {}", elf.display(), e))?;
    // Deteksi ELF64 → Rv64Cpu, ELF32 → Rv32Cpu.
    let (hdr, _) = crate::elf::parse_elf(&bytes)
        .map_err(|e| format!("ELF parse '{}': {}", elf.display(), e))?;
    match hdr.class {
        2 => {
            let mut cpu = Rv64Cpu::new();
            cpu.set_pc(entry);
            Ok((Box::new(cpu), mem))
        }
        _ => {
            let mut cpu = Rv32Cpu::new();
            cpu.set_pc(entry);
            Ok((Box::new(cpu), mem))
        }
    }
}

/// Boot ISO RISC-V64: muat vmlinux (PE32+ EFI stub) + initrd, buat DTB minimal,
/// jalankan Rv64Cpu. Fase awal multi-arch (Phase 2).
fn build_rv64_iso(
    mut mem: MemoryMap,
    iso: &Path,
    _opts: &RunOptions,
) -> Result<(Box<dyn CpuCore>, MemoryMap), String> {
    let bytes =
        std::fs::read(iso).map_err(|e| format!("cannot read '{}': {}", iso.display(), e))?;
    // Cari vmlinux di dalam ISO (El Torito no-emulation boot image atau file
    // /casper/vmlinux). Untuk sekarang: asumsikan ISO berisi PE32+ EFI stub
    // langsung di awal boot image (seperti x86 El Torito).
    // TODO: parsing ISO 9660 untuk ekstraksi file /casper/vmlinux secara utuh.
    let (entry, _loaded) =
        load_pe(&bytes, &mut mem).map_err(|e| format!("PE '{}': {}", iso.display(), e))?;

    let mut cpu = Rv64Cpu::new();
    // x10 (a0) = EFI System Table pointer, x11 (a1) = Device Tree pointer
    let efi_st_addr: u64 = 0x9000_0000;
    let dtb_addr: u64 = 0x9000_1000;

    // Install EFI System Table with Boot Services
    let et = crate::uefi::EfiSystemTable::install(&mut mem, efi_st_addr)?;
    let st_addr = et.system_table_addr;

    // Install DTB untuk RISC-V Linux (memory, chosen, cpus)
    let dtb = build_minimal_dtb(0x8000_0000, 0x1_0000_0000, dtb_addr.wrapping_add(0x2000));
    write_checked(&mut mem, dtb_addr, &dtb)?;

    cpu.reg_write(10, st_addr); // a0 = EFI System Table
    cpu.reg_write(11, dtb_addr); // a1 = Device Tree
    cpu.set_kernel_entry_point(entry); // Kernel entry untuk ExitBootServices
    cpu.set_pc(entry);
    Ok((Box::new(cpu), mem))
}

/// DTB minimal untuk RISC-V Linux: memory node, cpus, chosen (initrd).
/// `initrd_addr` di luar `dtb` (dipanggil caller bila perlu).
fn build_minimal_dtb(_ram_base: u64, _ram_size: u64, _initrd_addr: u64) -> Vec<u8> {
    // DTB sederhana (versi 17, compact). Cukup untuk kernel mencoba boot;
    // tidak lengkap untuk boot sebenarnya (butuh OpenSBI + DTB lengkap).
    let mut d = Vec::new();
    // Header
    d.extend_from_slice(&0xd00dfeedu32.to_be_bytes()); // magic
    d.extend_from_slice(&17u32.to_be_bytes()); // version
    d.extend_from_slice(&(d.len() as u32).to_be_bytes()); // total size (diperbaiki nanti)
    d.extend_from_slice(&0u32.to_be_bytes()); // off_dt_struct
    d.extend_from_slice(&0u32.to_be_bytes()); // off_dt_strings
    d.extend_from_slice(&0u32.to_be_bytes()); // off_mem_rsvmap
    d.extend_from_slice(&0u32.to_be_bytes()); // off_end
                                              // struct: begin node /memory
    d.extend_from_slice(&0x82000001u32.to_be_bytes()); // FDT_BEGIN_NODE
    d.extend_from_slice(b"memory\0"); // name
    d.extend_from_slice(&[0u8; 4]); // align
                                    // property device_type
    d.extend_from_slice(&0x83000003u32.to_be_bytes()); // FDT_PROP
    d.extend_from_slice(&4u32.to_be_bytes()); // len
    d.extend_from_slice(&0u32.to_be_bytes()); // nameoff
    d.extend_from_slice(b"reg\0"); // name
    d.extend_from_slice(&[0u8; 4]); // align
    d.extend_from_slice(&0x84000000u32.to_be_bytes()); // FDT_END_NODE
                                                       // strings (kosong)
    d.extend_from_slice(&[0u8; 4]);
    d.extend_from_slice(&[0u8; 4]);
    // Perbaiki total size dan offsets
    let total = d.len() as u32;
    d[8..12].copy_from_slice(&total.to_be_bytes());
    d
}

/// Tulis EFI System Table stub minimal ke memori (untuk EFI stub Linux RISC-V).
/// Hanya header yang valid; kernel akan gagal segera tanpa EFI services nyata.
fn write_efi_system_table_stub(mem: &mut MemoryMap, addr: u64) -> Result<(), String> {
    let mut buf = vec![0u8; 256];
    // EFI_TABLE_HEADER
    buf[0..8].copy_from_slice(&0x5453595320494245u64.to_le_bytes()); // "EFI SYST"
    buf[8..12].copy_from_slice(&0x00020000u32.to_le_bytes()); // revision
    buf[12..16].copy_from_slice(&96u32.to_le_bytes()); // header size
    buf[16..20].copy_from_slice(&0u32.to_le_bytes()); // crc32 (skip)
    buf[20..24].copy_from_slice(&0u32.to_le_bytes()); // reserved
                                                      // FirmwareVendor (pointer, 8 byte) = 0
                                                      // FirmwareRevision = 0
                                                      // ConsoleInHandle, ConIn, ... = 0 (semua null)
                                                      // BootServices, RuntimeServices = 0
                                                      // NumberOfTableEntries = 0
                                                      // ConfigurationTable = 0
    let mut cur = addr;
    for chunk in buf.chunks(8) {
        let mut v = 0u64;
        for (i, b) in chunk.iter().enumerate() {
            v |= (*b as u64) << (8 * i);
        }
        mem.write(cur, chunk.len() as u8, v)
            .map_err(|e: AccessFault| format!("EFI ST write 0x{:x}: {}", cur, e))?;
        cur += chunk.len() as u64;
    }
    Ok(())
}

fn write_checked(mem: &mut MemoryMap, addr: u64, data: &[u8]) -> Result<(), String> {
    let mut cur = addr;
    for chunk in data.chunks(8) {
        let mut v = 0u64;
        for (i, b) in chunk.iter().enumerate() {
            v |= (*b as u64) << (8 * i);
        }
        mem.write(cur, chunk.len() as u8, v)
            .map_err(|e: AccessFault| format!("write 0x{:x}: {}", cur, e))?;
        cur += chunk.len() as u64;
    }
    Ok(())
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

    // Virtio-blk MMIO device di base 0x1_0000_0000 (di atas 4GiB RAM) dengan
    // capacity dari ISO size.
    let iso_size = std::fs::metadata(iso).map_err(|e| format!("{}", e))?.len();
    let capacity_sectors = iso_size / 512;
    let vb = Rc::new(RefCell::new(VirtioBlk::with_image(
        0x1_0000_0000,
        iso_str.as_str(),
    )?));
    let vb_mmio = VirtioBlkMmio::new(vb.clone());
    mem.add_mmio(MmioRegion::new(
        "virtio-blk",
        0x1_0000_0000,
        0x1000,
        Box::new(vb_mmio),
    ))
    .map_err(|e| format!("virtio-blk add_mmio: {}", e))?;
    mem.set_virtio_blk(vb);

    Ok((Box::new(cpu), mem))
}

/// Susun hanya MemoryMap (tanpa CPU) untuk x86 El Torito — dipakai SMP path.
fn build_x86_mem(mut mem: MemoryMap, iso: &Path, opts: &RunOptions) -> Result<MemoryMap, String> {
    let iso_str = iso.to_string_lossy().into_owned();
    let mut f =
        std::fs::File::open(iso).map_err(|e| format!("cannot read '{}': {}", iso.display(), e))?;
    let eltorito = parse_eltorito(&mut f).map_err(|e| format!("ISO '{}': {}", iso.display(), e))?;
    if eltorito.entry.media_type != 0 {
        return Err(format!(
            "ISO '{}' media type {} bukan no-emulation (0)",
            iso.display(),
            eltorito.entry.media_type
        ));
    }
    let bytes = read_boot_image(&mut f, &eltorito.entry, 0x10000)
        .map_err(|e| format!("ISO '{}': {}", iso.display(), e))?;
    if bytes.len() < 512 {
        return Err("ISO terlalu kecil (min 512 byte)".into());
    }
    // Muat boot image ke memori (disk akan dipasang via SmpMachine::set_disk).
    let mut dummy_cpu = X86Cpu::new();
    dummy_cpu
        .load_boot_image(&mut mem, &bytes, 0xE0)
        .map_err(|e| format!("boot image: {}", e.reason))?;
    Ok(mem)
}

/// Jalankan SMP machine (num_cpus > 1).
fn run_smp(dir: &Path, opts: &RunOptions) -> Result<RunOutcome, String> {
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

    let iso = opts
        .boot_iso
        .clone()
        .or_else(|| cfg.iso.as_ref().map(PathBuf::from));
    let Some(iso) = iso else {
        return Err("SMP membutuhkan --boot-iso".into());
    };
    let arch = resolved
        .architecture
        .as_deref()
        .or(resolved.cpu.as_deref())
        .unwrap_or("");
    let is_x86 = arch.contains("x86") || arch.contains("amd64") || arch.contains("i386");
    if !is_x86 {
        return Err(format!("SMP saat ini hanya untuk x86, arch='{}'", arch));
    }

    mem = build_x86_mem(mem, &iso, opts)?;

    let max_steps = opts.max_steps.unwrap_or(50_000);
    let mut smp = SmpMachine::new(opts.num_cpus, mem, max_steps);
    smp.set_serial_stdio(opts.serial);

    // Pasang disk dari ISO (untuk INT 13h).
    let iso_str = iso.to_string_lossy().into_owned();
    let disk = FileDisk::open(&iso_str)?;
    smp.set_disk(Box::new(disk));

    let result = smp.run().map_err(|e| format!("smp machine fault: {}", e))?;

    Ok(RunOutcome {
        summary: format!(
            "SMP {} cores — {} instr / {} cycles — pc=0x{:08x} halted={} steps_per_core={:?}",
            opts.num_cpus,
            result.steps,
            result.cycles,
            result.pc,
            result.halted,
            result.steps_per_core
        ),
        steps: result.steps,
        cycles: result.cycles,
        halted: result.halted,
        console: result.console,
        serial: result.serial,
        snapshot_saved: None,
        transactions_exported: None,
    })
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
