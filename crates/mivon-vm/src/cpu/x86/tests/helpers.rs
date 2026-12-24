//! Test helpers shared by all x86 CPU test sub-modules.
//! Dipisah dari `tests.rs` agar satu file = satu tanggung jawab.

use crate::cpu::x86::reg::FLAG_IF;
use crate::cpu::x86::X86Cpu;
use crate::cpu::CpuCore;
use crate::mem::{MemoryMap, MemoryPort, RamRegion, RegionKind};
use mivon_core::intern::Symbol;

/// Memory map default 1 MiB untuk test.
pub(crate) fn mem() -> MemoryMap {
    mem_sized(0x10_0000)
}

/// Memory map dengan ukuran custom.
pub(crate) fn mem_sized(size: u64) -> MemoryMap {
    let mut m = MemoryMap::new();
    m.add(RamRegion::new(Symbol::intern("ram"), 0x0, size, RegionKind::Ram, false).unwrap())
        .unwrap();
    m
}

/// Path root repo (untuk mencari ISO).
pub(crate) fn root_of(rel: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .to_path_buf();
    root.join(rel).to_string_lossy().to_string()
}

/// Path ISO Ubuntu untuk test boot. Env `MIVON_UBUNTU_ISO` dulu, fallback repo-root.
/// Test butuh ISO nyata; bila tidak tersedia → None (caller skip).
pub(crate) fn boot_iso_path() -> Option<String> {
    if let Ok(p) = std::env::var("MIVON_UBUNTU_ISO") {
        if std::path::Path::new(&p).is_file() {
            return Some(p);
        }
        eprintln!("skip: MIVON_UBUNTU_ISO={p} tidak ada");
    }
    let pb = root_of("ubuntu-26.04.1-desktop-amd64.iso");
    if std::path::Path::new(&pb).is_file() {
        return Some(pb);
    }
    eprintln!(
        "skip: ubuntu ISO tidak ada di repo root (set MIVON_UBUNTU_ISO / unduh via BOOT_ISO_URL)"
    );
    None
}

/// Muat opcode mentah ke 0x7c00, CS:IP = 0:0x7c00.
pub(crate) fn load(m: &mut MemoryMap, code: &[u8]) -> X86Cpu {
    let mut cpu = X86Cpu::new();
    cpu.load_boot_sector(m, code).unwrap();
    cpu
}

/// Jalankan maksimal `n` instruksi, berhenti jika halted.
pub(crate) fn run(cpu: &mut X86Cpu, m: &mut MemoryMap, n: usize) {
    for _ in 0..n {
        let _ = cpu.step(m).unwrap();
        if cpu.halted {
            break;
        }
    }
}

/// Long-mode CPU dengan identity-map 4KB pertama (PML4→PDPT→PD→PT).
pub(crate) fn lm_cpu(m: &mut MemoryMap) -> X86Cpu {
    let mut cpu = long_mode_cpu(m);
    // Identity-map 4KB pertama (PML4→PDPT→PD→PT) agar fetch di lin 0 lolos paging.
    m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD 0x3000
    m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0]  → PT 0x4000
    m.write(0x4000, 8, 3).unwrap(); // PT[0]  → 0x0 present
                                    // GDT dengan code segment 64-bit (L-bit set) di selector 0x08.
    cpu.gdt_cache = vec![0u8; 16];
    cpu.gdt_cache[13] = 0x9A; // access byte (present, ring 0, code, exec, read)
    cpu.gdt_cache[14] = 0xAF; // limit high + flags: L-bit=1, G=1
    cpu.cs = 0x08;
    cpu
}

/// CPU protected mode 32-bit (CR0.PE=1, GDT/IDT dummy, IF aktif).
pub(crate) fn pmode_cpu(m: &mut MemoryMap) -> X86Cpu {
    let mut cpu = X86Cpu::new();
    cpu.pmode = true;
    cpu.cr[0] = 1;
    cpu.cs = 0x08;
    cpu.ds = 0x10;
    cpu.es = 0x10;
    cpu.ss = 0x10;
    cpu.gdt_base = 0;
    cpu.gdt_limit = 0xFFFF;
    cpu.gdt_cache = vec![0u8; 32];
    cpu.gpr[4] = 0x8000; // ESP
    cpu.idt_base = 0x1000;
    cpu.idt_limit = 0x7FF;
    cpu.set_flag(FLAG_IF, true);
    let gate = [0x00u8, 0x20, 0x08, 0x00, 0x00, 0x8E, 0x00, 0x00];
    for (i, b) in gate.iter().enumerate() {
        m.write(0x1000 + 0x20 * 8 + i as u64, 1, *b as u64).unwrap();
    }
    for (i, b) in [0xb0u8, 0x42, 0xcf].iter().enumerate() {
        m.write(0x2000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu
}

/// CPU long mode (PAE + paging + EFER.LME).
pub(crate) fn long_mode_cpu(m: &mut MemoryMap) -> X86Cpu {
    let mut cpu = pmode_cpu(m);
    // PML4 0x1000 → PDPT 0x2000
    m.write(0x1000, 8, 0x2000 | 3).unwrap();
    // PDPT[1] (0x40000000..) → PD 0x3000
    m.write(0x2000 + 8, 8, 0x3000 | 3).unwrap();
    cpu.cr[3] = 0x1000;
    cpu.cr[4] |= 0x20; // PAE
    cpu.cr[0] |= 0x8000_0000; // PG
    cpu.msr.insert(0xC000_0080, 0x100); // EFER.LME
    cpu
}

/// CPU long mode + identity-map 4KB pertama (untuk fetch di lin 0).
pub(crate) fn rex_cpu(m: &mut MemoryMap) -> X86Cpu {
    let mut cpu = long_mode_cpu(m);
    // Identity-map 4KB pertama (PML4→PDPT→PD→PT) agar instruksi di
    // cs:ip (lin 0) bisa di-fetch melewati paging 4-level.
    m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD 0x3000
    m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0]  → PT 0x4000
    m.write(0x4000, 8, 3).unwrap(); // PT[0]  → 0x0 present
    cpu
}
