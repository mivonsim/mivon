//! Uji unit interpreter RISC-V RV64IM + Zicsr.

use super::*;
use crate::cpu::riscv64::execute::{PTE_R, PTE_U, PTE_V, PTE_W, PTE_X};
use crate::mem::{MemoryMap, MemoryPort, RamRegion, RegionKind};
use mivon_core::Symbol;

fn mem(base: u64) -> MemoryMap {
    mem_sized(base, 0x1000)
}

fn mem_sized(base: u64, size: u64) -> MemoryMap {
    let mut m = MemoryMap::new();
    m.add(RamRegion::new(Symbol::intern("ram"), base, size, RegionKind::Ram, true).unwrap())
        .unwrap();
    m
}

fn w32(m: &mut MemoryMap, a: u64, v: u32) {
    m.write(a, 4, v as u64).unwrap();
}

#[test]
fn test_lui() {
    // lui x1, 0x8000 → x1 = 0x8000_0000
    // raw = (0x8000<<12) | (1<<7) | 0x37
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    // lui x1, 0x8000: (0x8000<<12) | (rd=1<<7) | 0x37 = 0x800000B7
    w32(&mut m, 0x8000, 0x800000B7);
    cpu.step(&mut m).unwrap();
    assert_eq!(
        cpu.read_reg(1),
        0x8000_0000,
        "LUI harus load upper immediate ke x1"
    );
    assert_eq!(cpu.pc(), 0x8004, "PC harus maju 4");
}

#[test]
fn test_addi_add() {
    // addi x1, x0, 5 → x1 = 5; add x2, x1, x0 → x2 = 5
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    // addi x1, x0, 5: imm=5 → (5<<20) | (1<<7) | 0x13
    w32(&mut m, 0x8000, 0x500093);
    // add x2, x1, x0: funct7=0, rs2=0, rs1=1, funct3=0, rd=2, OP
    w32(&mut m, 0x8004, 0x00008133);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 5, "ADDI x1 = 5");
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(2), 5, "ADD x2 = x1 + x0 = 5");
}

#[test]
fn test_sd_ld() {
    // sd x1, 0(x5); ld x2, 0(x5) → x2 = x1 (alamat 0x8000 dalam region RAM)
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[1] = 0xDEAD_BEEF_CAFEBABEu64; // data
    cpu.regs[5] = 0x8000; // alamat tujuan dalam region RAM
                          // sd x1, 0(x5); ld x2, 0(x5) → x2 = x1 (alamat 0x9000, tidak overlap instruksi di 0x8000/0x8004)
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[1] = 0xDEAD_BEEF_CAFEBABEu64; // data
    cpu.regs[5] = 0x8800; // alamat data di dalam region (0x8000..0x9000), tidak overlap instruksi
                          // sd x1, 0(x5): rs2=1, rs1=5, funct3=3, imm=0 → 0x0012B023
    w32(&mut m, 0x8000, 0x0012B023);
    cpu.step(&mut m).unwrap();
    // ld x2, 0(x5): rs1=5, funct3=3, rd=2, imm=0 → 0x0002B103
    w32(&mut m, 0x8004, 0x0002B103);
    cpu.step(&mut m).unwrap();
    assert_eq!(
        cpu.read_reg(2),
        0xDEAD_BEEF_CAFEBABEu64,
        "LD harus baca nilai yang disimpan SD"
    );
}

#[test]
fn test_jal_jalr() {
    // jal x1, +8 → x1=0x8004, pc=0x8008; jalr x2, 0(x1) → x2=0x8008, pc=0x8004
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    // jal x1, +8: imm=8 → imm[10:1]=4<<21 | rd=1<<7 | 0x6F = 0x8000EF
    w32(&mut m, 0x8000, 0x008000EF);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 0x8004, "JAL x1 = pc+4");
    assert_eq!(cpu.pc(), 0x8008, "JAL lompat ke pc+8");
    // jalr x2, 0(x1): imm=0, rs1=1, funct3=0, rd=2, JALR
    // raw = (1<<15) | (2<<7) | 0x67 = 0x8167
    w32(&mut m, 0x8008, 0x00008167);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(2), 0x800C, "JALR x2 = pc+4 = 0x800C");
    assert_eq!(cpu.pc(), 0x8004, "JALR lompat ke x1+0 = 0x8004");
}

#[test]
fn test_branch_beq_taken() {
    // beq x1, x2, +4 (x1==x2=7) → taken, pc = 0x8004
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[1] = 7;
    cpu.regs[2] = 7;
    // beq x1, x2, +4: B-type, imm=4 → imm[4:1]=0b0010 at bits11-8 (bit9=1), imm[11]=0 bit7=0
    // raw = rs2=2<<20 | rs1=1<<15 | imm bit9=1<<9 | opcode 0x63 = 0x208263
    w32(&mut m, 0x8000, 0x00208263);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.pc(), 0x8004, "BEQ taken → pc = pc+4");
}

#[test]
fn test_branch_bne_not_taken() {
    // bne x1, x2, +4 (x1=7, x2=8) → NOT taken, fallthrough pc=0x8004
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[1] = 7;
    cpu.regs[2] = 8;
    // bne x1, x2, +4: funct3=1 (BNE), imm=4 → bit9=1
    // raw = rs2=2<<20 | rs1=1<<15 | funct3=1<<12 | imm bit9=1<<9 | 0x63 = 0x209263
    w32(&mut m, 0x8000, 0x00209263);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.pc(), 0x8004, "BNE not taken → fallthrough pc+4");
}

#[test]
fn test_csrrw() {
    // csrrwi x1, mstatus(0x300), 5 → x1 = 0, mstatus = 5
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    // csrrwi x1, 0x300, 5: csr=0x300<<20 | zimm=5<<15 | funct3=5 (CSRRWI)<<12 | rd=1<<7 | 0x73
    let raw = (0x300 << 20) | (5 << 15) | (5 << 12) | (1 << 7) | 0x73;
    w32(&mut m, 0x8000, raw);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 0, "CSRRWI x1 = mstatus lama (0)");
    assert_eq!(cpu.csr(0x300), Some(5), "mstatus = 5 setelah CSRRWI");
}

#[test]
fn test_ecall_trap() {
    // ecall → mcause = 11 (ECALL_M), mepc = pc, pc = mtvec
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.mtvec = 0x1000;
    w32(&mut m, 0x8000, 0x00000073); // ecall
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.csr(0x342), Some(11), "mcause = ECALL_M (11)");
    assert_eq!(cpu.csr(0x341), Some(0x8000), "mepc = pc ecall");
    assert_eq!(cpu.pc(), 0x1000, "pc = mtvec setelah ecall");
}

#[test]
fn test_illegal_instruction() {
    // opcode ilegal → mcause = 2
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    w32(&mut m, 0x8000, 0xFFFF_FFFF);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.csr(0x342), Some(2), "mcause = ILLEGAL_INSTRUCTION (2)");
}

#[test]
fn test_mret_restores_mie() {
    // mret: pc = mepc, MIE = MPIE, MPIE = 1, MPP = 0.
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.mepc = 0x2000;
    cpu.mstatus = MSTATUS_MIE | MSTATUS_MPIE; // MIE=1, MPIE=1
    w32(&mut m, 0x8000, 0x3020_0073); // mret
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.pc(), 0x2000, "MRET pc = mepc");
    assert!(cpu.mstatus & MSTATUS_MIE != 0, "MRET MIE = MPIE (1)");
    assert!(cpu.mstatus & MSTATUS_MPIE != 0, "MRET MPIE = 1");
    assert_eq!(cpu.mstatus & MSTATUS_MPP, 0, "MRET MPP = 0");
}

#[test]
fn test_snapshot_roundtrip() {
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[5] = 0x1234;
    cpu.mstatus = 0x88;
    cpu.cycles = 42;
    let blob = cpu.snapshot().expect("snapshot gagal");

    let mut cpu2 = Rv64Cpu::new();
    cpu2.restore(&blob).expect("restore gagal");
    assert_eq!(cpu2.read_reg(5), 0x1234, "reg x5 restore");
    assert_eq!(cpu2.csr(0x300), Some(0x88), "mstatus restore");
    assert_eq!(cpu2.cycles(), 42, "cycles restore");
}

#[test]
fn test_sv39_translate_identity() {
    // Page table Sv39 3-level, semua index = 0 → VA 0x0000_0000 → PA 0x40000.
    let root = 0x10000u64; // PML3
    let l1 = 0x20000u64; // PDPTE
    let l0 = 0x30000u64; // PD
    let page = 0x40000u64; // data page
    let pte_leaf = PTE_V | PTE_R | PTE_W | PTE_X | PTE_U | ((page >> 12) << 10);

    let mut m = mem_sized(0x8000, 0x100000); // 1MB, menampung page table di 0x10000+
                                             // PML3[0] = PPN(l1) | V
    m.write(root + 0, 8, (l1 >> 12) << 10 | PTE_V).unwrap();
    // PDPTE[0] = PPN(l0) | V
    m.write(l1 + 0, 8, (l0 >> 12) << 10 | PTE_V).unwrap();
    // PD[0] = PPN(page) | V|R|W|X|U
    m.write(l0 + 0, 8, pte_leaf).unwrap();

    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0); // mulai di VA 0 (sudah terpaging)
    cpu.satp = (8 << 60) | (root >> 12); // Sv39 mode, root PPN

    // Translate VA 0x0 → PA 0x40000
    let pa = cpu.translate(0, false, true, &m).unwrap();
    assert_eq!(pa, page, "Sv39 translate VA 0 → PA 0x40000");

    // Store via paging ke VA 0x0 (manual translate + mem.write)
    let pa_store = cpu.translate(0, true, false, &m).unwrap();
    assert_eq!(pa_store, page, "Sv39 translate store VA 0 → PA 0x40000");
    m.write(pa_store, 8, 0xDEAD_BEEF_CAFEBABEu64).unwrap();
    let stored = m.read(page, 8).unwrap();
    assert_eq!(stored, 0xDEAD_BEEF_CAFEBABEu64, "SD via paging store");

    // Load via paging dari VA 0x0 (manual translate + mem.read)
    let pa_load = cpu.translate(0, false, false, &m).unwrap();
    assert_eq!(pa_load, page, "Sv39 translate load VA 0 → PA 0x40000");
    let loaded = m.read(pa_load, 8).unwrap();
    assert_eq!(loaded, 0xDEAD_BEEF_CAFEBABEu64, "LD via paging load");
}

#[test]
fn test_sv39_page_fault_not_present() {
    // Paging aktif tapi PTE.V = 0 → page fault.
    let root = 0x10000u64;
    let mut m = mem_sized(0x8000, 0x100000);
    m.write(root + 0, 8, 0).unwrap(); // PTE.V = 0
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.satp = (8 << 60) | (root >> 12);
    let res = cpu.translate(0, false, true, &m);
    assert!(res.is_err(), "harus page fault saat PTE.V = 0");
    let pf = res.unwrap_err();
    assert_eq!(
        pf.cause, CAUSE_INST_PAGE_FAULT,
        "cause = instruction page fault"
    );
}

#[test]
fn test_smode_ecall_trap_s() {
    // ECALL dari S-mode (non-SBI) → trap_s ke stvec, sepc = pc, scause = 9.
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.priv_mode = Priv::S;
    cpu.stvec = 0x2000;
    cpu.regs[17] = 99; // a7 = 99 (bukan SBI function ID)
    w32(&mut m, 0x8000, 0x00000073); // ecall
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.csr(0x142), Some(9), "scause = ECALL_S (9)");
    assert_eq!(cpu.csr(0x141), Some(0x8000), "sepc = pc ecall");
    assert_eq!(cpu.pc(), 0x2000, "pc = stvec setelah ecall");
    assert!(cpu.sstatus & SSTATUS_SIE == 0, "SIE = 0 setelah trap_s");
}

#[test]
fn test_sret_restores_sie() {
    // sret: pc = sepc, SIE = SPIE, SPP = 0, priv = S/U.
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.priv_mode = Priv::S;
    cpu.sepc = 0x3000;
    cpu.sstatus = SSTATUS_SPIE; // SPIE = 1
    w32(&mut m, 0x8000, 0x1020_0073); // sret
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.pc(), 0x3000, "SRET pc = sepc");
    assert!(cpu.sstatus & SSTATUS_SIE != 0, "SRET SIE = SPIE (1)");
    assert!(cpu.sstatus & SSTATUS_SPP == 0, "SRET SPP = 0");
    assert_eq!(cpu.priv_mode, Priv::U, "SRET priv = U (SPIE=1 → U)");
}

#[test]
fn test_sbi_console_putchar() {
    // SBI_CONSOLE_PUTCHAR (a7=1, a0='A') dipanggil langsung dari S-mode.
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.priv_mode = Priv::S;
    cpu.regs[17] = 1; // a7 = SBI_CONSOLE_PUTCHAR
    cpu.regs[10] = 0x41; // a0 = 'A'
    let res = cpu.sbi_ecall(cpu.regs[10], 0, 0, cpu.regs[17]);
    assert!(res.is_ok(), "SBI putchar harus OK");
}

#[test]
fn test_sub() {
    // SUB x1, x2, x3 (funct3=0, funct7=0x20): x1 = x2 - x3
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 100;
    cpu.regs[3] = 30;
    // SUB x1, x2, x3: funct7=0x20, rs2=3, rs1=2, funct3=0, rd=1, opcode=0x33
    // inst = 0x20<<25 | 3<<20 | 2<<15 | 0<<12 | 1<<7 | 0x33 = 0x403100B3
    w32(&mut m, 0x8000, 0x403100B3);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 70, "SUB x1 = 100 - 30 = 70");
    assert_eq!(cpu.pc(), 0x8004, "PC majun 4");
}

#[test]
fn test_mul() {
    // MUL x1, x2, x3 (funct3=0, funct7=0x01): x1 = x2 * x3 (low 64 bits)
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 10;
    cpu.regs[3] = 20;
    // MUL x1, x2, x3: funct7=0x01, rs2=3, rs1=2, funct3=0, rd=1, opcode=0x33
    // inst = 0x01<<25 | 3<<20 | 2<<15 | 0<<12 | 1<<7 | 0x33 = 0x023100B3
    w32(&mut m, 0x8000, 0x023100B3);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 200, "MUL x1 = 10 * 20 = 200");
}

#[test]
fn test_mul_overflow_64bit() {
    // MUL dengan overflow 64-bit: 0xFFFF_FFFF_FFFF_FFFF * 2 = 0xFFFF_FFFF_FFFF_FFFE (low 64)
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = u64::MAX;
    cpu.regs[3] = 2;
    w32(&mut m, 0x8000, 0x023100B3); // MUL x1, x2, x3
    cpu.step(&mut m).unwrap();
    assert_eq!(
        cpu.read_reg(1),
        u64::MAX.wrapping_mul(2),
        "MUL overflow 64-bit"
    );
}

#[test]
fn test_mulh() {
    // MULH x1, x2, x3 (funct3=1, funct7=0x01): signed high 64 bits of x2*x3
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = i64::MAX as u64; // 0x7FFF_FFFF_FFFF_FFFF
    cpu.regs[3] = 2;
    // MULH x1, x2, x3: funct7=0x01, rs2=3, rs1=2, funct3=1, rd=1, opcode=0x33
    // inst = 0x01<<25 | 3<<20 | 2<<15 | 1<<12 | 1<<7 | 0x33 = 0x023110B3
    w32(&mut m, 0x8000, 0x023110B3);
    cpu.step(&mut m).unwrap();
    // (2^63-1) * 2 = 2^64 - 2, high 64 bits = 0 (signed: (2^63-1)*2 fits in 64 bits signed? No, 2^64-2 > i64::MAX)
    // Actually: i64::MAX * 2 as i128 = 0x7FFF_FFFF_FFFF_FFFF * 2 = 0xFFFF_FFFF_FFFF_FFFE
    // >> 64 = 0 (fits in 64 bits, no high part)
    assert_eq!(cpu.read_reg(1), 0, "MULH high 64 bits = 0");
}

#[test]
fn test_div() {
    // DIV x1, x2, x3 (funct3=4, funct7=0x01): x1 = x2 / x3 (signed)
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 100;
    cpu.regs[3] = 7;
    // DIV x1, x2, x3: funct7=0x01, rs2=3, rs1=2, funct3=4, rd=1, opcode=0x33
    // inst = 0x01<<25 | 3<<20 | 2<<15 | 4<<12 | 1<<7 | 0x33 = 0x023140B3
    w32(&mut m, 0x8000, 0x023140B3);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 14, "DIV x1 = 100 / 7 = 14");
}

#[test]
fn test_div_by_zero() {
    // DIV x1, x2, x3 dengan x3=0 → result = all ones (u64::MAX)
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 100;
    cpu.regs[3] = 0;
    w32(&mut m, 0x8000, 0x023140B3); // DIV x1, x2, x3
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), u64::MAX, "DIV by zero → all ones");
}

#[test]
fn test_rem() {
    // REM x1, x2, x3 (funct3=6, funct7=0x01): x1 = x2 % x3 (signed)
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 100;
    cpu.regs[3] = 7;
    // REM x1, x2, x3: funct7=0x01, rs2=3, rs1=2, funct3=6, rd=1, opcode=0x33
    // inst = 0x01<<25 | 3<<20 | 2<<15 | 6<<12 | 1<<7 | 0x33 = 0x023160B3
    w32(&mut m, 0x8000, 0x023160B3);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 2, "REM x1 = 100 % 7 = 2");
}

#[test]
fn test_amoadd() {
    // AMOADD.W x1, 0(x2): mem[x2] += x3, x1 = old mem[x2]
    let mut m = mem_sized(0x8000, 0x100000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 0x9000; // address
    cpu.regs[3] = 5; // value to add
                     // AMOADD x1, 0(x2): funct7=0x02, rs2=x3(3), rs1=x2(2), funct3=0, rd=x1(1), opcode=0x2F
                     // inst = 0x02<<25 | 3<<20 | 2<<15 | 0<<12 | 1<<7 | 0x2F = 0x043100AF
    w32(&mut m, 0x8000, 0x043100AF);
    cpu.step(&mut m).unwrap();
    // mem[0x9000] should be 0+5=5, x1 should be old (0)
    let stored = m.read(0x9000, 8).unwrap();
    assert_eq!(stored, 5, "AMOADD mem = 5");
    assert_eq!(cpu.read_reg(1), 0, "AMOADD x1 = old (0)");
}

#[test]
fn test_amoswap() {
    // AMOSWAP.W x1, 0(x2): mem[x2] = x3, x1 = old mem[x2]
    let mut m = mem_sized(0x8000, 0x100000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 0x9000; // address
    cpu.regs[3] = 0xDEAD_BEEF_CAFEBABEu64; // value to swap
                                           // AMOSWAP x1, 0(x2): funct7=0x02, rs2=x3, rs1=x2, funct3=1, rd=x1, opcode=0x2F
                                           // inst = 0x02<<25 | 3<<20 | 2<<15 | 1<<12 | 1<<7 | 0x2F = 0x043110AF
    w32(&mut m, 0x8000, 0x043110AF);
    cpu.step(&mut m).unwrap();
    let stored = m.read(0x9000, 8).unwrap();
    assert_eq!(stored, 0xDEAD_BEEF_CAFEBABEu64, "AMOSWAP mem = value");
    assert_eq!(cpu.read_reg(1), 0, "AMOSWAP x1 = old mem (0)");
}

#[test]
fn test_lr_sc() {
    // LR.W x1, 0(x2); SC.W x1, 0(x2): load-reserve then store-conditional
    let mut m = mem_sized(0x8000, 0x100000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 0x9000; // address
    cpu.regs[3] = 42; // value for SC
                      // LR x1, 0(x2): funct7=0x02, rs2=0, rs1=x2, funct3=2, rd=x1, opcode=0x2F
                      // inst = 0x02<<25 | 0<<20 | 2<<15 | 2<<12 | 1<<7 | 0x2F = 0x040120AF
    w32(&mut m, 0x8000, 0x040120AF);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 0, "LR x1 = old mem (0)");
    // SC x1, 0(x2): funct7=0x02, rs2=x3(3), rs1=x2(2), funct3=3, rd=x1(1), opcode=0x2F
    // inst = 0x02<<25 | 3<<20 | 2<<15 | 3<<12 | 1<<7 | 0x2F = 0x043130AF
    w32(&mut m, 0x8004, 0x043130AF);
    cpu.step(&mut m).unwrap();
    let stored = m.read(0x9000, 8).unwrap();
    assert_eq!(stored, 42, "SC mem = 42");
    assert_eq!(cpu.read_reg(1), 1, "SC x1 = success (1)");
}

#[test]
fn test_sbi_ecall_putchar_via_ecall() {
    // SBI_CONSOLE_PUTCHAR via ecall instruction from S-mode.
    // a7=1 (SBI_CONSOLE_PUTCHAR), a0='A' (0x41).
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.priv_mode = Priv::S;
    cpu.regs[10] = 0x41; // a0 = 'A'
    cpu.regs[17] = 1; // a7 = SBI_CONSOLE_PUTCHAR
                      // ecall instruction
    w32(&mut m, 0x8000, 0x00000073);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.pc(), 0x8004, "PC majun 4 setelah SBI ecall");
}

#[test]
fn test_divu_remu() {
    // DIVU x1, x2, x3: unsigned division; REMU x1, x2, x3: unsigned remainder
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[2] = 100;
    cpu.regs[3] = 7;
    // DIVU: funct3=5 → inst = 0x023150B3
    w32(&mut m, 0x8000, 0x023150B3);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 14, "DIVU x1 = 100 / 7 = 14");

    // REMU: funct3=7 → inst = 0x023170B3
    w32(&mut m, 0x8004, 0x023170B3);
    cpu.regs[3] = 7;
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(1), 2, "REMU x1 = 100 % 7 = 2");
}
