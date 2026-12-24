//! ExecErr, execute() (jalur instruksi) untuk Rv32Cpu.

use crate::mem::MemoryPort;

use super::{decode::sext, Instr, Rv32Cpu};

/// Kesalahan eksekusi instruksi.
pub(crate) enum ExecErr {
    LoadFault(u64),
    StoreFault(u64),
    Illegal(u32),
}

impl Rv32Cpu {
    pub(crate) fn execute(
        &mut self,
        base_pc: u64,
        instr: Instr,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), ExecErr> {
        match instr {
            Instr::Lui { rd, imm } => {
                self.write_rd(rd, imm);
                self.pc = base_pc + 4;
            }
            Instr::Auipc { rd, imm } => {
                self.write_rd(rd, (base_pc as i64).wrapping_add(imm as i64) as u64);
                self.pc = base_pc + 4;
            }
            Instr::Jal { rd, imm } => {
                self.write_rd(rd, base_pc + 4);
                self.pc = (base_pc as i64).wrapping_add(imm) as u64;
            }
            Instr::Jalr { rd, rs1, imm } => {
                let target = (self.regs[rs1 as usize] as i64).wrapping_add(imm) as u64 & !1;
                self.write_rd(rd, base_pc + 4);
                self.pc = target;
            }
            Instr::Branch { op, rs1, rs2, imm } => {
                let a = self.regs[rs1 as usize] as i32;
                let b = self.regs[rs2 as usize] as i32;
                let taken = match op {
                    0 => a == b,                   // BEQ
                    1 => a != b,                   // BNE
                    4 => a < b,                    // BLT
                    5 => a >= b,                   // BGE
                    6 => (a as u32) < (b as u32),  // BLTU
                    7 => (a as u32) >= (b as u32), // BGEU
                    _ => return Err(ExecErr::Illegal(0)),
                };
                self.pc = if taken {
                    (base_pc as i64).wrapping_add(imm) as u64
                } else {
                    base_pc + 4
                };
            }
            Instr::Load { op, rd, rs1, imm } => {
                let addr = (self.regs[rs1 as usize] as i64).wrapping_add(imm) as u64;
                let size = match op {
                    0 => 1, // LB
                    1 => 2, // LH
                    2 => 4, // LW
                    4 => 1, // LBU
                    5 => 2, // LHU
                    _ => return Err(ExecErr::Illegal(0)),
                };
                let v = mem.read(addr, size).map_err(|_| ExecErr::LoadFault(addr))?;
                let val = match op {
                    0 => sext(v, (size as u32) * 8) as u64,
                    1 => sext(v, (size as u32) * 8) as u64,
                    _ => v,
                };
                self.write_rd(rd, val);
                self.pc = base_pc + 4;
            }
            Instr::Store { op, rs1, rs2, imm } => {
                let addr = (self.regs[rs1 as usize] as i64).wrapping_add(imm) as u64;
                let size = match op {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => return Err(ExecErr::Illegal(0)),
                };
                mem.write(addr, size, self.regs[rs2 as usize])
                    .map_err(|_| ExecErr::StoreFault(addr))?;
                self.pc = base_pc + 4;
            }
            Instr::OpImm { op, rd, rs1, imm } => {
                let a = self.regs[rs1 as usize] as u32;
                let imm32 = imm as u32;
                let val = match op {
                    0 => a.wrapping_add(imm32),              // ADDI
                    1 => a.wrapping_shl(imm32 & 0x1f),       // SLLI
                    2 => ((a as i32) < (imm as i32)) as u32, // SLTI
                    3 => (a < imm32) as u32,                 // SLTIU
                    4 => a ^ imm32,                          // XORI
                    5 => {
                        // SRLI (imm[11:5]=0) / SRAI (imm[11:5]=0x20 → bit 10).
                        let shamt = imm32 & 0x1f;
                        if imm & 0x400 != 0 {
                            ((a as i32) >> shamt) as u32
                        } else {
                            a >> shamt
                        }
                    }
                    6 => a | imm32, // ORI
                    7 => a & imm32, // ANDI
                    _ => return Err(ExecErr::Illegal(0)),
                };
                self.write_rd(rd, val as u64);
                self.pc = base_pc + 4;
            }
            Instr::Op { op, rd, rs1, rs2 } => {
                let a = self.regs[rs1 as usize] as u32;
                let b = self.regs[rs2 as usize] as u32;
                let val = match op {
                    // funct7=0 (bit 3 = 0): integer ops
                    0x0 => a.wrapping_add(b),                  // ADD
                    0x20 => a.wrapping_sub(b),                 // SUB
                    0x1 => a.wrapping_shl(b & 0x1f),           // SLL
                    0x2 => ((a as i32) < (b as i32)) as u32,   // SLT
                    0x3 => (a < b) as u32,                     // SLTU
                    0x4 => a ^ b,                              // XOR
                    0x5 => a >> (b & 0x1f),                    // SRL
                    0x25 => ((a as i32) >> (b & 0x1f)) as u32, // SRA
                    0x6 => a | b,                              // OR
                    0x7 => a & b,                              // AND
                    // funct7=1 (bit 3 = 1): M extension
                    0x8 => a.wrapping_mul(b), // MUL (low)
                    0x9 => {
                        // MULH: signed rs1 × signed rs2, ambil high 32-bit.
                        (((a as i32 as i128) * (b as i32 as i128)) >> 32) as u32
                    }
                    0xa => {
                        // MULHSU: signed rs1 × unsigned rs2, high 32-bit.
                        (((a as i32 as i128) * (b as u128 as i128)) >> 32) as u32
                    }
                    0xb => {
                        // MULHU: unsigned × unsigned, high 32-bit.
                        (((a as u64) * (b as u64)) >> 32) as u32
                    }
                    0xc => {
                        // DIV
                        if b == 0 {
                            0xffff_ffff
                        } else if a == 0x8000_0000 && b == 0xffff_ffff {
                            a
                        } else {
                            ((a as i32) / (b as i32)) as u32
                        }
                    }
                    0xd => {
                        // DIVU
                        a.checked_div(b).unwrap_or(0xffff_ffff)
                    }
                    0xe => {
                        // REM
                        if b == 0 {
                            a
                        } else if a == 0x8000_0000 && b == 0xffff_ffff {
                            0
                        } else {
                            ((a as i32) % (b as i32)) as u32
                        }
                    }
                    0xf => {
                        // REMU
                        if b == 0 {
                            a
                        } else {
                            a % b
                        }
                    }
                    _ => return Err(ExecErr::Illegal(0)),
                };
                self.write_rd(rd, val as u64);
                self.pc = base_pc + 4;
            }
            Instr::Fence => {
                self.pc = base_pc + 4; // nop (single-core)
            }
            Instr::Csr {
                op,
                rd,
                rs1,
                csr,
                zimm,
            } => {
                eprintln!(
                    "DEBUG: CSR op={} rd={} rs1={} csr=0x{:x} zimm={} pc=0x{:x}",
                    op, rd, rs1, csr, zimm, base_pc
                );
                let old = self.csr_read(csr).ok_or(ExecErr::Illegal(0))?;
                eprintln!(
                    "DEBUG:   old=0x{:x} regs[rs1]=0x{:x}",
                    old, self.regs[rs1 as usize]
                );
                let (new, _wval) = match op {
                    // BUG FIX: CSRRW (op=1) menulis nilai REGISTER rs1 —
                    // sebelumnya menulis `zimm` (= field rs1 sebagai angka),
                    // sehingga `csrrw x0, mtvec, a0` (a0=0x800) menyetel mtvec=10
                    // bukan 0x800 → trap melompat ke alamat salah.
                    1 => {
                        let w = self.regs[rs1 as usize];
                        (Some(w), w)
                    }
                    2 => {
                        // CSRRS: set bit (selalu tulis kembali, walaupun rs1=x0)
                        let w = old | self.regs[rs1 as usize];
                        (Some(w), w)
                    }
                    3 => {
                        // CSRRC: clear bit (selalu tulis kembali, walaupun rs1=x0)
                        let w = old & !self.regs[rs1 as usize];
                        (Some(w), w)
                    }
                    5 => (Some(zimm), zimm), // CSRRWI
                    6 => {
                        let w = old | zimm; // CSRRSI
                        (Some(w), w)
                    }
                    7 => {
                        let w = old & !zimm; // CSRRCI
                        (Some(w), w)
                    }
                    _ => return Err(ExecErr::Illegal(0)),
                };
                if let Some(w) = new {
                    if !self.csr_write(csr, w) {
                        return Err(ExecErr::Illegal(0));
                    }
                }
                self.write_rd(rd, old);
                self.pc = base_pc + 4;
            }
        }
        Ok(())
    }
}
