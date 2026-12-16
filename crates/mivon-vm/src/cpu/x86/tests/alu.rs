//! Uji ALU x86 (add imm8, bswap, shrd/shld, inc/dec, idiv, lahf/sahf,
//! bsf/bsr, cmpxchg, xadd).

use super::helpers::*;
use crate::cpu::x86::reg::{FLAG_AF, FLAG_CF, FLAG_OF, FLAG_PF, FLAG_SF, FLAG_ZF};
use crate::mem::MemoryPort;

#[test]
fn test_add_imm8_sign_extended_no_overflow() {
    // 66 b8 01 00 00 00 = mov eax, 1; 66 83 c0 ff = add eax, -1.
    // `1 + 0xffff_ffff_ffff_ffff` benar-benar overflow u64 pada kode lama.
    let code = [
        0x66, 0xb8, 0x01, 0x00, 0x00, 0x00, 0x66, 0x83, 0xc0, 0xff, 0xf4,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    assert_eq!(cpu.r32(0), 0, "1 + (-1) = 0");
    assert!(cpu.flag(FLAG_CF), "carry keluar dari 32-bit add");
}

#[test]
fn test_bswap_ecx() {
    // BSWAP ECX (0f c9): 0x12345678 → 0x78563412
    // Real mode: prefix 66 untuk 32-bit operand
    let code = [
        0x66, 0xb9, 0x78, 0x56, 0x34, 0x12, // mov ecx, 0x12345678
        0x0f, 0xc9, // bswap ecx
        0x90, // nop
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    assert_eq!(cpu.r32(1), 0x7856_3412, "bswap ecx harus balik byte");
}

#[test]
fn test_bswap_eax() {
    // BSWAP EAX (0f c8): 0xAABBCCDD → 0xDDCCBBAA
    let code = [
        0x66, 0xb8, 0xDD, 0xCC, 0xBB, 0xAA, // mov eax, 0xAABBCCDD
        0x0f, 0xc8, // bswap eax
        0x90, // nop
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    assert_eq!(cpu.r32(0), 0xDDCC_BBAA, "bswap eax harus balik byte");
}

#[test]
fn test_shrd_shld() {
    // 16-bit SHRD imm8 (0f ac /2, imm): shrd ax, cx, 4
    // ax = 0x1234, cx = 0xABCD → (0x1234>>4) | (0xABCD<<12) = 0x0123 | 0xD000 = 0xD123
    // Bahaya endian: shrd dest, src, x: dest.right(x) | src.left(16-x)
    let code = [
        0xb8, 0x34, 0x12, // mov ax, 0x1234
        0xb9, 0xcd, 0xab, // mov cx, 0xABCD
        0x0f, 0xac, 0xc8, 0x04, // shrd ax, cx, 4
        0x90,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.r16(0), 0xD123, "shrd ax, cx, 4 = 0xD123");
    // CF = bit terakhir keluar = bit (x-1=3) dari dest 0x1234 = 0
    assert!(!cpu.flag(FLAG_CF), "CF = bit 3 dest = 0");

    // 32-bit SHRD imm (prefix 66): shrd eax, ecx, 8
    // eax = 0x12345678, ecx = 0xAAAAAAAA → (eax>>8)|(ecx<<24) = 0x00123456 | 0xAA000000 = 0xAA123456
    let code = [
        0x66, 0xb8, 0x78, 0x56, 0x34, 0x12, // mov eax, 0x12345678
        0x66, 0xb9, 0xaa, 0xaa, 0xaa, 0xaa, // mov ecx, 0xAAAAAAAA
        0x66, 0x0f, 0xac, 0xc8, 0x08, // shrd eax, ecx, 8
        0x90,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.r32(0), 0xAA12_3456, "shrd eax, ecx, 8");

    // SHLD 16-bit: shld ax, cx, 4 → (0x1234<<4)|(0xABCD>>12) = 0x2340|0x000A = 0x234A
    let code = [
        0xb8, 0x34, 0x12, // mov ax, 0x1234
        0xb9, 0xcd, 0xab, // mov cx, 0xABCD
        0x0f, 0xa4, 0xc8, 0x04, // shld ax, cx, 4
        0x90,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.r16(0), 0x234A, "shld ax, cx, 4 = 0x234A");

    // SHRD by CL (0f ad): cl = 3 → shrd ax, dx, 3
    // ax = 0x1234, dx = 0xABCD → (0x1234>>3)|(0xABCD<<13) = 0x0246 | 0xA000 = 0xA246
    let code = [
        0xb8, 0x34, 0x12, // mov ax, 0x1234
        0xba, 0xcd, 0xab, // mov dx, 0xABCD (bukan CX — CL dipakai count)
        0xb1, 0x03, // mov cl, 3
        0x0f, 0xad, 0xd0, // shrd ax, dx, cl  (modrm D0: rm=AX dest, reg=DX src)
        0x90,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 5);
    assert_eq!(cpu.r16(0), 0xA246, "shrd ax, dx, cl(3) = 0xA246");
}

#[test]
fn test_rdtsc_returns_nonzero() {
    // RDTSC (0f 31): harus return timestamp > 0 setelah beberapa instruksi
    let code = [
        0x0f, 0x31, // rdtsc → EDX:EAX
        0x90, // nop
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 2);
    let ts = cpu.r32(0) as u64 | ((cpu.r32(2) as u64) << 32);
    assert!(ts > 0, "RDTSC harus nonzero, dapat {}", ts);
}

#[test]
fn test_inc_dec_of_flag() {
    // OF INC/DEC harus set hanya saat signed overflow:
    //   INC: hasil == INT_MIN (0x8000)  → operand +max
    //   DEC: hasil == INT_MAX (0x7fff)  → operand −min
    // Grup ff (r/m16): ff c0 (inc ax), ff c8 (dec ax).
    let mut m = mem();
    // mov ax, 0x7fff; inc ax; dec ax
    let code = [
        0xb8, 0xff, 0x7f, // mov ax, 0x7fff
        0xff, 0xc0, // inc ax → 0x8000 (overflow!)
        0xff, 0xc8, // dec ax → 0x7fff (back, overflow!)
    ];
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    assert!(cpu.flag(FLAG_OF), "inc ax 0x7fff→0x8000 harus OF");

    // Dari 0x8000: inc → 0x8001 (TIDAK overflow), dec dari 0x8001 → 0x8000 (tidak)
    let code = [
        0xb8, 0x00, 0x80, // mov ax, 0x8000
        0xff, 0xc0, // inc ax → 0x8001 (tidak overflow)
        0xff, 0xc8, // dec ax → 0x8000 (tidak overflow)
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 3);
    assert!(
        !cpu.flag(FLAG_OF),
        "inc/dec di sekitar 0x8000 (negatif) tak OF"
    );

    // 8-bit (fe): inc al 0x7f→0x80 overflow; dec al dari 0x00 → 0xff TIDAK overflow
    let code = [
        0xb0, 0x7f, // mov al, 0x7f
        0xfe, 0xc0, // inc al → 0x80 (overflow)
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 2);
    assert!(cpu.flag(FLAG_OF), "inc al 0x7f→0x80 harus OF");

    let code = [
        0xb0, 0x00, // mov al, 0x00
        0xfe, 0xc8, // dec al → 0xff (tidak overflow)
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 2);
    assert!(!cpu.flag(FLAG_OF), "dec al 0x00→0xff tak OF");
}

#[test]
fn test_idiv_signed_16bit() {
    // DX:AX = -21 (0xFFFFFFEB); idiv cx (cx=7) → AX = -3 (0xFFFD), DX = 0
    let code = [
        0xba, 0xff, 0xff, // mov dx, 0xffff
        0xb8, 0xeb, 0xff, // mov ax, 0xffeb
        0xb9, 0x07, 0x00, // mov cx, 7
        0xf7, 0xf9, // idiv cx
        0x90, // nop
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.r16(0) as i16, -3, "kuosien idiv -21/7 = -3");
    assert_eq!(cpu.r16(2), 0, "sisa idiv -21/7 = 0");
}

#[test]
fn test_idiv_remainder_and_byzero() {
    // DX:AX = 7; idiv cx (cx=2) → AX=3, DX=1
    let code = [
        0xba, 0x00, 0x00, // mov dx, 0
        0xb8, 0x07, 0x00, // mov ax, 7
        0xb9, 0x02, 0x00, // mov cx, 2
        0xf7, 0xf9, // idiv cx
        0x90,
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 4);
    assert_eq!(cpu.r16(0), 3, "7/2 = 3");
    assert_eq!(cpu.r16(2), 1, "7%2 = 1");

    // idiv by zero → halted
    let code = [
        0xb9, 0x00, 0x00, // mov cx, 0
        0xf7, 0xf9, // idiv cx → by zero
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 2);
    assert!(cpu.halted, "idiv by zero harus halt");
}

#[test]
fn test_lahf_sahf() {
    // lahf: 'lahf' opcode 0x9f — set flags lalu AH = FLAGS yg relevan.
    let code = [
        0xf9, // stc → CF=1
        0x9f, // lahf → AH = 0x03 (CF + bit1)
        0xb4, 0x00, // mov ah, 0
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 2);
    assert_eq!(cpu.r8h(0), 0x03, "lahf dgn CF set → AH = 0x03");

    // sahf: muat AH ke flags → SF/ZF/CF (0xC1: SF+ZF+CF).
    let code = [
        0xb4, 0xc1, // mov ah, 0xc1 (SF+ZF+CF)
        0x9e, // sahf
    ];
    let mut m = mem();
    let mut cpu = load(&mut m, &code);
    run(&mut cpu, &mut m, 2);
    assert!(cpu.flag(FLAG_SF), "sahf SF");
    assert!(cpu.flag(FLAG_ZF), "sahf ZF");
    assert!(cpu.flag(FLAG_CF), "sahf CF");
    assert!(!cpu.flag(FLAG_AF), "sahf AF harus bersih");
    assert!(!cpu.flag(FLAG_PF), "sahf PF harus bersih");
}

#[test]
fn test_bsf_bsr() {
    // bsf rax, rbx: rbx = 0x0000_0000_0000_0800 → bit 11 → rax = 11.
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    cpu.r64_set(0, 0);
    cpu.r64_set(3, 0x800); // rbx
                           // [0x48, 0x0f, 0xbc, 0xc3] = bsf rax, rbx (REX.W, mod=3, reg=rax=0, rm=rbx=3)
    for (i, &b) in [0x48u8, 0x0f, 0xbc, 0xc3].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert!(!cpu.flag(FLAG_ZF), "bsf: ZF=0 (src != 0)");
    assert_eq!(cpu.r64(0), 11, "bsf rax = 11");
    // bsr rax, rbx: 0x800 → bit 11 → rax = 11.
    cpu.r64_set(0, 0);
    cpu.ip = 0;
    for (i, &b) in [0x48u8, 0x0f, 0xbd, 0xc3].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(0), 11, "bsr rax = 11");
    // src = 0 → ZF = 1, register tidak diubah.
    cpu.r64_set(0, 0xdead);
    cpu.r64_set(3, 0);
    cpu.ip = 0;
    cpu.exec_one(&mut m).unwrap();
    assert!(cpu.flag(FLAG_ZF), "bsf: ZF=1 (src == 0)");
    assert_eq!(cpu.r64(0), 0xdead, "bsf: register tidak berubah saat src=0");
}

// ── cmpxchg ──
#[test]
fn test_cmpxchg() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    // cmpxchg rbx, rax (REX.W, mod=3, reg=rax=0, rm=rbx=3).
    // rbx == rax → ZF=1, rbx tidak berubah.
    cpu.r64_set(0, 0x5a); // rax = comp
    cpu.r64_set(3, 0x5a); // rbx = 0x5a
    for (i, &b) in [0x48u8, 0x0f, 0xb1, 0xc3].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.ip = 0;
    cpu.exec_one(&mut m).unwrap();
    assert!(cpu.flag(FLAG_ZF), "cmpxchg: ZF=1 (sama)");
    assert_eq!(cpu.r64(3), 0x5a, "cmpxchg: rbx tetap 0x5a");
    assert_eq!(cpu.r64(0), 0x5a, "cmpxchg: rax tetap comp");

    // rbx != rax → ZF=0, rax ditimpa rbx.
    cpu.r64_set(0, 0x00);
    cpu.r64_set(3, 0x12);
    cpu.ip = 0;
    cpu.exec_one(&mut m).unwrap();
    assert!(!cpu.flag(FLAG_ZF), "cmpxchg: ZF=0 (beda)");
    assert_eq!(cpu.r64(0), 0x12, "cmpxchg: rax = rbx lama");
}

// ── xadd ──
#[test]
fn test_xadd() {
    let mut m = mem_sized(0x100_0000);
    let mut cpu = lm_cpu(&mut m);
    // xadd rbx, rax (REX.W, mod=3, reg=rax=0, rm=rbx=3).
    // dst=rbx=10, src=rax=20 → sum=30. rbx = src lama = 20, rax = dst lama = 10.
    cpu.r64_set(0, 20); // rax
    cpu.r64_set(3, 10); // rbx
    for (i, &b) in [0x48u8, 0x0f, 0xc1, 0xc3].iter().enumerate() {
        m.write(i as u64, 1, b as u64).unwrap();
    }
    cpu.ip = 0;
    cpu.exec_one(&mut m).unwrap();
    assert_eq!(cpu.r64(3), 20, "xadd: rbx = rax lama (20)");
    assert_eq!(cpu.r64(0), 10, "xadd: rax = rbx lama (10)");
    assert!(!cpu.flag(FLAG_CF), "xadd: CF=0 (tidak carry)");
}
