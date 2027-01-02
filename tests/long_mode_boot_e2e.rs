//! E2E: boot sequence x86-64 dari real mode → protected mode → long mode →
//! eksekusi kode 64-bit kernel.
//!
//! Mensimulasikan jalur boot yang dilakukan boot loader (GRUB) sebelum
//! kernel 64-bit dieksekusi:
//!   1. Protected mode: CR0.PE=1, lgdt, lidt (mulai dari pmode_cpu)
//!   2. Paging: CR4.PAE=1, CR3=PML4 base, EFER.LME via wrmsr
//!   3. Long mode: CR0.PG=1 → long_mode_active
//!   4. Far jump ke CS 64-bit (L-bit) → cs64=true
//!   5. Eksekusi instruksi 64-bit (mov rax, imm64, add rax, rbx)
//!
//! File ini hanya berisi test e2e long mode boot. Dekoder/interpreter ada
//! di crates/mivon-vm/src/cpu/x86/ (ops.rs, exec.rs, group0f.rs, step.rs).

use mivon_core::intern::Symbol;
use mivon_vm::cpu::x86::reg::{FLAG_CF, FLAG_IF};
use mivon_vm::cpu::x86::X86Cpu;
use mivon_vm::cpu::CpuCore;
use mivon_vm::mem::{MemoryMap, MemoryPort, RamRegion, RegionKind};

fn mem_1mb() -> MemoryMap {
    let mut m = MemoryMap::new();
    let region =
        RamRegion::new(Symbol::intern("ram"), 0x0, 0x10_0000, RegionKind::Ram, true).unwrap();
    m.add(region).unwrap();
    m
}

fn write_bytes(m: &mut MemoryMap, base: u64, bytes: &[u8]) -> Result<(), String> {
    for (i, &b) in bytes.iter().enumerate() {
        m.write(base + i as u64, 1, b as u64)
            .map_err(|e| format!("write 0x{:x}: {}", base + i as u64, e))?;
    }
    Ok(())
}

/// Urutan boot lengkap: protected → long mode → kode 64-bit.
#[test]
fn long_mode_boot_full_sequence() {
    let mut m = mem_1mb();
    let mut cpu = X86Cpu::new();

    // ── State awal: protected mode (seperti setelah boot loader masuk pmode) ──
    assert!(!cpu.long_mode_active());
    assert!(!cpu.cs64);

    cpu.pmode = true;
    cpu.cr[0] = 1; // PE=1
    cpu.cs = 0x08;
    cpu.ds = 0x10;
    cpu.es = 0x10;
    cpu.ss = 0x10;
    cpu.gdt_base = 0x1000;
    cpu.gdt_limit = 15;
    cpu.gdt_cache = vec![0u8; 16];
    cpu.idt_base = 0x2000;
    cpu.idt_limit = 0x7FF;

    // GDT: entry 0 = null, entry 1 = 64-bit code segment (selector 0x08, L-bit)
    // Byte 7 = base high = 0x00 (base = 0). Byte 6 = 0xAF (L-bit=1, G=1).
    let gdt_entry_64 = [0xFF, 0xFF, 0x00, 0x00, 0x00, 0x9A, 0xAF, 0x00];
    write_bytes(&mut m, 0x1000, &[0; 8]).unwrap(); // null descriptor
    write_bytes(&mut m, 0x1008, &gdt_entry_64).unwrap();
    cpu.gdt_cache = [&[0u8; 8][..], &gdt_entry_64].concat();
    // PML4 @ 0x3000 → PDPT @ 0x4000 → PD @ 0x5000 → PT @ 0x6000 → phys 0
    m.write(0x3000, 8, 0x4000 | 3).unwrap();
    m.write(0x4000, 8, 0x5000 | 3).unwrap();
    m.write(0x5000, 8, 0x6000 | 3).unwrap();
    m.write(0x6000, 8, 3).unwrap();

    // ── 2. mov cr4, eax → CR4.PAE ──
    // mov eax, 0x20 (B8 20 00 00 00) — opsz=32 in pmode, no 0x66 needed
    // mov cr4, eax (0F 22 E0)
    write_bytes(
        &mut m,
        0x0,
        &[0xB8, 0x20, 0x00, 0x00, 0x00, 0x0F, 0x22, 0xE0],
    )
    .unwrap();
    cpu.ip = 0;
    cpu.pf_valid = false;
    cpu.step(&mut m).unwrap(); // mov eax
    cpu.step(&mut m).unwrap(); // mov cr4
    assert_eq!(cpu.cr[4], 0x20, "CR4.PAE harus diset");
    assert!(!cpu.long_mode_active(), "PG belum aktif → belum long mode");

    // ── 3. mov cr3, eax → PML4 base ──
    // mov eax, 0x3000 (B8 00 30 00 00)
    // mov cr3, eax (0F 22 D8)
    write_bytes(
        &mut m,
        0x8,
        &[0xB8, 0x00, 0x30, 0x00, 0x00, 0x0F, 0x22, 0xD8],
    )
    .unwrap();
    cpu.ip = 8;
    cpu.pf_valid = false;
    cpu.step(&mut m).unwrap(); // mov eax
    cpu.step(&mut m).unwrap(); // mov cr3
    assert_eq!(cpu.cr[3], 0x3000, "CR3 = PML4 base");
    assert!(!cpu.long_mode_active(), "PG belum aktif → belum long mode");

    // ── 4. wrmsr → EFER.LME ──
    // mov ecx, 0xC0000080 (B9 80 00 00 C0)
    // mov eax, 0x100 (B8 00 01 00 00)
    // mov edx, 0 (BA 00 00 00 00)
    // wrmsr (0F 30)
    write_bytes(
        &mut m,
        0x10,
        &[
            0xB9, 0x80, 0x00, 0x00, 0xC0, 0xB8, 0x00, 0x01, 0x00, 0x00, 0xBA, 0x00, 0x00, 0x00,
            0x00, 0x0F, 0x30,
        ],
    )
    .unwrap();
    cpu.ip = 0x10;
    cpu.pf_valid = false;
    for _ in 0..6 {
        cpu.step(&mut m).unwrap();
    }
    assert_eq!(
        *cpu.msr.get(&0xC000_0080).unwrap(),
        0x100,
        "EFER.LME harus diset"
    );
    assert!(!cpu.long_mode_active(), "PG masih mati → belum long mode");

    // ── 5. mov cr0, eax → CR0.PG + PE ── long mode aktif ──
    // mov eax, 0x8000_0001 (B8 01 00 00 80)
    // mov cr0, eax (0F 22 C0)
    write_bytes(
        &mut m,
        0x1e,
        &[0xB8, 0x01, 0x00, 0x00, 0x80, 0x0F, 0x22, 0xC0],
    )
    .unwrap();
    cpu.ip = 0x1e;
    cpu.pf_valid = false;
    cpu.step(&mut m).unwrap(); // mov eax
    cpu.step(&mut m).unwrap(); // mov cr0 → PG aktif, long_mode_active
    assert!(
        cpu.long_mode_active(),
        "long mode harus aktif setelah CR0.PG"
    );
    assert_eq!(
        cpu.cr[0] & 0x8000_0001,
        0x8000_0001,
        "CR0.PG+PE harus aktif"
    );
    assert!(!cpu.cs64, "cs64 belum di-set (belum far jump)");

    // ── 6. Far jump ke CS 64-bit (selector 0x08, offset 0x100) ──
    // jmp 0x0008:0x0100 (EA 00 01 00 00 08 00)
    write_bytes(&mut m, 0x26, &[0xEA, 0x00, 0x01, 0x00, 0x00, 0x08, 0x00]).unwrap();
    cpu.ip = 0x26;
    cpu.pf_valid = false;
    cpu.step(&mut m).unwrap(); // far jump
    assert!(cpu.cs64, "far jump ke CS 64-bit → cs64");
    assert_eq!(cpu.cs, 0x0008);
    assert_eq!(cpu.ip, 0x0100);
    assert!(cpu.long_mode_active());

    // ── 7. Eksekusi instruksi 64-bit di long mode ──
    // mov rax, 0xDEAD_BEEF_CAFE_1234 (48 B8 imm64)
    let imm: u64 = 0xDEAD_BEEF_CAFE_1234;
    let mut bytes = vec![0x48, 0xB8];
    bytes.extend_from_slice(&imm.to_le_bytes());
    write_bytes(&mut m, 0x0100, &bytes).unwrap();
    cpu.ip = 0x0100;
    cpu.pf_valid = false;
    cpu.step(&mut m).unwrap();
    assert!(
        !cpu.halted,
        "tidak boleh halted di long mode: {}",
        cpu.halt_reason
    );
    assert_eq!(
        cpu.r64(0),
        imm,
        "mov rax, imm64 di long mode harus berhasil"
    );

    // ── 8. Tambah instruksi 64-bit lain (add rax, rbx) ──
    // mov rbx, 1 (48 BB 01 00 00 00 00 00 00 00)
    // add rax, rbx (48 03 C3) — 0x03 = ADD r64, r/m64, ModRM reg=rax dst, rm=rbx src
    write_bytes(
        &mut m,
        0x010A,
        &[0x48, 0xBB, 0x01, 0, 0, 0, 0, 0, 0, 0, 0x48, 0x03, 0xC3],
    )
    .unwrap();
    cpu.ip = 0x010A;
    cpu.pf_valid = false;
    cpu.step(&mut m).unwrap(); // mov rbx
    cpu.step(&mut m).unwrap(); // add rax, rbx
    assert_eq!(
        cpu.r64(0),
        imm.wrapping_add(1),
        "add rax, rbx di long mode harus berhasil"
    );

    eprintln!("Long mode boot e2e: OK — protected→long mode→64-bit code dieksekusi");
}

/// Regresi: tanpa EFER.LME, CR0.PG tidak mengaktifkan long mode (LMA=0).
#[test]
fn long_mode_pg_without_lme_is_not_long_mode() {
    let mut m = mem_1mb();
    let mut cpu = X86Cpu::new();
    cpu.pmode = true;
    cpu.cr[0] = 1;
    cpu.cr[4] = 0x20; // PAE
    cpu.cr[3] = 0x3000;
    // Tidak ada wrmsr EFER.LME → LME=0
    m.write(0x3000, 8, 0x4000 | 3).unwrap();
    m.write(0x4000, 8, 0x5000 | 3).unwrap();
    m.write(0x5000, 8, 0x6000 | 3).unwrap();
    m.write(0x6000, 8, 3).unwrap();

    // mov eax, 0x8000_0001; mov cr0, eax → PG aktif tapi LME=0 → bukan long mode
    write_bytes(
        &mut m,
        0x0,
        &[0xB8, 0x01, 0x00, 0x00, 0x80, 0x0F, 0x22, 0xC0],
    )
    .unwrap();
    cpu.ip = 0;
    cpu.pf_valid = false;
    cpu.step(&mut m).unwrap();
    cpu.step(&mut m).unwrap();

    assert_eq!(cpu.cr[0] & 0x8000_0000, 0x8000_0000, "CR0.PG aktif");
    assert!(
        !cpu.long_mode_active(),
        "PG tanpa LME → bukan long mode (LMA=0)"
    );
}

/// Regresi: PAE tanpa paging tidak mengaktifkan long mode.
#[test]
fn long_mode_pae_without_pg_is_not_long_mode() {
    let m = mem_1mb();
    let mut cpu = X86Cpu::new();
    cpu.pmode = true;
    cpu.cr[0] = 1;
    cpu.cr[4] = 0x20; // PAE
    cpu.cr[3] = 0x3000;
    *cpu.msr.entry(0xC000_0080).or_insert(0) |= 0x100; // LME=1
                                                       // Tidak ada CR0.PG → bukan long mode

    assert!(
        !cpu.long_mode_active(),
        "PAE+LME tanpa PG → bukan long mode"
    );
}

/// FLAG_IF default aktif pada X86Cpu::new.
#[test]
fn long_mode_boot_flags_if_default() {
    let cpu = X86Cpu::new();
    assert_eq!(cpu.flags & FLAG_IF, FLAG_IF, "IF harus aktif default");
    assert_eq!(cpu.flags & FLAG_CF, 0, "CF harus mati default");
}
