use crate::cpu::x86::disk::FileDisk;
use crate::cpu::x86::disk::X86Disk;
use crate::cpu::x86::reg::{
    FLAG_AF, FLAG_CF, FLAG_DF, FLAG_IF, FLAG_OF, FLAG_PF, FLAG_SF, FLAG_TF, FLAG_ZF,
};
use crate::cpu::x86::X86Cpu;
use crate::cpu::x86::VGA_TEXT_SIZE;
use crate::cpu::CpuCore;
use crate::cpu::CpuFault;
use crate::mem::MemoryPort;
use crate::mem::{MemoryMap, RamRegion, RegionKind};
use crate::pic::{PIC1_CMD, PIC1_DATA};
use crate::pit::{PIT_CH0, PIT_CH1, PIT_CH2, PIT_CMD};
use helpers::{boot_iso_path, lm_cpu, load, mem, mem_sized, rex_cpu, root_of, run};
use mivon_core::intern::Symbol;

pub mod alu;
mod helpers;

#[test]
fn test_uart_out_dx_captures_serial() {
    // mov dx, 0x3f8; mov al, 'A'; out dx, al; hlt
    let code = [0xba, 0xf8, 0x03, 0xb0, b'A', 0xee, 0xf4];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.uart.out, b"A");
    assert_eq!(cpu.serial_output(), b"A");
}

#[test]
fn test_uart_in_lsr_reports_ready() {
    // mov dx, 0x3fd; in al, dx; hlt
    let code = [0xba, 0xfd, 0x03, 0xec, 0xf4];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    assert_eq!(cpu.r8(0) & 0x60, 0x60, "THRE + TEMT");
}

#[test]
fn test_uart_out_dx_ax_writes_low_byte() {
    // mov dx, 0x3f8; mov ax, 0x41; out dx, ax; hlt
    let code = [0xba, 0xf8, 0x03, 0xb8, 0x41, 0x00, 0xef, 0xf4];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.uart.out, b"A", "out dx, ax menulis byte rendah");
}

#[test]
fn test_uart_dlab_via_out_instruction() {
    // mov dx,0x3fb; mov al,0x80; out dx,al; mov dx,0x3f8;
    // mov al,1; out dx,al; hlt  → tulis DLL, bukan THR.
    let code = [
        0xba, 0xfb, 0x03, 0xb0, 0x80, 0xee, 0xba, 0xf8, 0x03, 0xb0, 0x01, 0xee, 0xf4,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 7);
    assert!(cpu.uart.out.is_empty(), "DLAB: offset 0 = DLL, bukan THR");
    assert_eq!(cpu.uart.read(0, 1), 0x01, "DLL tersimpan");
}

#[test]
fn test_non_uart_port_does_not_emit() {
    // mov dx, 0x300; mov al, 'X'; out dx, al; hlt
    let code = [0xba, 0x00, 0x03, 0xb0, b'X', 0xee, 0xf4];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert!(cpu.uart.out.is_empty(), "port non-COM1 diabaikan");
}

/// REX.W 64-bit operand MEMORI lewat RIP-relative: `mov rax, [rip + disp32]`.
/// Langsung menutupi roadmap x86-64 gap #1:
/// "REX.W + RIP-relative addressing untuk operand memori di long mode
/// (tes unit: read + write 64-bit)".
#[test]
fn test_rex_w_rip_relative_read64() {
    let mut m = mem();
    let mut cpu = rex_cpu(&mut m);
    // Data 64-bit di lin 0x100 (identity-map 4KB pertama → phys 0x100).
    let value: u64 = 0x1122_3344_5566_7788;
    m.write(0x100, 8, value).unwrap();
    // Instruksi di lin 0: 48 8b 05 <disp32> = mov rax, [rip + disp32].
    // next_RIP setelah instruksi 7 byte = 7; disp32 = 0x100 - 7 = 0xF9.
    let code = [0x48u8, 0x8b, 0x05, 0xF9, 0x00, 0x00, 0x00];
    for (i, &b) in code.iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert!(
        !cpu.halted,
        "tidak boleh halted, alasan={}",
        cpu.halt_reason
    );
    assert_eq!(cpu.r64(0), value, "mov rax,[rip+disp32] harus baca 64-bit");
}

/// REX.W 64-bit operand MEMORI lewat RIP-relative: `mov [rip + disp32], rax`.
#[test]
fn test_rex_w_rip_relative_write64() {
    let mut m = mem();
    let mut cpu = rex_cpu(&mut m);
    let value: u64 = 0xDEAD_BEEF_CAFE_1234;
    cpu.r64_set(0, value); // rax = value
                           // Instruksi di lin 0: 48 89 05 <disp32> = mov [rip + disp32], rax.
                           // disp32 = 0x100 - 7 = 0xF9.
    let code = [0x48u8, 0x89, 0x05, 0xF9, 0x00, 0x00, 0x00];
    for (i, &b) in code.iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert!(
        !cpu.halted,
        "tidak boleh halted, alasan={}",
        cpu.halt_reason
    );
    let back = m.read(0x100, 8).expect("baca data kembali");
    assert_eq!(back, value, "mov [rip+disp32], rax harus tulis 64-bit");
}

#[test]
fn test_snapshot_restores_uart_state() {
    let mut cpu = X86Cpu::new();
    cpu.uart.write(3, 1, 0x80); // DLAB
    cpu.uart.write(0, 1, 0x01); // DLL
    cpu.uart.write(3, 1, 0x03); // 8N1
    cpu.uart.write(0, 1, b'Z' as u64);

    let blob = cpu.snapshot().expect("snapshot x86");
    let mut restored = X86Cpu::new();
    restored.restore(&blob).expect("restore x86");

    assert_eq!(restored.uart.out, b"Z");
    assert_eq!(restored.uart.read(3, 1), 0x03, "LCR ikut snapshot");
    // DLL tetap tersimpan: DLAB + baca offset 0.
    restored.uart.write(3, 1, 0x80);
    assert_eq!(restored.uart.read(0, 1), 0x01, "DLL ikut snapshot");
}

#[test]
fn test_mov_imm_and_jcc() {
    // b8 34 12 (mov ax, 0x1234); 3c 34 (cmp al, 0x34 → ZF); 75 02 (jnz +2, TIDAK diambil →
    // fall-through ke mov); b8 99 00 (mov ax, 0x99)
    let code = [0xb8, 0x34, 0x12, 0x3c, 0x34, 0x75, 0x02, 0xb8, 0x99, 0x00];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4); // mov, cmp, (jnz tidak diambil), mov ax=0x99
    assert_eq!(cpu.r16(0), 0x99, "ax harus 0x99 (jcc tidak diambil)");
}

#[test]
fn test_push_pop_call_ret() {
    // b8 99 00 (mov ax, 0x99); e8 06 00 (call sub di 0x7c0c); eb fe (jmp -2, "setelah call");
    // 00 00 00 00 (padding); b8 2a 00 (mov ax, 0x2a); c3 (ret → kembali ke 0x7c06)
    let code = [
        0xb8, 0x99, 0x00, // 0x7c00: mov ax, 0x99
        0xe8, 0x06, 0x00, // 0x7c03: call +6 → 0x7c0c
        0xeb, 0xfe, // 0x7c06: jmp -2 (return address dari call)
        0x00, 0x00, 0x00, 0x00, // padding
        0xb8, 0x2a, 0x00, // 0x7c0c: mov ax, 0x2a
        0xc3, // 0x7c0f: ret
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4); // mov, call, mov ax=0x2a, ret
    assert_eq!(cpu.r16(0), 0x2a, "call/ret harus kembali ke mov ax,0x2a");
}

#[test]
fn test_opsize_prefix_32bit() {
    // 66 b8 78 56 34 12 (mov eax, 0x12345678); 66 50 (push eax); 66 58 (pop eax)
    let code = [0x66, 0xb8, 0x78, 0x56, 0x34, 0x12, 0x66, 0x50, 0x66, 0x58];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    assert_eq!(cpu.r32(0), 0x1234_5678, "push/pop 32-bit harus bulat");
}

#[test]
fn test_mem_mov_and_segment_override() {
    // be 00 80 (mov si, 0x8000); 2e 8a 04 (mov al, [cs:si]); 8a 04 (mov al, [ds:si])
    let code = [0xbe, 0x00, 0x80, 0x2e, 0x8a, 0x04, 0x8a, 0x04];
    let mut m = mem();
    m.write(0x8000, 1, 0x42).unwrap(); // [cs:si] dengan cs=0 → 0x8000
    m.write(0x8080, 1, 0x24).unwrap(); // [ds:si] dengan ds=8 → 0x8080
    let mut cpu = load(&mut m, &code);
    cpu.ds = 0x0008;
    run(&mut cpu, &mut m, 3);
    assert_eq!(cpu.r8(0), 0x24, "al = [ds:si] (0x8080) = 0x24");
}

#[test]
fn test_lodsb_int10_output() {
    // be 0c 7c (mov si, 0x7c0c → data); ac (lodsb); b4 0e (mov ah, 0x0e); cd 10 (int 10h);
    // 3c 00 (cmp al,0); 75 f7 (jnz -9) — data 'A' di 0x7c0c, 0x00 di 0x7c0d
    let code = [
        0xbe, 0x0c, 0x7c, 0xac, 0xb4, 0x0e, 0xcd, 0x10, 0x3c, 0x00, 0x75, 0xf7, b'A', 0x00,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 6); // loop sekali: tulis 'A', al=0 → stop
    assert_eq!(cpu.out, vec![b'A'], "INT 10h AH=0E harus output 'A'");
}
#[ignore]
#[test]
fn test_int13_extended_read_iso_mbr() {
    // INT 13h AH=42 dengan DAP di DS:SI — baca sektor 0 dari ISO
    let Some(iso) = boot_iso_path() else { return };
    let mut cpu = X86Cpu::new();
    cpu.disk = Some(Box::new(FileDisk::open(&iso).expect("open iso")));
    let mut m = mem();
    cpu.es = 0x1000;
    // DAP 16-byte: size=16@0, count=1@2, off=0@4, seg=0x1000@6, lba=0@8
    m.write(0x0, 1, 16).unwrap();
    m.write(0x1, 1, 0).unwrap();
    m.write(0x2, 1, 1).unwrap();
    m.write(0x4, 1, 0x00).unwrap();
    m.write(0x5, 1, 0x00).unwrap();
    m.write(0x6, 1, 0x00).unwrap();
    m.write(0x7, 1, 0x10).unwrap(); // seg = 0x1000
    m.write(0x8, 1, 0).unwrap();
    m.write(0x9, 1, 0).unwrap();
    m.write(0xa, 1, 0).unwrap();
    m.write(0xb, 1, 0).unwrap();
    let code = [0xcd, 0x13];
    let mut cpu2 = load(&mut m, &code);
    cpu2.disk = cpu.disk.take();
    cpu2.ds = 0;
    cpu2.si_set(0);
    cpu2.r8h_set(0, 0x42); // AH=0x42 di CPU yang benar (cpu2), bukan cpu
    run(&mut cpu2, &mut m, 1);
    assert!(!cpu2.cf(), "INT 13h AH=42 harus sukses");
    // sektor 0 (MBR) terbaca di 0x1000:0
    let b = m.read(0x10000, 1).unwrap();
    assert_eq!(b, 0xeb, "MBR byte pertama = 0xeb (jmp short)");
    // signature 55 aa — read(510,2) little-endian = 0xaa55
    let sig = m.read(0x10000 + 510, 2).unwrap();
    assert_eq!(sig, 0xaa55, "MBR signature (little-endian)");
}

/// E2E: eksekusi MBR asli ISO (ISOLINUX hybrid) — beberapa instruksi pertama.
#[ignore]
#[test]
fn test_boot_iso_mbr_executes() {
    let Some(iso) = boot_iso_path() else { return };
    let mut file = std::fs::File::open(&iso).expect("open");
    let mut mbr = [0u8; 512];
    use std::io::Read;
    file.read_exact(&mut mbr).expect("read mbr");
    assert_eq!(mbr[510], 0x55);
    assert_eq!(mbr[511], 0xaa);
    let mut m = mem();
    let mut cpu = load(&mut m, &mbr);
    cpu.disk = Some(Box::new(FileDisk::open(&iso).expect("disk")));
    // jmp 0x65; nop...; boot sector ISOLINUX — harus jalan tanpa fault
    let mut ok = 0;
    for _ in 0..40 {
        match cpu.step(&mut m) {
            Ok(_) => ok += 1,
            Err(e) => panic!("fault @0x{:x}: {}", cpu.pc(), e.reason),
        }
        if cpu.halted {
            break;
        }
    }
    assert!(
        ok >= 10,
        "MBR harus mengeksekusi >= 10 instruksi, dapat {}",
        ok
    );
    // IP harus maju melewati header (jmp 0x65) dan memanggil INT 13h
    assert!(
        cpu.ip > 0x65,
        "IP harus melewati jmp awal, ip=0x{:x}",
        cpu.ip
    );
}

/// E2E: GRUB boot.img (El Torito LBA 667) — eksekusi dengan INT 13h AH=42.
#[ignore]
#[test]
fn test_boot_grub_bootimg_executes() {
    let Some(iso) = boot_iso_path() else { return };
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(&iso).expect("open");
    file.seek(SeekFrom::Start(667 * 2048)).expect("seek");
    let mut img = [0u8; 4096];
    file.read_exact(&mut img).expect("read boot img");
    let mut m = mem();
    let mut cpu = load(&mut m, &img);
    cpu.disk = Some(Box::new(FileDisk::open(&iso).expect("disk")));
    // boot.img: call next / jmp; ...; xor ax,ax; mov ss,ax; mov sp,0x6000; ...
    let mut ok = 0;
    for _ in 0..80 {
        match cpu.step(&mut m) {
            Ok(_) => ok += 1,
            Err(e) => panic!("fault @0x{:x}: {}", cpu.pc(), e.reason),
        }
        if cpu.halted {
            break;
        }
    }
    assert!(
        ok >= 20,
        "GRUB boot.img harus mengeksekusi >= 20 instruksi, dapat {}",
        ok
    );
}

#[test]
fn test_cpuid_leaf0_vendor() {
    // CPUID leaf 0 → vendor string "GenuineIntel"
    let code = [
        0x31, 0xc0, // xor eax, eax  (eax = 0)
        0x0f, 0xa2, // cpuid
        0x90, // nop (placeholder)
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    // EBX=0x756e6547 ('uneG'), EDX=0x49656e69 ('ineI'), ECX=0x6c65746e ('ntel')
    assert_eq!(cpu.r32(1), 0x756e_6547, "EBX vendor 'uneG'");
    assert_eq!(cpu.r32(3), 0x4965_6e69, "EDX vendor 'ineI'");
    assert_eq!(cpu.r32(2), 0x6c65_746e, "ECX vendor 'ntel'");
    // Vendor string utuh "GenuineIntel" (little-endian per 4-byte reg).
    let mut v: Vec<u8> = Vec::new();
    v.extend_from_slice(&cpu.r32(1).to_le_bytes());
    v.extend_from_slice(&cpu.r32(3).to_le_bytes());
    v.extend_from_slice(&cpu.r32(2).to_le_bytes());
    assert_eq!(String::from_utf8_lossy(&v), "GenuineIntel");
}

#[test]
fn test_cpuid_leaf1_features() {
    // CPUID leaf 1 → features + stepping
    // Real mode: xor eax, eax + mov al, 1 (set low byte saja, 0 extend ke 32-bit)
    let code = [
        0x31, 0xc0, // xor eax, eax
        0xb0, 0x01, // mov al, 1 → eax = 1
        0x0f, 0xa2, // cpuid
        0x90, // nop
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    // EDX harus punya FPU(0), TSC(4), CX8(8), SSE(25), SSE2(26)
    let edx = cpu.r32(3);
    assert!(edx & (1 << 0) != 0, "FPU bit harus set");
    assert!(edx & (1 << 4) != 0, "TSC bit harus set");
    assert!(edx & (1 << 25) != 0, "SSE bit harus set");
    assert!(edx & (1 << 26) != 0, "SSE2 bit harus set");
}

#[test]
fn test_cpuid_leaf_extended() {
    // CPUID leaf 0x80000001 → extended features (LM bit)
    let code = [
        0x66, 0xb8, 0x01, 0x00, 0x00, 0x80, // mov eax, 0x80000001
        0x0f, 0xa2, // cpuid
        0x90, // nop
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    let edx = cpu.r32(3);
    assert!(edx & (1 << 29) != 0, "Long Mode bit harus set");
    assert!(edx & (1 << 20) != 0, "NX bit harus set");
}

#[test]
fn test_ff3_call_far_real_mode() {
    // ff 1e 00 90 = ff /3 mod=00 rm=110 → [disp16] 0x9000 (DS).
    // Real mode (opsz 16): [0x9000] = off 16-bit, [0x9002] = cs 16-bit.
    // Sebelum lompat: push CS lalu push IP (return address).
    let code = [0xff, 0x1e, 0x00, 0x90, 0x90];
    let mut m = mem();
    m.write(0x9000, 2, 0x2000).unwrap();
    m.write(0x9002, 2, 0x1234).unwrap();
    let mut cpu = load(&mut m, &code); // cs=0, ip=0x7c00, ss=0, sp=0x7c00
    run(&mut cpu, &mut m, 1);
    assert_eq!(cpu.cs, 0x1234, "cs = 0x1234 (segmen target)");
    assert_eq!(cpu.ip, 0x2000, "ip = 0x2000 (offset target)");
    assert_eq!(cpu.pc(), 0x1234 * 16 + 0x2000);
    // Return frame di stack (atas→bawah): IP 0x7c04, CS 0x0000.
    let sp = cpu.sp();
    assert_eq!(sp, 0x7c00 - 4, "sp turun 4 (2 push 16-bit)");
    let b = m.read(sp as u64, 2).unwrap();
    assert_eq!(b, 0x7c04, "ret IP = instruksi setelah ff /3");
    let b = m.read((sp as u64) + 2, 2).unwrap();
    assert_eq!(b, 0x0000, "ret CS = 0 (asli)");
}

#[test]
fn test_ff3_call_far_pmode_cs_eip() {
    // Protected mode: ff /3 dengan opsz 32 — [ea] = EIP 32-bit, [ea+4] = CS.
    // Setup: masuk pmode manual (cr0 bit0). modrm 00_011_101 = mod=00 rm=101
    // → [disp32] (32-bit addressing, bukan SIB).
    // Arahkan CS ke segmen 8 (flat, seperti GRUB pmode), EIP = 0x100000.
    let mut m = mem();
    // Buat regs: mem[0x2000] = EIP(4B), mem[0x2004] = CS(2B)
    m.write(0x2000, 4, 0x100_000).unwrap();
    m.write(0x2004, 2, 0x0008).unwrap();
    // code: ff 1d <disp32=0x2000> → call far [ds:0x2000]
    let code = [0xff, 0x1d, 0x00, 0x20, 0x00, 0x00, 0x90];
    let mut cpu = load(&mut m, &code);
    cpu.cr[0] = 1; // PE bit → pmode
    cpu.pmode = true;
    cpu.sp_set(0x7ff0); // ESP di bawah 1MB (stack pmode)
    run(&mut cpu, &mut m, 1);
    assert_eq!(cpu.cs, 0x0008, "cs = 0x8 (selector flat)");
    assert_eq!(cpu.ip, 0x100_000, "eip = 0x100000");
    // Frame: [esp] = EIP ret (0x7c06), [esp+4] = CS (0).
    let esp = cpu.sp();
    assert_eq!(esp, 0x7ff0 - 8, "esp turun 8 (push32 x2)");
    assert_eq!(
        m.read(esp as u64, 4).unwrap(),
        0x7c06,
        "ret EIP = instruksi setelah ff /3"
    );
    assert_eq!(
        m.read((esp as u64) + 4, 4).unwrap(),
        0x0000,
        "ret CS (32-bit slot) = 0"
    );
}

#[test]
fn test_bt_group() {
    // BT/BTS/BTR/BTC register dest (0f a3/ab/b3/bb).
    // eax=0x2000 (bit13); ecx=13; lalu ecx=14 utk bts/btr/btc bit14.
    let code = [
        0xb8, 0x00, 0x20, 0x00, 0x00, // mov eax, 0x2000
        0xb9, 0x0d, 0x00, 0x00, 0x00, // mov ecx, 13
        0x0f, 0xa3, 0xc8, // bt eax, ecx
        0x0f, 0xab, 0xc8, // bts eax, ecx (bit13 tetap 1)
        0xb9, 0x0e, 0x00, 0x00, 0x00, // mov ecx, 14
        0x0f, 0xab, 0xc8, // bts eax, ecx (bit14 0->1, CF=0)
        0x0f, 0xb3, 0xc8, // btr eax, ecx (bit14 hapus, CF=1)
        0x0f, 0xbb, 0xc8, // btc eax, ecx (bit14 0->1, CF=0)
        0x90,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    cpu.pmode = true; // opsz 32
    cpu.cr[0] = 1;
    run(&mut cpu, &mut m, 3); // mov, mov, bt
    assert!(cpu.flag(FLAG_CF), "bt bit13 (0x2000) → CF=1");
    assert_eq!(cpu.r32(0), 0x2000, "bt tidak mengubah dest");
    run(&mut cpu, &mut m, 1); // bts bit13
    assert!(cpu.flag(FLAG_CF), "bts ke bit yang sudah set → CF=1");
    run(&mut cpu, &mut m, 2); // mov ecx,14 + bts bit14
    assert!(!cpu.flag(FLAG_CF), "bts ke bit kosong → CF=0");
    assert_eq!(cpu.r32(0) & (1 << 14), 1 << 14, "bts set bit14");
    run(&mut cpu, &mut m, 1); // btr bit14
    assert!(cpu.flag(FLAG_CF), "btr bit ter-set → CF=1");
    assert_eq!(cpu.r32(0) & (1 << 14), 0, "btr hapus bit14");
    run(&mut cpu, &mut m, 1); // btc bit14
    assert!(!cpu.flag(FLAG_CF), "btc bit kosong → CF=0");
    assert_eq!(cpu.r32(0) & (1 << 14), 1 << 14, "btc toggle bit14");
}

#[test]
fn test_bt_group_imm() {
    // 0f ba /4 (bt imm8) dan /7 (btc imm8) pada register.
    let code = [
        0xb8, 0x00, 0x10, 0x00, 0x00, // mov eax, 0x1000 (bit 12)
        0x0f, 0xba, 0xe0, 0x0c, // bt eax, 12 -> CF=1 (modrm e0: mod11 reg100=bt rm000=eax)
        0x0f, 0xba, 0xf8, 0x0c, // btc eax, 12 -> CF=1, hapus bit (modrm f8: reg111=btc)
        0xb8, 0x00, 0x00, 0x00, 0x00, // mov eax, 0
        0x0f, 0xba, 0xe8, 0x01, // bt eax, 1 -> CF=0 (modrm e8: reg100)
        0x90,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    cpu.pmode = true;
    cpu.cr[0] = 1;
    run(&mut cpu, &mut m, 2);
    assert!(cpu.flag(FLAG_CF), "bt imm12 (0x1000) CF=1");
    assert_eq!(cpu.r32(0), 0x1000);
    run(&mut cpu, &mut m, 1);
    assert!(cpu.flag(FLAG_CF), "btc imm12 CF=1 (bit lama set)");
    assert_eq!(cpu.r32(0), 0, "btc hapus bit12");
    run(&mut cpu, &mut m, 2);
    assert!(!cpu.flag(FLAG_CF), "bt imm1 dari 0 CF=0");
}

#[test]
fn test_rep_movs_bulk_fast_path() {
    // Fast path bulk: rep movsw (f3 a5) — copy 100 byte per chunk,
    // si/di maju, cx = 0, isi dst = source.
    let mut m = mem();
    for (i, b) in (0u8..100).enumerate() {
        m.write(0x8000 + i as u64, 1, b as u64).unwrap();
    }
    let code = [
        0xbe, 0x00, 0x80, // mov si, 0x8000
        0xbf, 0x00, 0x90, // mov di, 0x9000
        0xb9, 0x32, 0x00, // mov cx, 50 (word → 100 byte)
        0xf3, 0xa5, // rep movsw
        0x90,
    ];
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.cx(), 0, "cx habis setelah rep");
    assert_eq!(cpu.si(), 0x8064_u16, "si maju 100");
    assert_eq!(cpu.di(), 0x9064_u16, "di maju 100");
    for i in 0..100u64 {
        assert_eq!(m.read(0x9000 + i, 1).unwrap(), i, "copy byte {i}");
    }
}

#[test]
fn test_rep_stos_bulk_fast_path() {
    // Fast path bulk: rep stosw (f3 ab) — isi 100 byte pola 0x3432
    // (ax = 0x3234: n=2 → byte 0 = 0x34, byte 1 = 0x32).
    let mut m = mem();
    let code = [
        0xb8, 0x34, 0x32, // mov ax, 0x3234
        0xbf, 0x00, 0x90, // mov di, 0x9000
        0xb9, 0x32, 0x00, // mov cx, 50
        0xf3, 0xab, // rep stosw
        0x90,
    ];
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.cx(), 0, "cx habis setelah rep");
    assert_eq!(cpu.di(), 0x9064_u16, "di maju 100");
    for i in 0..50u64 {
        assert_eq!(m.read(0x9000 + i * 2, 2).unwrap(), 0x3234, "pola dword {i}");
    }
}

#[test]
fn test_rep_movs_zero_count_noop() {
    // RE dengan cx=0: tidak ada operasi (semantik x86) — si/di tetap.
    let mut m = mem();
    m.write(0x8000, 2, 0xaaaa).unwrap();
    let code = [
        0xbe, 0x00, 0x80, // mov si, 0x8000
        0xbf, 0x00, 0x90, // mov di, 0x9000
        0xb9, 0x00, 0x00, // mov cx, 0
        0xf3, 0xa5, // rep movsw
        0x90,
    ];
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.si(), 0x8000, "si tetap saat count 0");
    assert_eq!(cpu.di(), 0x9000, "di tetap saat count 0");
    assert_eq!(m.read(0x9000, 2).unwrap(), 0, "tidak ada copy");
}

/// E2E boot CD (El Torito): load_boot_image (DL=0xE0) + AH=42 drive CD
/// membaca dalam blok 2048 (byte offset = lba*2048). Disk rekaman mencatat
/// read_bytes — cdboot harus membacanya di offset bi_file*2048
/// (ubuntu-26.04: 667; 26.04.1: 673 — tidak di-hardcode).
#[test]
fn test_cd_boot_eltorito_ah42_reads_2048_block() {
    use crate::iso::{parse_eltorito, read_boot_image};
    struct RecDisk {
        reads: Vec<u64>,
    }
    impl X86Disk for RecDisk {
        fn read(&mut self, _lba: u64, _count: u16, buf: &mut [u8]) -> Result<(), String> {
            buf.fill(0);
            Ok(())
        }
        fn read_bytes(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), String> {
            self.reads.push(offset);
            buf.fill(0xEE);
            Ok(())
        }
        fn total_sectors(&self) -> u64 {
            0
        }
    }
    let iso = root_of("ubuntu-26.04.1-desktop-amd64.iso");
    if !std::path::Path::new(&iso).exists() {
        eprintln!("skipped: ISO tidak ada");
        return;
    }
    let mut f = std::fs::File::open(&iso).unwrap();
    let boot = parse_eltorito(&mut f).unwrap();
    // Boot image LBA spesifik versi ISO (26.04: 667, 26.04.1: 673) —
    // validasi umum, bukan hardcode per-ISO.
    assert!(boot.entry.image_lba > 0, "boot image LBA harus ada");
    let image = read_boot_image(&mut f, &boot.entry, 0x10000).unwrap();
    let mut m = mem();
    let mut cpu = X86Cpu::new();
    cpu.disk = Some(Box::new(RecDisk { reads: Vec::new() }));
    cpu.load_boot_image(&mut m, &image, 0xE0).unwrap();
    assert_eq!(cpu.cd_drive, Some(0xE0));
    assert_eq!(cpu.dl(), 0xE0);
    // cdboot step 1-32: inisialisasi + baca bi_file (LBA 667, blok 2048).
    run(&mut cpu, &mut m, 40);
    // Target baca cdboot: esc:bx = (DATA_ADDR-0x200)>>4 : 0 → 0x800:0 = linear 0x8000.
    // Sebaris data 0xEE dari read_bytes → menandakan read_cd_blocks dipakai.
    let b = m.read(0x8000, 1).unwrap();
    assert_eq!(
        b, 0xEE,
        "cdboot AH=42 (CD) harus membaca via read_bytes (blok 2048)"
    );
    // Belum halt.
    assert!(!cpu.halted, "cdboot 40 step tanpa fault");
}

/// E2E Machine: output INT 10h AH=0E (BIOS teletype) harus muncul di
/// `MachineResult.console` — sebelumnya X86Cpu.`out` tidak pernah
/// diekspos lewat `console_output()` → CLI `--boot-iso` selalu
/// "BIOS console:" kosong walau BIOS sudah mencetak "GRUB ".
#[test]
fn test_console_output_machine_propagates() {
    use crate::machine::Machine;
    // loop @0x7c00: lodsb; cmp al,0; je done(0x7c0e); mov ah,0x0e; int 10h; jmp loop
    // done @0x7c0e: hlt. data "Hi!\0" @0x7c11.
    let code = [
        0xbe, 0x11, 0x7c, // 0x7c00: mov si, 0x7c11
        0xac, // 0x7c03: lodsb
        0x3c, 0x00, // 0x7c04: cmp al, 0
        0x74, 0x06, // 0x7c06: je +6 → 0x7c0e
        0xb4, 0x0e, // 0x7c08: mov ah, 0x0e
        0xcd, 0x10, // 0x7c0a: int 10h
        0xeb, 0xf1, // 0x7c0c: jmp -15 → 0x7c00
        0xf4, // 0x7c0e: hlt (done)
        0x90, 0x90, // 0x7c0f-0x7c10: pad
        b'H', b'i', b'!', 0x00, // 0x7c11
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    cpu.disk = None;
    let mut machine = Machine::new(Box::new(cpu), m, 20);
    let r = machine.run().unwrap();
    assert_eq!(r.console, b"Hi!", "console harus berisi output INT 10h");
    assert!(r.summary().contains("console: [Hi!] (3 bytes)"));
}

/// VGA text buffer mirror: write16 ke 0xB8000 ter-capture di `cpu.vga`
/// dan `vga_text()` mengembalikan baris teks 80x25.
#[test]
fn test_vga_text_mirror() {
    let mut m = mem();
    // mov word [ds:0x0000], 0x0748 ('H'); mov word [ds:0x0002], 0x0769 ('i')
    // dengan ds=0xB800 → alamat linear 0xB8000 (region VGA text).
    let code = [
        0xc7, 0x06, 0x00, 0x00, 0x48, 0x07, // mov word [0x0000], 0x0748
        0xc7, 0x06, 0x02, 0x00, 0x69, 0x07, // mov word [0x0002], 0x0769
    ];
    let mut cpu = load(&mut m, &code);
    cpu.ds = 0xB800;
    run(&mut cpu, &mut m, 2);
    assert_eq!(cpu.vga[0], b'H');
    assert_eq!(cpu.vga[1], 0x07);
    assert_eq!(cpu.vga[2], b'i');
    let t = cpu.vga_text_output();
    assert!(
        t.starts_with("Hi"),
        "vga_text harus 'Hi...', dapat: {:?}",
        t
    );
    // Memori guest juga menerima tulis (region RAM menutupi 0xB8000).
    assert_eq!(m.read(0xB8000, 2).unwrap(), 0x0748);
}

/// INT 13h AH=42 DAP 64-bit LBA: dword tinggi (+12) harus ikut dibaca.
/// Disk rekaman mencatat LBA yang diminta.
#[test]
fn test_int13_dap_segment_wrap_16bit() {
    // Real-mode addressing: offset me-wrap per segmen 64KB. INT 13h AH=42
    // dgn count besar (> 64KB dari seg 0x6800) harus menulis ulang awal
    // segmen, BUKAN lanjut linear menimpa stack (0x78000-an).
    struct RecDisk;
    impl X86Disk for RecDisk {
        fn read(&mut self, lba: u64, _count: u16, buf: &mut [u8]) -> Result<(), String> {
            // Pola: byte = (lba + i*7) mod 251 — deterministik, mudah dicek.
            for (i, b) in buf.iter_mut().enumerate() {
                *b = ((lba.wrapping_add((i * 7) as u64) & 0xfb) as u8) ^ 0xa5;
            }
            Ok(())
        }
        fn total_sectors(&self) -> u64 {
            0x1000
        }
        fn read_bytes(&mut self, _offset: u64, buf: &mut [u8]) -> Result<(), String> {
            buf.fill(0);
            Ok(())
        }
    }
    let mut m = mem();
    // DAP @ 0:0x600: count=192 (192*512=98304 > 64KB), off=0, seg=0x6800.
    m.write(0x602, 2, 192).unwrap();
    m.write(0x604, 2, 0x0000).unwrap();
    m.write(0x606, 2, 0x6800).unwrap();
    m.write(0x608, 4, 0).unwrap();
    m.write(0x60c, 4, 0).unwrap();
    let mut cpu = load(&mut m, &[0xcd, 0x13]);
    cpu.disk = Some(Box::new(RecDisk));
    cpu.ds = 0;
    cpu.si_set(0x600);
    cpu.r8h_set(0, 0x42);
    run(&mut cpu, &mut m, 1);
    assert!(!cpu.cf(), "INT 13h AH=42 harus sukses");
    // Byte ke-65537 (idx 0x10000) harus kembali ke awal segmen 0x68000,
    // bukan ke 0x78000 (wrap 16-bit).
    let w0 = m.read(0x68000, 1).unwrap();
    assert_eq!(
        w0,
        (((0u64.wrapping_add(0x10000u64.wrapping_mul(7)) & 0xfb) as u8) ^ 0xa5) as u64,
        "wrap: byte idx 0x10000 menulis ulang 0x68000"
    );
    // Byte terakhir segmen (off 0xFFFF) = data idx 0xFFFF — area stack
    // di atas 0x78000 tidak boleh tersentuh.
    assert_eq!(
        m.read(0x68000 + 0xffff, 1).unwrap(),
        ((((0xffffu64 * 7) & 0xfb) as u8) ^ 0xa5) as u64
    );
    assert_eq!(
        m.read(0x78000, 1).unwrap(),
        0,
        "0x78000 (luar segmen) tak tersentuh"
    );
}

#[test]
fn test_int13_dap_64bit_lba() {
    struct RecDisk {
        lba: u64,
        count: u16,
    }
    impl X86Disk for RecDisk {
        fn read(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), String> {
            self.lba = lba;
            self.count = count;
            // Tulis LBA yang diminta ke awal buffer agar bisa diverifikasi
            // oleh test (Box<dyn> tak bisa dibaca balik).
            for (i, b) in lba.to_le_bytes().iter().enumerate() {
                if i < buf.len() {
                    buf[i] = *b;
                }
            }
            Ok(())
        }
        fn total_sectors(&self) -> u64 {
            0x1_0000_0002
        }
        fn read_bytes(&mut self, _offset: u64, buf: &mut [u8]) -> Result<(), String> {
            buf.fill(0xBB);
            Ok(())
        }
    }
    let mut m = mem();
    // DAP di DS:SI = 0:0x600: lba_lo=2 lba_hi=0x42 → lba = 0x42_0000_0002
    m.write(0x602, 1, 1).unwrap(); // count
    m.write(0x604, 1, 0x00).unwrap(); // offset low = 0
    m.write(0x605, 1, 0x00).unwrap(); // offset high = 0
    m.write(0x606, 1, 0x00).unwrap(); // seg low
    m.write(0x607, 1, 0x10).unwrap(); // seg = 0x1000 (buffer @ 0x10000)
    m.write(0x608, 1, 2).unwrap(); // lba lo (dword 1)
    m.write(0x60c, 1, 0x42).unwrap(); // lba hi (dword 2)
    let mut cpu = load(&mut m, &[0xcd, 0x13]); // int 13h
    cpu.disk = Some(Box::new(RecDisk { lba: 0, count: 0 }));
    cpu.ds = 0;
    cpu.si_set(0x600);
    cpu.r8h_set(0, 0x42);
    run(&mut cpu, &mut m, 1);
    assert!(!cpu.cf(), "INT 13h AH=42 harus sukses");
    // Buffer 0x1000:0 berisi LBA 64-bit yang diminta disk (0x42_0000_0002).
    let lba = m.read(0x10000, 8).unwrap();
    assert_eq!(
        lba, 0x42_0000_0002,
        "DAP LBA 64-bit harus ikut dword tinggi"
    );
    let _ = cpu.disk.as_ref().unwrap().total_sectors();
}

#[test]
fn test_x86_snapshot_roundtrip() {
    let mut cpu = X86Cpu::new();
    cpu.gpr[0] = 0x1122_3344;
    cpu.gpr[7] = 0xabcd_ef01;
    cpu.cs = 0x1000;
    cpu.ds = 0x2000;
    cpu.ip = 0x7c00;
    cpu.flags = 0x0246;
    cpu.pmode = true;
    cpu.cr[0] = 1;
    cpu.gdt_base = 0x1_0000;
    cpu.gdt_limit = 0x1f;
    cpu.gdt_cache = vec![1, 2, 3, 4];
    cpu.out = b"GRUB ".to_vec();
    cpu.halted = true;
    cpu.halt_reason = "hlt".into();
    cpu.steps = 123_456;
    cpu.vga[10] = 0x41;
    cpu.vga[VGA_TEXT_SIZE - 1] = 0x7f;
    cpu.cd_drive = Some(0xe0);
    cpu.drive_spt = 63;
    cpu.drive_heads = 255;

    let blob = cpu.snapshot().unwrap();
    let mut b = X86Cpu::new();
    b.restore(&blob).unwrap();
    assert_eq!(b.gpr[0], 0x1122_3344);
    assert_eq!(b.gpr[7], 0xabcd_ef01);
    assert_eq!(b.cs, 0x1000);
    assert_eq!(b.ds, 0x2000);
    assert_eq!(b.ip, 0x7c00);
    assert_eq!(b.flags, 0x0246);
    assert!(b.pmode);
    assert_eq!(b.cr[0], 1);
    assert_eq!(b.gdt_base, 0x1_0000);
    assert_eq!(b.gdt_limit, 0x1f);
    assert_eq!(b.gdt_cache, vec![1, 2, 3, 4]);
    assert_eq!(b.console_output(), b"GRUB ", "console ikut ter-restore");
    assert!(b.halted);
    assert_eq!(b.halt_reason, "hlt");
    assert_eq!(b.steps, 123_456);
    assert_eq!(b.vga[10], 0x41, "mirror VGA text ikut");
    assert_eq!(b.vga[VGA_TEXT_SIZE - 1], 0x7f);
    assert_eq!(b.cd_drive, Some(0xe0));
    assert_eq!(b.drive_spt, 63);
    assert_eq!(b.drive_heads, 255);
}

#[test]
fn test_x86_snapshot_bad_input_keeps_state() {
    let mut cpu = X86Cpu::new();
    cpu.gpr[3] = 7;
    let good = cpu.snapshot().unwrap();

    // Versi salah → error DAN state tidak berubah.
    let mut bad = good.clone();
    bad[0] = 42;
    assert!(cpu.restore(&bad).is_err());
    assert_eq!(cpu.gpr[3], 7, "gagal restore = state utuh");

    // Blob terpotong → error (bukan panic), state utuh.
    assert!(cpu.restore(&good[..good.len() - 8]).is_err());
    assert_eq!(cpu.gpr[3], 7);

    // Blob kecil/tak dikenal → error.
    assert!(cpu.restore(&[9, 9, 9]).is_err());
    assert_eq!(cpu.gpr[3], 7);
}

// ── IDT / PIC / PIT ──

/// CPU protected mode 32-bit datar: GDT base 0 (0x08 code, 0x10 data),
/// stack SS:ESP = 0x10:0x8000, IDT di 0x1000 dengan gate vektor 0x20 →
/// 0x2000 (handler `mov al,0x42; iret`).
fn pmode_cpu(m: &mut MemoryMap) -> X86Cpu {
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

#[test]
fn test_idt_software_int_delivers_and_iret_returns() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    m.write(0x3000, 1, 0xcd).unwrap(); // int 0x20
    m.write(0x3001, 1, 0x20).unwrap();
    cpu.ip = 0x3000;
    let esp0 = cpu.gpr[4];

    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x2000, "lompat ke handler IDT");
    assert_eq!(cpu.cs, 0x08, "selector gate dipakai");
    assert!(!cpu.flag(FLAG_IF), "interrupt gate clear IF");
    assert_eq!(cpu.gpr[4], esp0 - 12, "frame 3 dword (EFLAGS/CS/EIP)");

    cpu.step(&mut m).unwrap(); // mov al, 0x42
    assert_eq!(cpu.r8(0), 0x42);
    cpu.step(&mut m).unwrap(); // iret
    assert_eq!(cpu.ip, 0x3002, "kembali setelah int");
    assert_eq!(cpu.gpr[4], esp0, "stack seimbang");
    assert!(cpu.flag(FLAG_IF), "iret restore IF");
}

#[test]
fn test_empty_idtr_falls_back_to_host_stub() {
    // Tanpa IDT, int 0x13 di pmode tetap memakai BIOS stub (AH=00 reset).
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    cpu.idt_base = 0;
    cpu.idt_limit = 0;
    cpu.r8h_set(0, 0x00); // AH=0
    cpu.ip = 0x3000;
    m.write(0x3000, 1, 0xcd).unwrap();
    m.write(0x3001, 1, 0x13).unwrap();
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x3002, "stub kembali ke instruksi berikutnya");
    assert!(!cpu.halted);
}

#[test]
fn test_idt_gate_not_present_falls_back_to_host_stub() {
    // IDTR valid, gate vektor 0x13 ada tapi P=0 → bukan interrupt valid.
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    let gate = [0x00u8, 0x20, 0x08, 0x00, 0x00, 0x0E, 0x00, 0x00];
    for (i, b) in gate.iter().enumerate() {
        m.write(0x1000 + 0x13 * 8 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.r8h_set(0, 0x00); // AH=0 (INT 13h reset)
    m.write(0x3000, 1, 0xcd).unwrap();
    m.write(0x3001, 1, 0x13).unwrap();
    cpu.ip = 0x3000;
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x3002, "gate P=0 → host stub");
    assert!(!cpu.halted);
}

#[test]
fn test_pit_irq0_delivered_through_pic_and_idt() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    // PIC master: ICW1..ICW4, lalu unmask semua.
    cpu.port_out(PIC1_CMD, 1, 0x11);
    cpu.port_out(PIC1_DATA, 1, 0x20);
    cpu.port_out(PIC1_DATA, 1, 0x04);
    cpu.port_out(PIC1_DATA, 1, 0x01);
    cpu.port_out(PIC1_DATA, 1, 0x00); // IMR = 0
                                      // PIT ch0 mode 2, reload = 4 cycle.
    cpu.port_out(PIT_CMD, 1, 0x34);
    cpu.port_out(PIT_CH0, 1, 0x04);
    cpu.port_out(PIT_CH0, 1, 0x00);
    // Loop `jmp $` di 0x3000.
    m.write(0x3000, 1, 0xeb).unwrap();
    m.write(0x3001, 1, 0xfe).unwrap();
    cpu.ip = 0x3000;

    for _ in 0..4 {
        cpu.step(&mut m).unwrap();
    }
    assert_eq!(cpu.ip, 0x2000, "IRQ0 → vektor 0x20 via PIC + IDT");
    assert!(!cpu.flag(FLAG_IF));

    cpu.step(&mut m).unwrap(); // mov al, 0x42
    assert_eq!(cpu.r8(0), 0x42);
    cpu.step(&mut m).unwrap(); // iret
    assert_eq!(cpu.ip, 0x3000, "kembali ke loop");
    assert!(cpu.flag(FLAG_IF));
}

#[test]
fn test_pic_ports_icw_imr_irr() {
    let mut cpu = X86Cpu::new();
    cpu.port_out(PIC1_CMD, 1, 0x11);
    cpu.port_out(PIC1_DATA, 1, 0x20);
    cpu.port_out(PIC1_DATA, 1, 0x04);
    cpu.port_out(PIC1_DATA, 1, 0x01);
    assert_eq!(cpu.port_in(PIC1_DATA, 1), 0xFF, "IMR awal semua tertutup");
    cpu.port_out(PIC1_DATA, 1, 0x00);
    assert_eq!(cpu.port_in(PIC1_DATA, 1), 0x00);
    cpu.pic.raise(2);
    cpu.port_out(PIC1_CMD, 1, 0x0A); // OCW3: baca IRR
    assert_eq!(cpu.port_in(PIC1_CMD, 1), 0x04);
}

#[test]
fn test_pit_ports_reload_and_latch() {
    let mut cpu = X86Cpu::new();
    cpu.port_out(PIT_CMD, 1, 0x34); // ch0 lo/hi mode 2
    cpu.port_out(PIT_CH0, 1, 0x10);
    cpu.port_out(PIT_CH0, 1, 0x00);
    cpu.pit.tick(4);
    cpu.port_out(PIT_CMD, 1, 0x00); // latch
    let lo = cpu.port_in(PIT_CH0, 1) as u8;
    let hi = cpu.port_in(PIT_CH0, 1) as u8;
    assert_eq!(u16::from_le_bytes([lo, hi]), 12);
}

#[test]
fn test_lidt_sidt_roundtrip() {
    let mut m = mem();
    // [0x1000] = limit 0x07ff, base 0x00002000
    m.write(0x1000, 2, 0x07FF).unwrap();
    m.write(0x1002, 4, 0x2000).unwrap();
    // lidt [0x1000]; sidt [0x1100]; hlt
    let code = [
        0x0f, 0x01, 0x1e, 0x00, 0x10, // lidt [0x1000]
        0x0f, 0x01, 0x0e, 0x00, 0x11, // sidt [0x1100]
        0xf4,
    ];
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    assert_eq!(cpu.idt_limit, 0x07FF);
    assert_eq!(cpu.idt_base, 0x2000);
    assert_eq!(m.read(0x1100, 2).unwrap(), 0x07FF);
    assert_eq!(m.read(0x1102, 4).unwrap(), 0x2000);
}

#[test]
fn test_snapshot_restores_idt_pic_pit() {
    let mut cpu = X86Cpu::new();
    cpu.idt_base = 0x1234;
    cpu.idt_limit = 0x7FF;
    cpu.pic.write_cmd(true, 0x11);
    cpu.pic.write_data(true, 0x20);
    cpu.pic.write_data(true, 0x04);
    cpu.pic.write_data(true, 0x01);
    cpu.pic.write_data(true, 0x00);
    cpu.pic.raise(0);
    cpu.pit.write_cmd(0x34);
    cpu.pit.write_data(0, 0x08);
    cpu.pit.write_data(0, 0x00);
    cpu.pit.tick(3);

    let blob = cpu.snapshot().unwrap();
    let mut restored = X86Cpu::new();
    restored.restore(&blob).unwrap();
    assert_eq!(restored.idt_base, 0x1234);
    assert_eq!(restored.idt_limit, 0x7FF);
    assert_eq!(restored.pic.pending_vector(), Some(0x20));
    // Counter PIT harus sama persis: latch lalu bandingkan lo/hi.
    cpu.pit.write_cmd(0x00);
    restored.pit.write_cmd(0x00);
    let a = [cpu.pit.read_data(0), cpu.pit.read_data(0)];
    let b = [restored.pit.read_data(0), restored.pit.read_data(0)];
    assert_eq!(a, b, "counter PIT ikut restore");
    assert_eq!(u16::from_le_bytes(a), 5, "0x08 - 3");
}

// ── Paging 32-bit ──

/// Isi page directory/table agar 0..4MB identity (4KB page).
fn identity_pt(m: &mut MemoryMap, pd: u64, pt: u64) {
    m.write(pd, 4, pt | 0x07).unwrap(); // PDE[0]
    for i in 0..1024u64 {
        m.write(pt + i * 4, 4, (i * 0x1000) | 0x07).unwrap();
    }
}

/// Pasang gate #PF (vektor 14) + handler `pop eax; iret`.
fn pf_gate(m: &mut MemoryMap, idt_base: u32) {
    pf_gate_handler(m, idt_base, 0x2000);
}

fn pf_gate_handler(m: &mut MemoryMap, idt_base: u32, handler: u32) {
    let gate = [
        (handler & 0xff) as u8,
        ((handler >> 8) & 0xff) as u8,
        0x08,
        0x00,
        0x00,
        0x8E,
        ((handler >> 16) & 0xff) as u8,
        ((handler >> 24) & 0xff) as u8,
    ];
    for (i, b) in gate.iter().enumerate() {
        m.write(idt_base as u64 + 14 * 8 + i as u64, 1, *b as u64)
            .unwrap();
    }
    m.write(handler as u64, 1, 0x58).unwrap();
    m.write(handler as u64 + 1, 1, 0xcf).unwrap();
}

#[test]
fn test_paging_4kb_translation() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    // PD 0x1000: PDE[0] → PT 0x2000 (identity), PDE[1] → PT 0x5000.
    identity_pt(&mut m, 0x1000, 0x2000);
    m.write(0x1004, 4, 0x5000 | 0x07).unwrap();
    m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
    m.write(0x6000, 4, 0x1234_5678).unwrap();
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000; // PG
    cpu.ip = 0x3000;
    // a1 00 00 40 00 = mov eax, [0x400000]; f4 = hlt
    for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.r32(0), 0x1234_5678, "virtual 0x400000 → fisik 0x6000");
}

#[test]
fn test_paging_4mb_page() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    // PDE[0] = 0x87: present|rw|user|PS → 4MB page fisik 0.
    m.write(0x1000, 4, 0x87).unwrap();
    m.write(0x4000, 4, 0xCAFE_BABE).unwrap();
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    for (i, b) in [0xa1u8, 0x00, 0x40, 0x00, 0x00, 0xf4].iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.r32(0), 0xCAFE_BABE, "4MB page identity");
}

#[test]
fn test_page_fault_delivers_vector14() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    pf_gate(&mut m, 0x1000);
    // PD 0x10000 identity 0..4MB; 0x400000 TIDAK dipetakan.
    identity_pt(&mut m, 0x10000, 0x20000);
    cpu.cr[3] = 0x10000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x2000, "lompat ke handler #PF");
    assert_eq!(cpu.cr[2], 0x40_0000, "CR2 = alamat fault");
    assert!(!cpu.halted);

    // Frame: [esp]=error code, lalu EIP (awal instruksi fault), CS, EFLAGS.
    let esp = cpu.gpr[4];
    assert_eq!(m.read(esp as u64, 4).unwrap(), 0, "P=0, read");
    assert_eq!(
        m.read(esp as u64 + 4, 4).unwrap(),
        0x3000,
        "EIP = instruksi fault (retry)"
    );
    assert_eq!(m.read(esp as u64 + 8, 4).unwrap(), 0x08);
    assert_ne!(
        m.read(esp as u64 + 12, 4).unwrap() & 0x200,
        0,
        "EFLAGS.IF ikut di frame"
    );
    cpu.step(&mut m).unwrap(); // pop eax (error code)
    assert_eq!(cpu.r32(0), 0);
    cpu.step(&mut m).unwrap(); // iret
    assert_eq!(cpu.ip, 0x3000, "kembali ke awal instruksi fault");
}

#[test]
fn test_page_fault_pte_not_present() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    pf_gate(&mut m, 0x300);
    cpu.idt_base = 0x300;
    identity_pt(&mut m, 0x1000, 0x2000);
    m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1] present
                                                // PTE[0] untuk 0x400000 sengaja 0 (not present).
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.cr[2], 0x40_0000);
    assert_eq!(cpu.ip, 0x2000, "PTE not-present → #PF");
    assert!(!cpu.halted);
}

#[test]
fn test_page_fault_write_protect_4kb() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    pf_gate(&mut m, 0x300);
    cpu.idt_base = 0x300;
    identity_pt(&mut m, 0x1000, 0x2000);
    m.write(0x1004, 4, 0x5000 | 0x07).unwrap();
    m.write(0x5000, 4, 0x6000 | 0x05).unwrap(); // present,user, RW=0
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000 | 0x1_0000; // PG | WP
    cpu.ip = 0x3000;
    // c7 05 00 00 40 00 01 00 00 00 = mov dword [0x400000], 1
    let code = [
        0xc7, 0x05, 0x00, 0x00, 0x40, 0x00, 0x01, 0x00, 0x00, 0x00, 0xf4,
    ];
    for (i, b) in code.iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x2000, "write-protect → #PF");
    assert_eq!(cpu.cr[2], 0x40_0000);
    let esp = cpu.gpr[4];
    assert_eq!(m.read(esp as u64, 4).unwrap(), 3, "error code P=1, W/R=1");
}

#[test]
fn test_page_fault_write_protect_4mb() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    pf_gate(&mut m, 0x300);
    cpu.idt_base = 0x300;
    m.write(0x1000, 4, 0x87).unwrap(); // PDE[0] RW 4MB
    m.write(0x1004, 4, 0x40_0085).unwrap(); // PDE[1] read-only 4MB
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000 | 0x1_0000;
    cpu.ip = 0x3000;
    let code = [
        0xc7, 0x05, 0x00, 0x00, 0x40, 0x00, 0x01, 0x00, 0x00, 0x00, 0xf4,
    ];
    for (i, b) in code.iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x2000);
    let esp = cpu.gpr[4];
    assert_eq!(m.read(esp as u64, 4).unwrap(), 3, "P=1, W/R=1");
}

#[test]
fn test_paging_movsb_translates() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    identity_pt(&mut m, 0x1000, 0x2000);
    m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1] → PT 0x5000
    m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
    m.write(0x5000 + 0x100 * 4, 4, 0x7000 | 0x07).unwrap(); // 0x500000 → 0x7000
    m.write(0x6000, 1, 0x5a).unwrap();
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.gpr[6] = 0x40_0000; // SI
    cpu.gpr[7] = 0x50_0000; // DI
    cpu.ip = 0x3000;
    m.write(0x3000, 1, 0xa4).unwrap(); // movsb
    m.write(0x3001, 1, 0xf4).unwrap();
    cpu.step(&mut m).unwrap();
    assert_eq!(m.read(0x7000, 1).unwrap(), 0x5a, "movsb lewat paging");
    assert_eq!(cpu.gpr[6], 0x40_0001);
    assert_eq!(cpu.gpr[7], 0x50_0001);
}

#[test]
fn test_paging_rep_movsd_bulk_translates() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    identity_pt(&mut m, 0x1000, 0x2000);
    m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1] → PT 0x5000
    m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
    m.write(0x5000 + 0x100 * 4, 4, 0x7000 | 0x07).unwrap(); // 0x500000 → 0x7000
    for i in 0..128u64 {
        m.write(0x6000 + i, 1, i).unwrap();
    }
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.gpr[6] = 0x40_0000; // SI
    cpu.gpr[7] = 0x50_0000; // DI
    cpu.gpr[1] = 32; // ECX
    cpu.ip = 0x3000;
    m.write(0x3000, 1, 0xf3).unwrap(); // rep movsd
    m.write(0x3001, 1, 0xa5).unwrap();
    m.write(0x3002, 1, 0xf4).unwrap();
    cpu.step(&mut m).unwrap();
    for i in 0..128u64 {
        assert_eq!(
            m.read(0x7000 + i, 1).unwrap(),
            i,
            "byte {i} tersalin lewat paging"
        );
    }
    assert_eq!(cpu.gpr[6], 0x40_0080);
    assert_eq!(cpu.gpr[7], 0x50_0080);
    assert_eq!(cpu.gpr[1], 0, "REP selesai");
}

#[test]
fn test_paging_cross_page_read32() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    identity_pt(&mut m, 0x1000, 0x2000);
    m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1]
    m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
    m.write(0x5004, 4, 0x9000 | 0x07).unwrap(); // 0x401000 → 0x9000 (TIDAK kontigu)
    m.write(0x6ffe, 2, 0x2211).unwrap();
    m.write(0x9000, 2, 0x4433).unwrap();
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    for (i, b) in [0xa1u8, 0xfe, 0x0f, 0x40, 0x00, 0xf4].iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(
        cpu.r32(0),
        0x4433_2211,
        "read32 lintas page memakai frame berbeda"
    );
}

#[test]
fn test_paging_write_not_present_error_code() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    pf_gate(&mut m, 0x300);
    cpu.idt_base = 0x300;
    identity_pt(&mut m, 0x1000, 0x2000);
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    let code = [
        0xc7, 0x05, 0x00, 0x00, 0x40, 0x00, 0x01, 0x00, 0x00, 0x00, 0xf4,
    ];
    for (i, b) in code.iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x2000);
    assert_eq!(cpu.cr[2], 0x40_0000);
    let esp = cpu.gpr[4];
    assert_eq!(
        m.read(esp as u64, 4).unwrap(),
        2,
        "P=0, W/R=1 untuk write ke page not-present"
    );
}

#[test]
fn test_paging_4mb_non_identity() {
    let mut m = mem_sized(0x100_0000); // 16 MB
    let mut cpu = pmode_cpu(&mut m);
    m.write(0x1000, 4, 0x87).unwrap(); // PDE[0] identity RW
                                       // PDE[1]: 4MB page base 0x800000 (bit 31..22 harus diekstrak).
    m.write(0x1004, 4, 0x80_4087).unwrap();
    m.write(0x80_4000, 4, 0x1122_3344).unwrap();
    m.write(0x80_8000, 4, 0xDEAD_BEEF).unwrap(); // jebakan mask salah
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    // mov eax, [0x404000] → fisik 0x804000
    for (i, b) in [0xa1u8, 0x00, 0x40, 0x40, 0x00, 0xf4].iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.r32(0), 0x1122_3344, "base 4MB diekstrak benar");
}

#[test]
fn test_paging_idt_gate_cross_page() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    identity_pt(&mut m, 0x1000, 0x2000);
    m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1]
    m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
    m.write(0x5004, 4, 0x9000 | 0x07).unwrap(); // 0x401000 → 0x9000
                                                // Gate vektor 0 di IDTR 0x400FFC: 4 byte terakhir di page berikutnya.
    for (a, v) in [
        (0x6ffc, 0x00u8),
        (0x6ffd, 0x20),
        (0x6ffe, 0x08),
        (0x6fff, 0x00),
        (0x9000, 0x00),
        (0x9001, 0x8e),
        (0x9002, 0x00),
        (0x9003, 0x00),
    ] {
        m.write(a, 1, v as u64).unwrap();
    }
    cpu.idt_base = 0x40_0ffc;
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    m.write(0x3000, 1, 0xcd).unwrap(); // int 0
    m.write(0x3001, 1, 0x00).unwrap();
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x2000, "gate lintas page dibaca benar");
}

#[test]
fn test_paging_vga_mirror_uses_physical() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    identity_pt(&mut m, 0x1000, 0x2000);
    // PDE[0x300] → PT 0x5000; PTE[0xB8] memetakan 0xC00B8000 → 0xB8000.
    m.write(0x1000 + 0x300 * 4, 4, 0x5000 | 0x07).unwrap();
    m.write(0x5000 + 0xB8 * 4, 4, 0xB_8000 | 0x07).unwrap();
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    // c6 05 00 80 0b c0 41 = mov byte [0xC00B8000], 'A'
    let code = [0xc6, 0x05, 0x00, 0x80, 0x0b, 0xc0, 0x41, 0xf4];
    for (i, b) in code.iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.vga[0], b'A', "mirror VGA dari alamat fisik");
    assert_eq!(m.read(0xB_8000, 1).unwrap(), b'A' as u64);
}

#[test]
fn test_paging_idt_translated() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    identity_pt(&mut m, 0x1000, 0x2000);
    m.write(0x1004, 4, 0x5000 | 0x07).unwrap(); // PDE[1]
    m.write(0x5000, 4, 0x6000 | 0x07).unwrap(); // 0x400000 → 0x6000
                                                // Gate vektor 0x13 di IDT virtual 0x400000 → fisik 0x6000.
    let gate = [0x00u8, 0x20, 0x08, 0x00, 0x00, 0x8E, 0x00, 0x00];
    for (i, b) in gate.iter().enumerate() {
        m.write(0x6000 + 0x13 * 8 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.idt_base = 0x40_0000;
    cpu.cr[3] = 0x1000;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x3000;
    m.write(0x3000, 1, 0xcd).unwrap(); // int 0x13
    m.write(0x3001, 1, 0x13).unwrap();
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x2000, "gate dibaca lewat translasi IDT");
}

#[test]
fn test_rdmsr_wrmsr_efer() {
    let code = [
        0x66, 0xb9, 0x80, 0x00, 0x00, 0xc0, // mov ecx, 0xC0000080
        0x66, 0xb8, 0x00, 0x09, 0x00, 0x00, // mov eax, 0x900
        0x66, 0x31, 0xd2, // xor edx, edx
        0x0f, 0x30, // wrmsr
        0x66, 0x31, 0xc0, // xor eax, eax
        0x66, 0x31, 0xd2, // xor edx, edx
        0x0f, 0x32, // rdmsr
        0xf4,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 7);
    assert_eq!(cpu.r32(0), 0x900, "EFER dibaca kembali");
    assert_eq!(cpu.r32(2), 0, "EDX tinggi");
}

/// PDPT 0x1000 → PD 0x2000 → PT 0x3000 identity 0..2MB.
fn pae_identity_2mb(m: &mut MemoryMap) {
    m.write(0x1000, 8, 0x2000 | 1).unwrap();
    m.write(0x2000, 8, 0x3000 | 1).unwrap();
    for i in 0..512u64 {
        m.write(0x3000 + i * 8, 8, (i * 0x1000) | 7).unwrap();
    }
}

#[test]
fn test_pae_4kb_translation() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    pae_identity_2mb(&mut m);
    m.write(0x2000 + 2 * 8, 8, 0x4000 | 1).unwrap(); // PD[2] → PT 0x4000
    m.write(0x4000, 8, 0x6000 | 7).unwrap(); // 0x400000 → 0x6000
    m.write(0x6000, 4, 0x1234_5678).unwrap();
    cpu.cr[3] = 0x1000;
    cpu.cr[4] |= 0x20; // PAE
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x8000;
    for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
        m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.r32(0), 0x1234_5678, "PAE 4KB non-identity");
}

#[test]
fn test_pae_2mb_page() {
    let mut m = mem_sized(0x100_0000); // 16 MB
    let mut cpu = pmode_cpu(&mut m);
    pae_identity_2mb(&mut m);
    m.write(0x2000 + 2 * 8, 8, 0x80_0000 | 0x87).unwrap(); // 2MB page base 8MB
    m.write(0x80_0000, 4, 0xCAFE_BABE).unwrap();
    cpu.cr[3] = 0x1000;
    cpu.cr[4] |= 0x20;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x8000;
    for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
        m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.r32(0), 0xCAFE_BABE, "PAE 2MB page");
}

#[test]
fn test_pae_not_present_fault() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    pae_identity_2mb(&mut m);
    pf_gate_handler(&mut m, 0x300, 0x7000);
    cpu.idt_base = 0x300;
    // PD[2] sengaja 0 → 0x400000 tidak dipetakan.
    cpu.cr[3] = 0x1000;
    cpu.cr[4] |= 0x20;
    cpu.cr[0] |= 0x8000_0000;
    cpu.ip = 0x8000;
    for (i, b) in [0xa1u8, 0x00, 0x00, 0x40, 0x00, 0xf4].iter().enumerate() {
        m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x7000, "handler #PF PAE");
    assert_eq!(cpu.cr[2], 0x40_0000);
    let esp = cpu.gpr[4];
    assert_eq!(m.read(esp as u64, 4).unwrap(), 0, "P=0, read");
}

#[test]
fn test_snapshot_restores_msr() {
    let mut cpu = X86Cpu::new();
    cpu.msr.insert(0xC000_0080, 0x900);
    let blob = cpu.snapshot().unwrap();
    let mut restored = X86Cpu::new();
    restored.restore(&blob).unwrap();
    assert_eq!(restored.msr.get(&0xC000_0080), Some(&0x900));
}

#[test]
fn test_pae_pdpte_ps_reserved_fault() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    m.write(0x1000, 8, 0x87).unwrap(); // PDPTE.PS (reserved di PAE 32-bit)
    cpu.cr[3] = 0x1000;
    cpu.cr[4] |= 0x20;
    cpu.cr[0] |= 0x8000_0000;
    assert!(cpu.translate(0x1000_0000, false, &m).is_err());
    assert_eq!(cpu.pf_err.get() & 1, 1, "P=1 (reserved)");
}

#[test]
fn test_pae_without_pg_is_identity() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    m.write(0x4000, 4, 0xDEAD_BEEF).unwrap();
    cpu.cr[3] = 0x1000; // CR3 sampah, PG=0 → diabaikan
    cpu.cr[4] |= 0x20;
    cpu.ip = 0x3000;
    for (i, b) in [0xa1u8, 0x00, 0x40, 0x00, 0x00, 0xf4].iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.r32(0), 0xDEAD_BEEF);
}

#[test]
fn test_pae_write_protect_4kb() {
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    pae_identity_2mb(&mut m);
    pf_gate_handler(&mut m, 0x300, 0x7000);
    cpu.idt_base = 0x300;
    m.write(0x2000 + 2 * 8, 8, 0x4000 | 1).unwrap(); // PD[2] → PT 0x4000
    m.write(0x4000, 8, 0x6000 | 0x05).unwrap(); // RW=0
    cpu.cr[3] = 0x1000;
    cpu.cr[4] |= 0x20;
    cpu.cr[0] |= 0x8000_0000 | 0x1_0000; // PG | WP
    cpu.ip = 0x8000;
    let code = [
        0xc7, 0x05, 0x00, 0x00, 0x40, 0x00, 0x01, 0x00, 0x00, 0x00, 0xf4,
    ];
    for (i, b) in code.iter().enumerate() {
        m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x7000);
    let esp = cpu.gpr[4];
    assert_eq!(m.read(esp as u64, 4).unwrap(), 3, "P=1, W/R=1");
}

#[test]
fn test_rdmsr_high_edx() {
    let code = [
        0x66, 0xb9, 0x80, 0x00, 0x00, 0xc0, // mov ecx, 0xC0000080
        0x66, 0xb8, 0x00, 0x00, 0x00, 0x00, // mov eax, 0
        0x66, 0xba, 0x01, 0x00, 0x00, 0x00, // mov edx, 1
        0x0f, 0x30, // wrmsr → 0x1_0000_0000
        0x66, 0x31, 0xc0, // xor eax, eax
        0x66, 0x31, 0xd2, // xor edx, edx
        0x0f, 0x32, // rdmsr
        0xf4,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 7);
    assert_eq!(cpu.r32(0), 0, "EAX rendah");
    assert_eq!(cpu.r32(2), 1, "EDX tinggi ikut");
}

// ── Long mode paging (4 level) ──

/// Siapkan CPU long mode + tabel 4 level di RAM 16 MB.
fn long_mode_cpu(m: &mut MemoryMap) -> X86Cpu {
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

#[test]
fn test_long_mode_4kb_translation() {
    let mut m = mem_sized(0x100_0000);
    let cpu = long_mode_cpu(&mut m);
    m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0] → PT 0x4000
    m.write(0x4000, 8, 0x80_0000 | 3).unwrap(); // 0x40000000 → 8MB
    assert!(cpu.long_mode_active());
    let pa = cpu.translate(0x4000_0000, false, &m).unwrap();
    assert_eq!(pa, 0x80_0000);
}

#[test]
fn test_long_mode_2mb_page() {
    let mut m = mem_sized(0x100_0000);
    let cpu = long_mode_cpu(&mut m);
    m.write(0x3000, 8, 0x80_0000 | 0x87).unwrap(); // PD[0] PS 2MB
    let pa = cpu.translate(0x4000_0000, false, &m).unwrap();
    assert_eq!(pa, 0x80_0000);
}

#[test]
fn test_long_mode_1gb_page() {
    let mut m = mem_sized(0x100_0000);
    let cpu = long_mode_cpu(&mut m);
    // PDPT[1] PS 1GB di basis fisik 0x8000_0000 (di luar RAM, cukup hitung).
    m.write(0x2000 + 8, 8, 0x8000_0000 | 0x87).unwrap();
    // Offset memakai bit >= 21 agar mask 2MB/4KB tidak ikut lulus.
    let pa = cpu.translate(0x4020_0000, false, &m).unwrap();
    assert_eq!(pa, 0x8020_0000, "offset 1GB page (bit 21) ikut");
}

#[test]
fn test_long_mode_2mb_page_offset() {
    let mut m = mem_sized(0x100_0000);
    let cpu = long_mode_cpu(&mut m);
    m.write(0x3000, 8, 0x8000_0000 | 0x87).unwrap(); // PD[0] PS 2MB
    let pa = cpu.translate(0x4000_2345, false, &m).unwrap();
    assert_eq!(pa, 0x8000_2345, "offset 2MB page ikut");
}

// ── REX prefix + register 64-bit (r8..r15) ──

#[test]
fn test_rex_w_mov_r64_reg_to_reg() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = rex_cpu(&mut m);
    cpu.r64_set(0, 0x1122_3344_5566_7788); // rax
    cpu.r64_set(3, 0); // rbx
                       // [0x48, 0x89, 0xC3] = mov rbx, rax  (REX.W, mod=3, reg=rax=0, rm=rbx=3)
    for (i, &b) in [0x48u8, 0x89, 0xC3].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(3), 0x1122_3344_5566_7788, "mov rbx, rax via REX.W");
}

#[test]
fn test_rex_w_b_mov_r12() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = rex_cpu(&mut m);
    cpu.r64_set(0, 0xAA); // rax
                          // [0x49, 0x89, 0xC4] = mov r12, rax  (REX.W+B, mod=3, reg=rax=0, rm field=4+B → r12=12)
    for (i, &b) in [0x49u8, 0x89, 0xC4].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(12), 0xAA, "mov r12, rax via REX.W+B");
}

/// REX.R memperpanjang register Sumber (modrm.reg field) ke r8-r15:
/// `mov rax, r13` = REX.W+R (0x4C), 0x89, modrm(mod=3, reg=5→r13 via REX.R,
/// rm=0→rax).
#[test]
fn test_rex_r_mov_r64_reg_to_reg() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = rex_cpu(&mut m);
    cpu.r64_set(13, 0xDEAD_BEEF_CAFE_1234); // r13
                                            // [0x4C, 0x89, 0xE8] = mov rax, r13 (REX.W+R, mod=3, reg=5+8=13, rm=0)
    for (i, &b) in [0x4Cu8, 0x89, 0xE8u8].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(
        cpu.r64(0),
        0xDEAD_BEEF_CAFE_1234,
        "mov rax, r13 via REX.W+R (sumber diperpanjang ke r13)"
    );
}

/// REX.R + REX.B memperpanjang register Tujuan (modrm.rm via REX.B) dan
/// Sumber (modrm.reg via REX.R): `mov r14, r15` = REX.W+R+B (0x4F), 0x89,
/// modrm(mod=3, reg=7+8=15, rm=6+8=14).
#[test]
fn test_rex_rb_mov_r64_reg_to_reg() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = rex_cpu(&mut m);
    cpu.r64_set(15, 0x1234_5678_9ABC_DEF0); // r15
                                            // [0x4F, 0x89, 0xFE] = mov r14, r15 (REX.W+R+B, mod=3, reg=15, rm=14)
    for (i, &b) in [0x4Fu8, 0x89, 0xFEu8].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(
        cpu.r64(14),
        0x1234_5678_9ABC_DEF0,
        "mov r14, r15 via REX.W+R+B (tujuan dan sumber diperpanjang)"
    );
}

/// Long mode entry lengkap melalui instruksi (roadmap x86-64 gap):
/// mov cr4 (PAE) → mov cr3 (PML4 base) → wrmsr (EFER.LME) → mov cr0 (PG)
/// → far jump ke code segment 64-bit (L-bit) → eksekusi instruksi 64-bit.
/// Setiap penulisan CR3/CR0/CR4/EFER memicu invalidate_tlb; tes memvalidasi
/// jalur invalidasi tidak menghentikan CPU dan terjemahan paging 4-level
/// tetap benar setelah long mode aktif.
#[test]
fn test_long_mode_entry_full_sequence() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = pmode_cpu(&mut m);
    // pmode: CR0.PE=1, tapi PG=0, PAE=0, LME=0 → belum long mode.
    assert!(!cpu.long_mode_active());
    assert!(!cpu.cs64);

    // ── 4-level page table, identity-map first 4KB (lin 0 → phys 0) ──
    // PML4 @ 0x1000 → PDPT @ 0x2000 → PD @ 0x3000 → PT @ 0x4000 → 0x0
    m.write(0x1000, 8, 0x2000 | 3).unwrap(); // PML4[0] → PDPT
    m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD
    m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0]  → PT
    m.write(0x4000, 8, 3).unwrap(); // PT[0]  → 0x0 (present, r/w)

    // GDT dengan code segment 64-bit (L-bit) di selector 0x08 (mirror lm_cpu).
    cpu.gdt_cache = vec![0u8; 16];
    cpu.gdt_cache[13] = 0x9A; // access byte (present, ring 0, code, exec, read)
    cpu.gdt_cache[14] = 0xAF; // limit high + flags: L-bit=1, G=1
    cpu.cs = 0x08;

    // ── 1. mov cr4, eax → set CR4.PAE ──
    // mov eax, 0x20  (0xB8 + imm32)
    m.write(0, 1, 0xB8).unwrap();
    m.write(1, 4, 0x20).unwrap();
    // mov cr4, eax  → 0x0F 0x22 0xE0 (modrm: mod=3, reg=4=cr4, rm=0=eax)
    m.write(5, 1, 0x0F).unwrap();
    m.write(6, 1, 0x22).unwrap();
    m.write(7, 1, 0xE0).unwrap();
    cpu.ip = 0;
    cpu.step(&mut m).unwrap(); // mov eax
    cpu.step(&mut m).unwrap(); // mov cr4 → invalidate_tlb (CR4.PAE)
    assert!(!cpu.long_mode_active(), "PG belum aktif → belum long mode");
    assert_eq!(cpu.cr[4], 0x20, "CR4.PAE diset");

    // ── 2. mov cr3, eax → set PML4 base ──
    // mov eax, 0x1000
    m.write(8, 1, 0xB8).unwrap();
    m.write(9, 4, 0x1000).unwrap();
    // mov cr3, eax → 0x0F 0x22 0xD8 (modrm: reg=3=cr3, rm=0=eax)
    m.write(13, 1, 0x0F).unwrap();
    m.write(14, 1, 0x22).unwrap();
    m.write(15, 1, 0xD8).unwrap();
    cpu.ip = 8;
    cpu.pf_valid = false; // Invalidate prefetch cache after writing code memory.
    cpu.step(&mut m).unwrap(); // mov eax
    cpu.step(&mut m).unwrap(); // mov cr3 → invalidate_tlb (CR3)
    assert_eq!(cpu.cr[3], 0x1000, "CR3 = PML4 base");
    assert!(
        !cpu.long_mode_active(),
        "PG/PAE belum aktif → belum long mode"
    );

    // ── 3. wrmsr → set EFER.LME ──
    // mov ecx, 0xC0000080 (EFER)  → 0xB9 + imm32
    m.write(16, 1, 0xB9).unwrap();
    m.write(17, 4, 0xC000_0080).unwrap();
    // mov eax, 0x100 (LME)  → 0xB8 + imm32
    m.write(21, 1, 0xB8).unwrap();
    m.write(22, 4, 0x100).unwrap();
    // mov edx, 0  → 0xBA + imm32
    m.write(26, 1, 0xBA).unwrap();
    m.write(27, 4, 0).unwrap();
    // wrmsr  → 0x0F 0x30
    m.write(31, 1, 0x0F).unwrap();
    m.write(32, 1, 0x30).unwrap();
    cpu.ip = 16;
    cpu.pf_valid = false; // Invalidate prefetch cache after writing code memory.
    cpu.step(&mut m).unwrap(); // mov ecx
    cpu.step(&mut m).unwrap(); // mov eax
    cpu.step(&mut m).unwrap(); // mov edx
    cpu.step(&mut m).unwrap(); // wrmsr → invalidate_tlb (EFER.LME)
    assert_eq!(*cpu.msr.get(&0xC000_0080).unwrap(), 0x100, "EFER.LME diset");
    assert!(!cpu.long_mode_active(), "PG masih mati → belum long mode");

    // ── 4. mov cr0, eax → set CR0.PG ── long mode aktif, invalidate TLB ──
    // mov eax, 0x8000_0001 (PE + PG)  → 0xB8 + imm32
    m.write(33, 1, 0xB8).unwrap();
    m.write(34, 4, 0x8000_0001).unwrap();
    // mov cr0, eax → 0x0F 0x22 0xC0 (modrm: reg=0=cr0, rm=0=eax)
    m.write(38, 1, 0x0F).unwrap();
    m.write(39, 1, 0x22).unwrap();
    m.write(40, 1, 0xC0).unwrap();
    cpu.ip = 33;
    cpu.pf_valid = false; // Invalidate prefetch cache after writing code memory.
    cpu.step(&mut m).unwrap(); // mov eax
    cpu.step(&mut m).unwrap(); // mov cr0 → PG aktif, long_mode_active, invalidate_tlb
    assert!(cpu.long_mode_active(), "long mode aktif setelah CR0.PG");
    assert_eq!(cpu.cr[0] & 0x8000_0000, 0x8000_0000, "CR0.PG diset");
    assert_eq!(cpu.cr[0] & 1, 1, "CR0.PE tetap aktif");
    assert!(!cpu.cs64, "cs64 belum di-set (belum far jump)");

    // ── 5. Far jump ke code segment 64-bit (selector 0x08, offset 0x50) ──
    // jmp 0x0008:0x0050  → 0xEA, off32=0x50, sel16=0x0008
    m.write(41, 1, 0xEA).unwrap();
    m.write(42, 4, 0x50).unwrap(); // off32 = 0x50
    m.write(46, 2, 0x0008).unwrap(); // sel16 = 0x08
    cpu.ip = 41;
    cpu.pf_valid = false; // Invalidate prefetch cache after writing code memory.
    cpu.step(&mut m).unwrap(); // far jump → cs64 = true (long_mode_active && gdt_l_bit)
    assert!(cpu.cs64, "far jump ke CS 64-bit → cs64");
    assert_eq!(cpu.cs, 0x0008);
    assert_eq!(cpu.ip, 0x50);
    assert!(cpu.long_mode_active());

    // ── 6. Eksekusi instruksi 64-bit di long mode ──
    // mov rax, imm64  → 0x48 0xB8 <imm8> (REX.W, di ip=0x50, fetch lewat paging)
    let imm: u64 = 0xDEAD_BEEF_CAFE_1234;
    for (i, &b) in [0x48u8, 0xB8].iter().enumerate() {
        m.write((0x50 + i) as u64, 1, b as u64).unwrap();
    }
    for i in 0..8 {
        m.write((0x52 + i) as u64, 1, (imm >> (i * 8)) as u64)
            .unwrap();
    }
    cpu.ip = 0x50;
    cpu.pf_valid = false; // Invalidate prefetch cache after writing code memory.
    cpu.step(&mut m).unwrap(); // mov rax, imm64 (fetch melalui paging 4-level + TLB)
    assert!(!cpu.halted, "halted di long mode: {}", cpu.halt_reason);
    assert_eq!(cpu.r64(0), imm, "mov rax, imm64 di long mode via REX.W");
}

/// Benchmark: bandingkan interpreter vs JIT pada tight loop 64-bit.
/// Kode: infinite add loop (JIT kompile basic block sekali, reuse).
///
///   0x00: mov rax, 0       (48 B8 imm64)
///   0x0A: mov rbx, 1       (48 BB imm64)
///   0x14: add rax, rbx     (48 01 C3)
///   0x17: jmp rel8 -5      (EB FB)  → kembali ke 0x14
///
/// Setiap iterasi = 2 instruksi (add + jmp). Tidak ada halt → jalankan STEPS langkah.
#[cfg(feature = "jit")]
#[test]
fn test_jit_benchmark_vs_interpreter() {
    use crate::cpu::x86::jit::X86JitCpu;
    use crate::cpu::x86::reg::FLAG_IF;
    use crate::cpu::CpuCore;
    use std::time::Instant;

    const STEPS: u64 = 2_000_000;

    // Infinite add loop (tanpa halt, JIT reuse block).
    //   0x00: mov rax, 0       (48 B8 imm32) = 6 byte
    //   0x06: mov rbx, 1       (48 BB imm32) = 6 byte
    //   0x0C: add rax, rbx     (48 01 C3)   = 3 byte
    //   0x0F: jmp rel8 -5      (EB FB)      = 2 byte  → kembali ke 0x0C
    let code: Vec<u8> = vec![
        0x48, 0xB8, 0, 0, 0, 0, // mov rax, 0
        0x48, 0xBB, 1, 0, 0, 0, // mov rbx, 1
        0x48, 0x01, 0xC3, // add rax, rbx
        0xEB, 0xFB, // jmp rel8 -5 → 0x0C
    ];

    // ---------- Interpreter ----------
    let mut m = mem_sized(0x1000);
    for (i, &b) in code.iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    let mut cpu = X86Cpu::new();
    cpu.pmode = true;
    cpu.cs64 = true;
    cpu.cr[0] = 1;
    cpu.ip = 0;
    cpu.set_flag(FLAG_IF, true);

    let start = Instant::now();
    for _ in 0..STEPS {
        let _ = cpu.step(&mut m);
    }
    let interp_us = start.elapsed().as_micros();
    let interp_ips = if interp_us > 0 {
        (STEPS as f64 * 1_000_000.0) / interp_us as f64
    } else {
        0.0
    };

    // ---------- JIT ----------
    let mut m2 = mem_sized(0x1000);
    for (i, &b) in code.iter().enumerate() {
        m2.write(i as u64, 1, b as u64).unwrap();
    }
    let mut cpu2 = X86Cpu::new();
    cpu2.pmode = true;
    cpu2.cs64 = true;
    cpu2.cr[0] = 1;
    cpu2.ip = 0;
    cpu2.set_flag(FLAG_IF, true);
    let mut jit = X86JitCpu::new(cpu2).unwrap();
    jit.set_mem_base(0);

    let start = Instant::now();
    for _ in 0..STEPS {
        let _ = jit.step(&mut m2);
    }
    let jit_us = start.elapsed().as_micros();
    let jit_ips = if jit_us > 0 {
        (STEPS as f64 * 1_000_000.0) / jit_us as f64
    } else {
        0.0
    };

    eprintln!(
        "JIT benchmark: {} steps, interpreter {} µs ({:.0} IPS), JIT {} µs ({:.0} IPS), {:.2}x speedup",
        STEPS * 2, // 2 instr per loop iteration
        interp_us,
        interp_ips,
        jit_us,
        jit_ips,
        if jit_us > 0 { interp_us as f64 / jit_us as f64 } else { 0.0 }
    );

    // JIT harus tidak lebih lambat dari interpreter (bila overhead kompilasi diabaikan).
    assert!(
        jit_ips >= interp_ips * 0.5,
        "JIT tidak boleh >2x lebih lambat dari interpreter"
    );
}

/// Benchmark JIT dengan memory access (mov reg, [mem] / mov [mem], reg).
/// Ini adalah key new feature dari dukungan ModRM memory operand.
///
///   0x00: mov rax, 0x1000       (48 B8 imm32) = 6 byte  → base address
///   0x06: mov rbx, [rax]        (48 8B 00)              = 3 byte  → load
///   0x09: add rbx, 1            (48 83 C3 01)           = 4 byte  → increment
///   0x0D: mov [rax], rbx        (48 89 18)              = 3 byte  → store
///   0x10: add rax, 8            (48 83 C0 08)           = 4 byte  → next address
///   0x14: jmp rel8 -20          (EB EC)                 = 2 byte  → loop
#[cfg(feature = "jit")]
#[test]
fn test_jit_benchmark_memory_access() {
    use crate::cpu::x86::jit::X86JitCpu;
    use crate::cpu::x86::reg::FLAG_IF;
    use crate::cpu::CpuCore;
    use std::time::Instant;

    const STEPS: u64 = 500_000;

    // Memory access loop.
    let code: Vec<u8> = vec![
        0x48, 0xB8, 0x00, 0x10, 0, 0, // mov rax, 0x1000
        0x48, 0x8B, 0x00, // mov rbx, [rax]
        0x48, 0x83, 0xC3, 0x01, // add rbx, 1
        0x48, 0x89, 0x18, // mov [rax], rbx
        0x48, 0x83, 0xC0, 0x08, // add rax, 8
        0xEB, 0xEC, // jmp rel8 -20 → 0x06
    ];

    // Setup memory with some values.
    let mem_val: u64 = 0x42;

    // ---------- Interpreter ----------
    let mut m = mem_sized(0x2000);
    m.write(0x1000, 8, mem_val).unwrap();
    for (i, &b) in code.iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    let mut cpu = X86Cpu::new();
    cpu.pmode = true;
    cpu.cs64 = true;
    cpu.cr[0] = 1;
    cpu.ip = 0;
    cpu.set_flag(FLAG_IF, true);

    let start = Instant::now();
    for _ in 0..STEPS {
        let _ = cpu.step(&mut m);
    }
    let interp_us = start.elapsed().as_micros();
    let interp_ips = if interp_us > 0 {
        (STEPS as f64 * 1_000_000.0) / interp_us as f64
    } else {
        0.0
    };

    // ---------- JIT ----------
    let mut m2 = mem_sized(0x2000);
    m2.write(0x1000, 8, mem_val).unwrap();
    for (i, &b) in code.iter().enumerate() {
        m2.write(i as u64, 1, b as u64).unwrap();
    }
    let mut cpu2 = X86Cpu::new();
    cpu2.pmode = true;
    cpu2.cs64 = true;
    cpu2.cr[0] = 1;
    cpu2.ip = 0;
    cpu2.set_flag(FLAG_IF, true);
    let mut jit = X86JitCpu::new(cpu2).unwrap();
    jit.set_mem_base(0);

    let start = Instant::now();
    for _ in 0..STEPS {
        let _ = jit.step(&mut m2);
    }
    let jit_us = start.elapsed().as_micros();
    let jit_ips = if jit_us > 0 {
        (STEPS as f64 * 1_000_000.0) / jit_us as f64
    } else {
        0.0
    };

    eprintln!(
        "JIT memory benchmark: {} steps, interpreter {} µs ({:.0} IPS), JIT {} µs ({:.0} IPS), {:.2}x speedup",
        STEPS * 6, // 6 instr per loop iteration
        interp_us,
        interp_ips,
        jit_us,
        jit_ips,
        if jit_us > 0 { interp_us as f64 / jit_us as f64 } else { 0.0 }
    );

    assert!(
        jit_ips >= interp_ips * 0.5,
        "JIT memory tidak boleh >2x lebih lambat dari interpreter"
    );
}

/// Non-JIT versi benchmark (selalu dijalankan, tanpa fitur jit).
#[test]
fn test_interpreter_ips_baseline() {
    use crate::cpu::x86::reg::FLAG_IF;
    use crate::cpu::CpuCore;
    use std::time::Instant;

    const STEPS: u64 = 500_000;

    let code: Vec<u8> = vec![
        0x48, 0xB8, 0, 0, 0, 0, 0, 0, 0, 0, // mov rax, 0
        0x48, 0xBB, 1, 0, 0, 0, 0, 0, 0, 0, // mov rbx, 1
        0x48, 0x01, 0xC3, // add rax, rbx
        0xEB, 0xFB, // jmp rel8 -5
    ];

    let mut m = mem_sized(0x1000);
    for (i, &b) in code.iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    let mut cpu = X86Cpu::new();
    cpu.pmode = true;
    cpu.cs64 = true;
    cpu.cr[0] = 1;
    cpu.ip = 0;
    cpu.set_flag(FLAG_IF, true);

    let start = Instant::now();
    for _ in 0..STEPS {
        let _ = cpu.step(&mut m);
    }
    let us = start.elapsed().as_micros();
    let ips = if us > 0 {
        (STEPS as f64 * 1_000_000.0) / us as f64
    } else {
        0.0
    };

    eprintln!(
        "Interpreter baseline: {} steps, {} µs, {:.0} IPS",
        STEPS * 2,
        us,
        ips
    );
    assert!(ips > 0.0, "interpreter harus eksekusi >0 IPS");
}

/// `invlpg [m]` invalidate satu halaman TLB: setelah PTE untuk halaman
/// diubah dan `invlpg` dipanggil, translasi halaman tersebut harus diwalk
/// ulang (bukan dari TLB lama).
#[test]
fn test_invlpg_invalidates_single_page() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    // Data 0x77 di lin 0x0 (halaman 0, PT[0] = 3 → phys 0).
    m.write(0x0, 1, 0x77).unwrap();
    // Data 0x42 di lin 0x8000 (halaman 8). Map PT[8] @ 0x4040 → 0x8000.
    m.write(0x8000, 1, 0x42).unwrap();
    m.write(0x4040, 8, 0x8000 | 3).unwrap();
    // Instruksi ditempatkan di 0x100 (terpisah dari data di 0x0 / 0x8000).
    cpu.ip = 0x100;
    cpu.pf_valid = false;

    // ── 1. Baca [rax] di 0x0 → isi TLB VPN 0 ──
    // mov rax, [rax] → 0x48 0x8B 0x00 (REX.W, modrm mod=00 reg=0/rax rm=0/rax)
    cpu.r64_set(0, 0x0); // rax = alamat target 0x0 (dan juga destination)
    m.write(0x100, 1, 0x48).unwrap();
    m.write(0x101, 1, 0x8B).unwrap();
    m.write(0x102, 1, 0x00).unwrap();
    cpu.step(&mut m).unwrap();
    assert!(!cpu.halted, "halted saat baca [rax]: {}", cpu.halt_reason);
    assert_eq!(
        cpu.r64(0),
        0x77,
        "baca [0x0] = 0x77 (rax=0x77, rax juga alamat)"
    );

    // ── 2. Ubah PTE 0x0 langsung via mem.write (simulasi guest update PTE) ──
    // PT[0] @ 0x4000 berisi 3 (present). Jadikan non-present (0).
    m.write(0x4000, 8, 0).unwrap();

    // ── 3. invlpg [rax] → invalidate TLB halaman 0 ──
    // invlpg [rax] → 0x0F 0x01 0x38 (modrm mod=00 reg=111/7/invlpg rm=000/rax)
    m.write(0x103, 1, 0x0F).unwrap();
    m.write(0x104, 1, 0x01).unwrap();
    m.write(0x105, 1, 0x38).unwrap();
    cpu.ip = 0x103;
    cpu.pf_valid = false;
    cpu.step(&mut m).unwrap(); // invlpg
    assert!(!cpu.halted, "halted setelah invlpg: {}", cpu.halt_reason);

    // ── 4. Baca [rax] lagi di ip=0x8100 → TLB miss (invlpg sudah hapus entri),
    //     walk ulang menemukan PTE non-present → #PF ──
    // mov rax, [rax] → 0x48 0x8B 0x00 (3 byte, di ip=0x8100..0x8103)
    m.write(0x8100, 1, 0x48).unwrap();
    m.write(0x8101, 1, 0x8B).unwrap();
    m.write(0x8102, 1, 0x00).unwrap();
    cpu.ip = 0x8100;
    cpu.pf_valid = false;
    cpu.step(&mut m); // mov rax,[rax] → #PF karena PTE non-present + TLB di-invalidasi
    assert!(cpu.halted, "harus halted setelah #PF: {}", cpu.halt_reason);
    assert!(
        cpu.halt_reason.contains("#PF"),
        "alasan halt harus #PF: {}",
        cpu.halt_reason
    );
    assert_eq!(
        cpu.pf_addr.get(),
        None,
        "pf_addr di-reset oleh step() handler"
    );
    assert!(
        cpu.halt_reason.contains("0x77"),
        "#PF harus pada alamat data 0x77, dapat: {}",
        cpu.halt_reason
    );
}

/// APIC Local (xAPIC): timer interrupt via raise_interrupt(0x20) → try_deliver_irq
/// → IDT gate. Bukti APIC bukan no-op: vektor >= 0x20 (di luar range PIC 0..15)
/// dapat di-deliver ke IDT.
#[test]
fn test_apic_timer_interrupt_via_idt() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = pmode_cpu(&mut m);
    // IDT base = 0x1000. Gate vektor 0x20 di offset 0x20*8 = 0x100.
    // offset=0x8000, selector=0x08, type=0x8E (present, ring 0, interrupt gate).
    cpu.idt_base = 0x1000;
    cpu.idt_limit = 0xFFF;
    let gate_offset: u32 = 0x8000;
    let gate_bytes: [u8; 8] = [
        (gate_offset & 0xFF) as u8,
        ((gate_offset >> 8) & 0xFF) as u8,
        0x08,
        0x00, // selector
        0x00, // reserved
        0x8E, // type_attr: present, ring 0, interrupt gate (0xE)
        ((gate_offset >> 16) & 0xFF) as u8,
        ((gate_offset >> 24) & 0xFF) as u8,
    ];
    for (i, &b) in gate_bytes.iter().enumerate() {
        m.write(0x1100 + i as u64, 1, b as u64).unwrap();
    }
    // Kode di offset 0x8000 (target IDT gate): hlt untuk mudah deteksi.
    m.write(0x8000, 1, 0xF4).unwrap();

    // LVT timer: unmasked, oneshot, vektor 0x20.
    cpu.apic.write(crate::apic::LVT_TIMER, 0x20);

    // raise_interrupt(0x20) → apic.timer_pending = true.
    cpu.raise_interrupt(0x20, true);

    // try_deliver_irq: APIC take_vector() = 0x20 → deliver IDT gate → ip = 0x8000.
    cpu.try_deliver_irq(&mut m).unwrap();
    assert!(
        !cpu.halted,
        "harus tidak halt saat deliver IDT: {}",
        cpu.halt_reason
    );
    assert_eq!(
        cpu.ip, 0x8000,
        "IDT gate vektor 0x20 → ip harus 0x8000, dapat 0x{:x}",
        cpu.ip
    );
    assert_eq!(cpu.cs, 0x08, "CS harus 0x08 setelah IDT gate");

    // Langkah satu instruksi: hlt → halted.
    cpu.step(&mut m).unwrap();
    assert!(
        cpu.halted,
        "harus halted setelah hlt di target IDT: {}",
        cpu.halt_reason
    );
}

/// APIC timer tick menghasilkan vektor lewat try_deliver_irq (bukan raise_interrupt
/// manual), menguji jalur tick → timer_pending → take_vector → IDT.
#[test]
fn test_apic_timer_tick_delivers_idt() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = pmode_cpu(&mut m);
    cpu.idt_base = 0x1000;
    cpu.idt_limit = 0xFFF;
    let gate_bytes: [u8; 8] = [
        0x00, 0x80, 0x08, 0x00, 0x00, 0x8E, 0x00, 0x00, // offset 0x8000, sel 0x08, type 0x8E
    ];
    for (i, &b) in gate_bytes.iter().enumerate() {
        m.write(0x1100 + i as u64, 1, b as u64).unwrap();
    }
    m.write(0x8000, 1, 0xF4).unwrap(); // hlt

    // LVT timer: unmasked, oneshot, vektor 0x20, TICR = 1.
    cpu.apic.write(crate::apic::LVT_TIMER, 0x20);
    cpu.apic.write(crate::apic::TICR, 1);

    // Tick 1 cycle → timer wrap → timer_pending = true.
    assert!(cpu.apic.tick(1));
    assert!(
        cpu.apic.timer_pending,
        "timer_pending harus true setelah tick"
    );

    // try_deliver_irq: APIC take_vector() = 0x20 → deliver IDT gate.
    cpu.try_deliver_irq(&mut m).unwrap();
    assert!(!cpu.halted, "harus tidak halt: {}", cpu.halt_reason);
    assert_eq!(cpu.ip, 0x8000, "timer vektor 0x20 → ip 0x8000");

    // Langkah satu instruksi: hlt.
    cpu.step(&mut m).unwrap();
    assert!(cpu.halted, "harus halted setelah hlt: {}", cpu.halt_reason);
}

/// APIC timer masked: timer_pending tidak di-set, tidak ada vektor.
#[test]
fn test_apic_timer_masked_no_vector() {
    let mut apic = crate::apic::Apic::new(0);
    apic.write(crate::apic::LVT_TIMER, crate::apic::LVT_MASKED | 0x20);
    apic.write(crate::apic::TICR, 1);
    assert!(!apic.tick(1));
    assert!(!apic.timer_pending);
    assert_eq!(apic.take_vector(), None);
}

/// APIC ICR fixed edge-triggered → pending_vector.
#[test]
fn test_apic_icr_fixed_edge() {
    let mut apic = crate::apic::Apic::new(0);
    // ICR low: delivery_mode=fixed(0), level=edge(0), vector=0x30.
    apic.write(crate::apic::ICR_LOW, 0x30);
    assert_eq!(apic.take_vector(), Some(0x30));
    assert_eq!(apic.take_vector(), None);
}

/// APIC snapshot/restore roundtrip.
#[test]
fn test_apic_snapshot_roundtrip() {
    let mut apic = crate::apic::Apic::new(7);
    apic.write(crate::apic::TPR, 0x2);
    apic.write(crate::apic::LVT_TIMER, 0x21);
    apic.write(crate::apic::TICR, 5);
    apic.timer_counter = 2;
    apic.timer_pending = true;
    let blob = apic.snapshot_state();
    let mut restored = crate::apic::Apic::new(0);
    restored.restore_state(&blob).unwrap();
    assert_eq!(restored.id(), 7);
    assert_eq!(restored.read(crate::apic::TPR), 0x2);
    assert_eq!(restored.read(crate::apic::LVT_TIMER), 0x21);
    assert!(restored.timer_pending);
    assert_eq!(restored.take_vector(), Some(0x21));
}

#[test]
fn test_rex_w_add_r64() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = rex_cpu(&mut m);
    cpu.r64_set(0, 5); // rax
    cpu.r64_set(1, 7); // rcx
                       // [0x48, 0x01, 0xC8] = add rax, rcx  (REX.W, add r/m64, r64; mod=3, reg=rcx=1, rm=rax=0)
    for (i, &b) in [0x48u8, 0x01, 0xC8].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(0), 12, "add rax, rcx = 12 via REX.W");
}

#[test]
fn test_rex_ignored_outside_long_mode() {
    // Di non-long mode, 0x48 = dec eax (bukan REX); rex harus tetap 0.
    let mut m = mem_sized(0x100_0000);
    let mut cpu = X86Cpu::new();
    cpu.pmode = true;
    cpu.r32_set(0, 5);
    // [0x48] = dec eax → eax = 4
    m.write(0, 1, 0x48).unwrap();
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r32(0), 4, "0x48 = dec eax di non-long mode");
    assert_eq!(cpu.rex, 0);
}

// ── Long mode entry (far jump ke CS 64-bit) ──
#[test]
fn test_long_mode_far_jump_sets_cs64() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.ip = 0;
    // [0xea, off32=0, sel16=0x0008] = jmp 0x0008:0x0000 (far jump 32-bit, 6 byte)
    for (i, &b) in [0xeau8, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00]
        .iter()
        .enumerate()
    {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    assert!(!cpu.cs64);
    cpu.exec_one(&mut m).unwrap();
    assert!(cpu.cs64, "far jump di long mode → cs64");
    assert_eq!(cpu.cs, 0x0008);
    assert_eq!(cpu.ip, 0);
    assert!(cpu.long_mode_active());
}

#[test]
fn test_long_mode_mov_rax_imm64() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.ip = 0;
    // Far jump masuk long mode (6 byte: ea + off32 + sel16).
    for (i, &b) in [0xeau8, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00]
        .iter()
        .enumerate()
    {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert!(cpu.cs64);
    // [0x48, 0xb8, imm64] = mov rax, imm64 (REX.W + imm8-byte) di ip=7
    let imm: u64 = 0x1122_3344_5566_7788;
    for (i, &b) in [0x48u8, 0xb8].iter().enumerate() {
        m.write((7 + i) as u64, 1, b as u64).unwrap();
    }
    for i in 0..8 {
        m.write((9 + i) as u64, 1, (imm >> (i * 8)) as u64).unwrap();
    }
    cpu.ip = 7;
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(0), imm, "mov rax, imm64 via REX.W");
}

#[test]
fn test_long_mode_syscall_sets_cs64_and_lstar() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.ip = 0;
    // Masuk long mode via far jump (6 byte).
    for (i, &b) in [0xeau8, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00]
        .iter()
        .enumerate()
    {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert!(cpu.cs64);
    // Set MSR LSTAR = 0x1234_5678 (entry syscall).
    cpu.msr.insert(0xC000_0081, 0x1234_5678);
    // [0x0f, 0x05] = syscall di ip=7.
    m.write(7, 1, 0x0f).unwrap();
    m.write(8, 1, 0x05).unwrap();
    cpu.ip = 7;
    cpu.exec_one(&mut m).unwrap();
    assert!(cpu.cs64, "syscall di long mode → cs64");
    assert_eq!(cpu.cs, 0, "syscall → CS = 0");
    assert_eq!(cpu.ip, 0x1234_5678, "syscall → IP = LSTAR");
    // RCX = return RIP (8, after syscall instruction = 9).
    assert_eq!(cpu.r64(9), 9, "syscall → RCX = return RIP");
    assert!(cpu.long_mode_active());
}

#[test]
fn test_cpuid_leaf_80000001_lm_bit() {
    // cpuid leaf 0x8000_0001 → EDX bit 29 (LM) = long mode supported.
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.r32_set(0, 0x8000_0001);
    // 0x0f 0xa2 = cpuid.
    m.write(0x100, 1, 0x0f).unwrap();
    m.write(0x101, 1, 0xa2).unwrap();
    cpu.ip = 0x100;
    cpu.exec_one(&mut m).unwrap();
    let edx = cpu.r32(3);
    assert!(
        edx & (1 << 29) != 0,
        "LM bit (EDX bit 29) harus diset, edx=0x{:08x}",
        edx
    );
}

#[test]
fn test_long_mode_rip_relative_read() {
    // mov eax, [rip + disp32] = 0x8B 0x05 disp32(LE) — mod=00, reg=eax=000, rm=101.
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.ip = 0x100;
    // Instruksi di 0x100..0x106; next RIP = 0x106.
    m.write(0x100, 1, 0x8B).unwrap();
    m.write(0x101, 1, 0x05).unwrap();
    // disp32 = 0 → target = 0x106 + 0 = 0x106.
    m.write(0x102, 4, 0).unwrap();
    // Nilai di target 0x106.
    m.write(0x106, 4, 0xDEAD_BEEFu64).unwrap();
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(
        cpu.r32(0),
        0xDEAD_BEEF,
        "RIP-relative read harus ambil nilai di [RIP+disp32]"
    );
    assert_eq!(cpu.ip, 0x106, "IP harus maju melewati instruksi 6 byte");
}

#[test]
fn test_long_mode_rex_w_memory_write() {
    // mov [rip + disp32], rax = 0x48 0x89 0x05 disp32(LE) — REX.W, mod=00, reg=rax=000, rm=101.
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.ip = 0x100;
    // Instruksi 7 byte di 0x100..0x107; next RIP = 0x107.
    m.write(0x100, 1, 0x48).unwrap();
    m.write(0x101, 1, 0x89).unwrap();
    m.write(0x102, 1, 0x05).unwrap();
    // disp32 = 0 → target = 0x107 + 0 = 0x107.
    m.write(0x103, 4, 0).unwrap();
    cpu.r64_set(0, 0xCAFE_BABE_DEAD_BEEFu64);
    cpu.exec_one(&mut m).unwrap();
    // Nilai RAX harus tertulis ke [RIP+disp32] = 0x107.
    let v = m.read(0x107, 8).unwrap();
    assert_eq!(
        v, 0xCAFE_BABE_DEAD_BEEFu64,
        "REX.W memory write harus tulis 64-bit ke [RIP+disp32]"
    );
    assert_eq!(cpu.ip, 0x107, "IP harus maju melewati instruksi 7 byte");
}

#[test]
fn test_long_mode_non_canonical_fault() {
    let mut m = mem_sized(0x100_0000);
    let cpu = long_mode_cpu(&mut m);
    // Bit 47 = 0 tapi bit 48 = 1 → non-canonical.
    let err = cpu.translate(0x0001_0000_0000_0000, false, &m).unwrap_err();
    assert!(format!("{err:?}").contains("non-canonical"));
    assert!(
        cpu.pf_addr.get().is_none(),
        "kegagalan canonical bukan #PF (CR2 tidak diisi)"
    );
    // High-half canonical (bit 47..63 = 1) lolos cek canonical lalu #PF
    // not-present karena PML4[256] kosong.
    assert!(cpu.translate(0xFFFF_8000_0000_0000, false, &m).is_err());
    assert_eq!(cpu.pf_addr.get(), Some(0xFFFF_8000_0000_0000));
}

#[test]
fn test_long_mode_lma_in_efer() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = long_mode_cpu(&mut m);
    // Identity-map 2 MB pertama agar kode di 0x8000 bisa dieksekusi.
    m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD
    m.write(0x3000, 8, 0x87).unwrap(); // PD[0] PS 2MB identity
    let code = [
        0xb9, 0x80, 0x00, 0x00, 0xc0, // mov ecx, 0xC0000080 (pmode 32-bit)
        0x0f, 0x32, // rdmsr
        0xf4, // hlt
    ];
    for (i, b) in code.iter().enumerate() {
        m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.ip = 0x8000;
    cpu.step(&mut m).unwrap(); // mov ecx
    cpu.step(&mut m).unwrap(); // rdmsr
    let v = ((cpu.r32(2) as u64) << 32) | cpu.r32(0) as u64;
    assert_eq!(v & (1 << 8), 1 << 8, "LME");
    assert_eq!(v & (1 << 10), 1 << 10, "LMA dihitung dari mode aktif");
}

/// TLB di-invalidasi saat CR3 ditulis (mov cr3) — terjemahan harus tetap benar
/// setelah invalidasi, tidak ada stale entry yang menyebabkan fault salah.
#[test]
fn test_tlb_invalidate_on_cr3_write() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    // Isi halaman identitas dengan NOP agar instruksi lewat paging/TLB.
    for i in 0..16 {
        m.write(i as u64, 1, 0x90).unwrap();
    }
    // Jalankan beberapa instruksi (mengisi TLB lewat translate baca).
    for _ in 0..8 {
        cpu.step(&mut m).unwrap();
        assert!(
            !cpu.halted,
            "halted sebelum invalidasi: {}",
            cpu.halt_reason
        );
    }
    // mov eax, 0x1000; mov cr3, eax → memicu invalidate_tlb lewat jalur mov cr.
    let code = [0xb8u8, 0x00, 0x10, 0x00, 0x00, 0x0fu8, 0x22, 0xd8];
    for (i, &b) in code.iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.ip = 0;
    cpu.step(&mut m).unwrap(); // mov eax
    cpu.step(&mut m).unwrap(); // mov cr3 → invalidate_tlb
    assert!(!cpu.halted, "halted setelah mov cr3: {}", cpu.halt_reason);
    assert_eq!(cpu.cr[3], 0x1000, "cr3 harus tetap 0x1000");
    // Lanjut jalankan setelah invalidasi — terjemahan tetap benar.
    cpu.ip = 0;
    for _ in 0..8 {
        cpu.step(&mut m).unwrap();
        assert!(
            !cpu.halted,
            "halted setelah invalidasi TLB: {}",
            cpu.halt_reason
        );
    }
}

#[test]
fn test_long_mode_lma_read_only() {
    // wrmsr EFER tidak boleh memalsukan LMA saat long mode mati.
    let code = [
        0xb9, 0x80, 0x00, 0x00, 0xc0, // mov ecx, 0xC0000080 (pmode 32-bit)
        0x0f, 0x30, // wrmsr
        0xf4,
    ];
    let mut m2 = mem_sized(0x100_0000);
    let mut c2 = pmode_cpu(&mut m2);
    c2.msr.insert(0xC000_0080, 0);
    for (i, b) in code.iter().enumerate() {
        m2.write(0x8000 + i as u64, 1, *b as u64).unwrap();
    }
    c2.ip = 0x8000;
    c2.r32_set(0, (1 << 8) | (1 << 10));
    c2.r32_set(2, 0);
    c2.step(&mut m2).unwrap(); // mov ecx
    c2.step(&mut m2).unwrap(); // wrmsr
    assert_eq!(
        c2.msr.get(&0xC000_0080).copied(),
        Some(1 << 8),
        "bit LMA dibuang saat ditulis"
    );
}

#[test]
fn test_long_mode_not_present_fault() {
    let mut m = mem_sized(0x100_0000);
    let cpu = long_mode_cpu(&mut m);
    // PD[0] kosong → #PF not-present.
    let err = cpu.translate(0x4000_0000, false, &m).unwrap_err();
    assert!(format!("{err:?}").contains("page fault"));
    assert_eq!(cpu.pf_addr.get(), Some(0x4000_0000));
    assert_eq!(cpu.pf_err.get() & 1, 0, "P=0 not-present");
}

#[test]
fn test_long_mode_pml4_ps_reserved() {
    let mut m = mem_sized(0x100_0000);
    let cpu = long_mode_cpu(&mut m);
    m.write(0x1000, 8, 0x2000 | 0x80 | 1).unwrap(); // PML4.PS reserved
    assert!(cpu.translate(0x4000_0000, false, &m).is_err());
    assert_eq!(cpu.pf_err.get() & 1, 1, "P=1 (reserved)");
}

#[test]
fn test_long_mode_write_protect_4kb() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = long_mode_cpu(&mut m);
    m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0] → PT
    m.write(0x4000, 8, 0x80_0000 | 0x05).unwrap(); // P=1 RW=0
    cpu.cr[0] |= 0x1_0000; // CR0.WP
    let err = cpu.translate(0x4000_0000, true, &m).unwrap_err();
    assert!(format!("{err:?}").contains("write"));
    assert_eq!(cpu.pf_err.get(), 3, "P=1, W/R=1");
    // Baca tetap boleh.
    assert_eq!(cpu.translate(0x4000_0000, false, &m).unwrap(), 0x80_0000);
}

#[test]
fn test_long_mode_write_requires_rw_all_levels() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = long_mode_cpu(&mut m);
    m.write(0x3000, 8, 0x4000 | 3).unwrap(); // PD[0] → PT
    m.write(0x4000, 8, 0x80_0000 | 3).unwrap(); // PTE RW
    cpu.cr[0] |= 0x1_0000; // CR0.WP
                           // PML4E RW=0 → write harus fault walau leaf RW=1.
    m.write(0x1000, 8, 0x2000 | 1).unwrap();
    assert!(cpu.translate(0x4000_0000, true, &m).is_err());
    // PML4E RW=1 tapi PDPTE RW=0.
    m.write(0x1000, 8, 0x2000 | 3).unwrap();
    m.write(0x2008, 8, 0x3000 | 1).unwrap();
    assert!(cpu.translate(0x4000_0000, true, &m).is_err());
    // Semua level RW=1 → write boleh.
    m.write(0x2008, 8, 0x3000 | 3).unwrap();
    assert_eq!(cpu.translate(0x4000_0000, true, &m).unwrap(), 0x80_0000);
}

#[test]
fn test_long_mode_page_fault_sets_cr2() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = long_mode_cpu(&mut m);
    // Identity-map 2 MB pertama (fetch kode + IDT).
    m.write(0x2000, 8, 0x3000 | 3).unwrap(); // PDPT[0] → PD
    m.write(0x3000, 8, 0x87).unwrap(); // PD[0] PS 2MB identity
    pf_gate_handler(&mut m, 0x300, 0x7000);
    cpu.idt_base = 0x300;
    cpu.ip = 0x8000;
    // mov eax, [0x60000000] → PD[768] kosong → #PF.
    let code = [0xa1, 0x00, 0x00, 0x00, 0x60, 0xf4];
    for (i, b) in code.iter().enumerate() {
        m.write(0x8000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x7000, "handler #PF long mode");
    assert_eq!(cpu.cr[2], 0x6000_0000, "CR2 = alamat fault");
    let esp = cpu.gpr[4];
    assert_eq!(m.read(esp as u64, 4).unwrap(), 0, "P=0, read");
}

#[test]
fn test_snapshot_restores_high_cr() {
    let mut cpu = X86Cpu::new();
    cpu.cr[3] = 0x1_2345_6789;
    cpu.cr[2] = 0xFFFF_8000_DEAD_BEEF;
    let blob = cpu.snapshot().unwrap();
    let mut r = X86Cpu::new();
    r.restore(&blob).unwrap();
    assert_eq!(r.cr[3], 0x1_2345_6789, "CR3 > 4 GB utuh");
    assert_eq!(r.cr[2], 0xFFFF_8000_DEAD_BEEF, "CR2 64-bit utuh");
}

#[test]
fn test_long_mode_lme_without_pg_is_identity() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = pmode_cpu(&mut m);
    cpu.cr[4] |= 0x20;
    cpu.msr.insert(0xC000_0080, 0x100); // LME tanpa CR0.PG
    assert!(!cpu.long_mode_active());
    assert_eq!(cpu.translate(0x1234_5678, false, &m).unwrap(), 0x1234_5678);
}

#[test]
fn test_long_mode_cr3_above_4gb() {
    // CR3 64-bit: tabel di 0x1_0000_0000 harus dipakai utuh, bukan
    // terpotong ke 32 bit (MINOR-1 audit).
    let mut m = mem_sized(0x100_0000);
    m.add(
        RamRegion::new(
            Symbol::intern("hi"),
            0x1_0000_0000,
            0x10_000,
            RegionKind::Ram,
            false,
        )
        .unwrap(),
    )
    .unwrap();
    let mut cpu = pmode_cpu(&mut m);
    m.write(0x1_0000_0000, 8, 0x1_0000_1000 | 3).unwrap(); // PML4[0]
    m.write(0x1_0000_1000, 8, 0x1_0000_2000 | 3).unwrap(); // PDPT[0]
    m.write(0x1_0000_2000, 8, 0x87).unwrap(); // PD[0] 2MB
    cpu.cr[3] = 0x1_0000_0000;
    cpu.cr[4] |= 0x20;
    cpu.cr[0] |= 0x8000_0000;
    cpu.msr.insert(0xC000_0080, 0x100);
    assert!(cpu.long_mode_active());
    assert_eq!(cpu.translate(0x0012_3456, false, &m).unwrap(), 0x0012_3456);
}

#[test]
fn test_long_mode_pml4_pdpt_not_present() {
    let mut m = mem_sized(0x100_0000);
    let cpu = long_mode_cpu(&mut m);
    // PML4[1] kosong → #PF P=0.
    assert!(cpu.translate(0x0080_0000_0000, false, &m).is_err());
    assert_eq!(cpu.pf_addr.get(), Some(0x0080_0000_0000));
    assert_eq!(cpu.pf_err.get() & 1, 0, "P=0 (PML4)");
    // PDPT[0] kosong (PDPT[1] sudah terisi) → #PF P=0.
    assert!(cpu.translate(0x0000_1234, false, &m).is_err());
    assert_eq!(cpu.pf_err.get() & 1, 0, "P=0 (PDPT)");
}

#[test]
fn test_paging_disabled_is_identity() {
    // Tanpa CR0.PG, alamat linear dipakai apa adanya (regresi default).
    let mut m = mem();
    let mut cpu = pmode_cpu(&mut m);
    cpu.cr[3] = 0x1000; // CR3 sampah, diabaikan
    m.write(0x4000, 4, 0xDEAD_BEEF).unwrap();
    cpu.ip = 0x3000;
    for (i, b) in [0xa1u8, 0x00, 0x40, 0x00, 0x00, 0xf4].iter().enumerate() {
        m.write(0x3000 + i as u64, 1, *b as u64).unwrap();
    }
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.r32(0), 0xDEAD_BEEF);
}

// ── push64 / pop64 (REX.W) + syscall/sysret/swapgs ──

#[test]
fn test_push64_pop64_rex_b() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.r64_set(4, 0x800);
    cpu.r64_set(12, 0x1122_3344_5566_7788); // r12
                                            // [0x49, 0x54] = push r12 (REX.W+B).
    for (i, &b) in [0x49u8, 0x54].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.ip = 0;
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(4), 0x7f8, "RSP turun 8");
    assert_eq!(
        m.read(0x7f8, 8).unwrap(),
        0x1122_3344_5566_7788,
        "mem[0x7f8] tersimpan"
    );
    // [0x49, 0x5c] = pop r13 (REX.W+B, rm=5+8=13).
    for (i, &b) in [0x49u8, 0x5c].iter().enumerate() {
        m.write((2 + i) as u64, 1, b as u64).unwrap();
    }
    cpu.ip = 2;
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(12), 0x1122_3344_5566_7788, "pop r12");
    assert_eq!(cpu.r64(4), 0x800, "RSP kembali 0x800");
}

#[test]
fn test_push64_imm() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.r64_set(4, 0x800);
    // [0x48, 0x6a, 0x2a] = push imm8 0x2a sign-extended (REX.W)
    for (i, &b) in [0x48u8, 0x6a, 0x2a].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.ip = 0;
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(4), 0x7f8);
    assert_eq!(
        m.read(0x7f8, 8).unwrap(),
        0x2a,
        "mem[0x7f8] tersimpan oleh push64 imm"
    );
    // [0x48, 0x58] = pop rax (REX.W, rm=0 → rax).
    for (i, &b) in [0x48u8, 0x58].iter().enumerate() {
        m.write((3 + i) as u64, 1, b as u64).unwrap();
    }
    cpu.ip = 3;
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(0), 0x2a, "pop rax = 0x2a (sign-extended imm8)");
    assert_eq!(cpu.r64(4), 0x800);
}

#[test]
fn test_syscall_sysret() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.ip = 0;
    cpu.r64_set(9, 0x1234); // RCX dummy
                            // LSTAR = 0x800 (MSR 0xC0000081); EFER.LME sudah nyala dari long_mode_cpu.
    cpu.msr.insert(0xC000_0081, 0x800);
    // [0x0f, 0x05] = syscall di 0x0.
    m.write(0x0, 1, 0x0f).unwrap();
    m.write(0x1, 1, 0x05).unwrap();
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x800, "syscall → LSTAR");
    assert_eq!(cpu.r64(9), 0x2, "RCX = return RIP");
    // RFLAGS.IF = 1 (default cpu).
    assert_eq!(cpu.r64(11) & (1 << 9), 1 << 9, "R11.IF");
    // [0x0f, 0x07] = sysret di 0x800 → RIP = RCX = 0x2.
    m.write(0x800, 1, 0x0f).unwrap();
    m.write(0x801, 1, 0x07).unwrap();
    cpu.ip = 0x800;
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.ip, 0x2, "sysret → RCX");
}

#[test]
fn test_swapgs() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.r64_set(4, 0x7000);
    cpu.ip = 0;
    cpu.gs = 0;
    // MSR 0xC0000101 = 0x42.
    cpu.msr.insert(0xC000_0101, 0x42);
    // [0x0f, 0x01, 0xf8] = swapgs.
    for (i, &b) in [0x0fu8, 0x01, 0xf8].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.gs, 0x42, "GS = MSR 0xC0000101");
    assert_eq!(cpu.msr.get(&0xC000_0101).copied(), Some(0), "MSR = GS lama");
}

#[test]
fn test_long_mode_rex_w_memory_read() {
    // mov rax, [rip + disp32] = 0x48 0x8b 0x05 disp32(LE) — REX.W, mod=00, reg=rax=000, rm=101.
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.ip = 0x100;
    // Instruksi 7 byte di 0x100..0x107; next RIP = 0x107.
    m.write(0x100, 1, 0x48).unwrap();
    m.write(0x101, 1, 0x8b).unwrap();
    m.write(0x102, 1, 0x05).unwrap();
    // disp32 = 0 → target = 0x107.
    m.write(0x103, 4, 0).unwrap();
    m.write(0x107, 8, 0xDEAD_BEEF_CAFEBABEu64).unwrap();
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(
        cpu.r64(0),
        0xDEAD_BEEF_CAFEBABEu64,
        "REX.W memory read harus ambil 64-bit dari [RIP+disp32]"
    );
    assert_eq!(cpu.ip, 0x107, "IP harus maju melewati instruksi 7 byte");
}
