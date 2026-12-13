//! Menjalankan satu machine dari `machine.toml` (slice: RV32 ELF + x86 ISO).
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

/// Opsi satu kali `machine start`.
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub load_elf: Option<PathBuf>,
    pub boot_iso: Option<PathBuf>,
    pub max_steps: Option<u64>,
    /// Stream console UART/BIOS ke stdout (jalur x86).
    pub serial: bool,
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
}

/// Jalankan machine di `dir` (berisi `machine.toml`).
pub fn run(dir: &Path, opts: &RunOptions) -> Result<RunOutcome, String> {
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
        return run_x86_iso(mem, &iso, opts);
    }
    if let Some(elf) = &opts.load_elf {
        return run_rv32_elf(mem, elf, opts);
    }

    Err(
        "tidak ada media boot — berikan `machine start <name> --load-elf <elf>` atau \
         `--boot-iso <iso>` (atau set iso = \"...\" di machine.toml)"
            .into(),
    )
}

fn run_rv32_elf(mut mem: MemoryMap, elf: &Path, opts: &RunOptions) -> Result<RunOutcome, String> {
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
    let max_steps = opts.max_steps.unwrap_or(1_000_000);
    let mut machine = Machine::new(Box::new(cpu), mem, max_steps);
    let result = machine
        .run()
        .map_err(|e| format!("interpreter fault: {}", e))?;
    Ok(outcome(result, opts.serial))
}

fn run_x86_iso(mut mem: MemoryMap, iso: &Path, opts: &RunOptions) -> Result<RunOutcome, String> {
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

    let max_steps = opts.max_steps.unwrap_or(50_000);
    let mut machine = Machine::new(Box::new(cpu), mem, max_steps);
    let result = machine.run().map_err(|e| format!("x86 fault: {:?}", e))?;
    Ok(outcome(result, opts.serial))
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_without_media_reports_clear_error() {
        let dir = std::env::temp_dir().join(format!(
            "mivon_runner_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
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
        let dir = std::env::temp_dir().join(format!(
            "mivon_runner_noram_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("machine.toml"), "[machine]\nname = \"x\"\n").unwrap();
        let err = run(&dir, &RunOptions::default()).unwrap_err();
        assert!(err.contains("tidak punya RAM"), "pesan: {}", err);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
