//! ExecErr, execute() (jalur instruksi) untuk Rv64Cpu (XLEN=64).

use crate::mem::{AccessFault, MemoryPort};

use super::{
    Rv64Cpu, MSTATUS_MIE, MSTATUS_MPIE, CAUSE_ECALL_M, CAUSE_BREAKPOINT, IRQ_MEI, IRQ_MSI, IRQ_MTI,
};
use super::decode::{Decoded, Instr};

// ── branch funct3 ──
const BEQ: u8 = 0;
const BNE: u8 = 1;
const BLT: u8 = 4;
const BGE: u8 = 5;
const BLTU: u8 = 6;
const BGEU: u8 = 7;

// ── load funct3 ──
const LB: u8 = 0;
const LH: u8 = 1;
const LW: u8 = 2;
const LD: u8 = 3;
const LBU: u8 = 4;
const LHU: u8 = 5;
const LWU: u8 = 6;

// ── store funct3 ──
const SB: u8 = 0;
const SH: u8 = 1;
const SW: u8 = 2;
const SD: u8 = 3;

// ── op-imm funct3 ──
const ADDI: u8 = 0;
const SLLI: u8 = 1;
const SLTI: u8 = 2;
const SLTIU: u8 = 3;
const XORI: u8 = 4;
const SRLI: u8 = 5;
const SRAI: u8 = 5; // dipisahkan lewat bit 5 imm (0x40)
const ORI: u8 = 6;
const ANDI: u8 = 7;

// ── op funct3 ──
const ADD: u8 = 0;
const SLL: u8 = 1;
const SLT: u8 = 2;
const SLTU: u8 = 3;
const XOR: u8 = 4;
const SRL: u8 = 5;
const SRA: u8 = 5; // dipisahkan lewat funct7 bit 5 (0x20)
const OR: u8 = 6;
const AND: u8 = 7;

// ── op funct7 bit 5 ──
const F7_5: u8 = 0x20;

// ── kegagalan eksekusi instruksi (dipanggil step() → trap) ──
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExecErr {
    LoadFault(u64),
    StoreFault(u64),
    Illegal(u32),
}

impl Rv64Cpu {
    pub(crate) fn execute(
        &mut self,
        pc: u64,
        instr: Instr,
        mem: &mut dyn MemoryPort,
    ) -> Result<(), ExecErr> {
        match instr {
            Instr::Lui { rd, imm } => {
                self.regs[rd as usize] = imm;
            }
            Instr::Auipc { rd, imm } => {
                self.regs[rd as usize] = pc.wrapping_add(imm as u64);
            }
            Instr::Jal { rd, imm } => {
                self.regs[rd as usize] = pc.wrapping_add(4);
                self.pc = pc.wrapping_add(imm as u64);
                return Ok(());
            }
            Instr::Jalr { rd, rs1, imm } => {
                let target = self.regs[rs1 as usize].wrapping_add(imm as u64) & !1u64;
                self.regs[rd as usize] = pc.wrapping_add(4);
                self.pc = target;
                return Ok(());
            }
            Instr::Branch { op, rs1, rs2, imm } => {
                let a = self.regs[rs1 as usize];
                let b = self.regs[rs2 as usize];
                let taken = match op {
                    BEQ => a == b,
                    BNE => a != b,
                    BLT => (a as i64) < (b as i64),
                    BGE => (a as i64) >= (b as i64),
                    BLTU => a < b,
                    BGEU => a >= b,
                    _ => return Err(ExecErr::Illegal(0)),
                };
                if taken {
                    self.pc = pc.wrapping_add(imm as u64);
                    return Ok(());
                }
            }
            Instr::Load { op, rd, rs1, imm } => {
                let ea = self.regs[rs1 as usize].wrapping_add(imm as u64);
                let v = match op {
                    LB => mem.read(ea, 1).map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))? as i8 as u64,
                    LH => mem.read(ea, 2).map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))? as i16 as u64,
                    LW => mem.read(ea, 4).map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))? as i32 as u64,
                    LD => mem.read(ea, 8).map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?,
                    LBU => mem.read(ea, 1).map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))? as u64,
                    LHU => mem.read(ea, 2).map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))? as u64,
                    LWU => mem.read(ea, 4).map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))? as u64,
                    _ => return Err(ExecErr::Illegal(0)),
                };
                self.regs[rd as usize] = v;
            }
            Instr::Store { op, rs1, rs2, imm } => {
                let ea = self.regs[rs1 as usize].wrapping_add(imm as u64);
                let v = self.regs[rs2 as usize];
                match op {
                    SB => mem.write(ea, 1, v as u64).map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?,
                    SH => mem.write(ea, 2, v as u64).map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?,
                    SW => mem.write(ea, 4, v as u64).map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?,
                    SD => mem.write(ea, 8, v).map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?,
                    _ => return Err(ExecErr::Illegal(0)),
                }
            }
            Instr::OpImm { op, rd, rs1, imm } => {
                let a = self.regs[rs1 as usize];
                let shamt = (imm as u64) & 0x3f;
                let is_srai = (imm as u64) & 0x40 != 0;
                let r = match op {
                    ADDI => a.wrapping_add(imm as u64),
                    SLLI => a.rotate_left(shamt as u32),
                    SLTI => u64::from((a as i64) < (imm as i64)),
                    SLTIU => u64::from(a < (imm as u64)),
                    XORI => a ^ (imm as u64),
                    SRLI => {
                        if is_srai { ((a as i64) >> shamt) as u64 } else { a >> shamt }
                    }
                    ORI => a | (imm as u64),
                    ANDI => a & (imm as u64),
                    _ => return Err(ExecErr::Illegal(0)),
                };
                self.regs[rd as usize] = r;
            }
            Instr::Op { op, rd, rs1, rs2 } => {
                let a = self.regs[rs1 as usize];
                let b = self.regs[rs2 as usize];
                let f3 = op & 7;
                let f7_5 = (op >> 3) & 0x1f;
                let is_sra = f7_5 & F7_5 != 0;
                let r = match f3 {
                    ADD => a.wrapping_add(b),
                    SLL => a.rotate_left((b & 0x3f) as u32),
                    SLT => u64::from((a as i64) < (b as i64)),
                    SLTU => u64::from(a < b),
                    XOR => a ^ b,
                    SRL => a >> (b & 0x3f),
                    SRA => ((a as i64) >> (b & 0x3f)) as u64,
                    OR => a | b,
                    AND => a & b,
                    _ => return Err(ExecErr::Illegal(0)),
                };
                self.regs[rd as usize] = r;
            }
            Instr::Fence => {}
            Instr::Csr { op, rd, rs1, csr, zimm } => {
                let (old, new) = match op {
                    0b001 => { // CSRRW
                        let old = self.csr_read(csr);
                        self.csr_write(csr, self.regs[rs1 as usize]);
                        (old, self.regs[rs1 as usize])
                    }
                    0b010 => { // CSRRS
                        let old = self.csr_read(csr);
                        let v = self.regs[rs1 as usize];
                        if rs1 != 0 { self.csr_write(csr, old | v); }
                        (old, old | v)
                    }
                    0b011 => { // CSRRC
                        let old = self.csr_read(csr);
                        let v = self.regs[rs1 as usize];
                        if rs1 != 0 { self.csr_write(csr, old & !v); }
                        (old, old & !v)
                    }
                    0b101 => { // CSRRWI
                        let old = self.csr_read(csr);
                        self.csr_write(csr, zimm);
                        (old, zimm)
                    }
                    0b110 => { // CSRRSI
                        let old = self.csr_read(csr);
                        if zimm != 0 { self.csr_write(csr, old | zimm); }
                        (old, old | zimm)
                    }
                    0b111 => { // CSRRCI
                        let old = self.csr_read(csr);
                        if zimm != 0 { self.csr_write(csr, old & !zimm); }
                        (old, old & !zimm)
                    }
                    _ => return Err(ExecErr::Illegal(0)),
                };
                if rd != 0 { self.regs[rd as usize] = old; }
            }
        }
        self.pc = pc.wrapping_add(4);
        Ok(())
    }

    fn csr_read(&self, addr: u64) -> u64 {
        self.csr(addr).unwrap_or(0)
    }
    fn csr_write(&mut self, addr: u64, val: u64) {
        match addr {
            CSR_MSTATUS => self.mstatus = val,
            CSR_MIE => self.mie = val,
            CSR_MTVEC => self.mtvec = val,
            CSR_MSCRATCH => self.mscratch = val,
            CSR_MEPC => self.mepc = val,
            CSR_MCAUSE => self.mcause = val,
            CSR_MTVAL => self.mtval = val,
            CSR_MIP => self.mip = val,
            _ => {}
        }
    }
}

impl Rv64Cpu {
    /// Trap internal (set mepc/mcause/mtval, lompat mtvec).
    pub(crate) fn trap(&mut self, cause: u64, tval: u64, pc: u64) {
        self.mepc = pc;
        self.mcause = cause;
        self.mtval = tval;
        // MIE→MPIE, MIE=0
        let mie = self.mstatus & MSTATUS_MIE;
        self.mstatus = (self.mstatus & !MSTATUS_MPIE) | (mie << 4);
        self.mstatus &= !MSTATUS_MIE;
        self.pc = self.mtvec;
    }

    pub(crate) fn pending_interrupt(&self) -> Option<u32> {
        let pending = self.mip & self.mie;
        if pending & (1 << IRQ_MSI) != 0 { return Some(IRQ_MSI); }
        if pending & (1 << IRQ_MTI) != 0 { return Some(IRQ_MTI); }
        if pending & (1 << IRQ_MEI) != 0 { return Some(IRQ_MEI); }
        None
    }
}
