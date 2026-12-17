//! Uji unit interpreter RISC-V RV64IM + Zicsr.

use crate::cpu::Rv64Cpu;
use crate::cpu::CpuCore;
use crate::mem::{MemoryMap, MemoryPort, RamRegion, RegionKind};
use mivon_core::Symbol;
use super::{MSTATUS_MIE, MSTATUS_MPIE, MSTATUS_MPP};

fn mem(base: u64) -> MemoryMap {
    let mut m = MemoryMap::new();
    m.add(
        RamRegion::new(Symbol::intern("ram"), base, 0x1000, RegionKind::Ram, true).unwrap(),
    )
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
    assert_eq!(cpu.read_reg(1), 0x8000_0000, "LUI harus load upper immediate ke x1");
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
    cpu.regs[5] = 0x8000;                  // alamat tujuan dalam region RAM
    // sd x1, 0(x5); ld x2, 0(x5) → x2 = x1 (alamat 0x9000, tidak overlap instruksi di 0x8000/0x8004)
    let mut m = mem(0x8000);
    let mut cpu = Rv64Cpu::new();
    cpu.set_pc(0x8000);
    cpu.regs[1] = 0xDEAD_BEEF_CAFEBABEu64; // data
    cpu.regs[5] = 0x8800;                  // alamat data di dalam region (0x8000..0x9000), tidak overlap instruksi
    // sd x1, 0(x5): rs2=1, rs1=5, funct3=3, imm=0 → 0x0012B023
    w32(&mut m, 0x8000, 0x0012B023);
    cpu.step(&mut m).unwrap();
    // ld x2, 0(x5): rs1=5, funct3=3, rd=2, imm=0 → 0x0002B103
    w32(&mut m, 0x8004, 0x0002B103);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.read_reg(2), 0xDEAD_BEEF_CAFEBABEu64, "LD harus baca nilai yang disimpan SD");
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
