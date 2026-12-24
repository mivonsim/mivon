//! ExecErr, execute() (jalur instruksi) untuk Rv64Cpu (XLEN=64).
//! Termasuk paging Sv39, S-mode CSR/trap, sret, SBI ecall, dan CLINT timer.

use crate::mem::{AccessFault, MemoryPort};
use std::io::Write;

use super::decode::sext;
use super::decode::Instr;
use super::{
    Priv, Rv64Cpu, CAUSE_INST_PAGE_FAULT, CAUSE_LOAD_PAGE_FAULT, CAUSE_STORE_PAGE_FAULT,
    CSR_MCAUSE, CSR_MEPC, CSR_MIP, CSR_MSTATUS, CSR_MTVAL, CSR_MTVEC, CSR_SCAUSE, CSR_SEPC,
    CSR_SIE, CSR_SIP, CSR_SSTATUS, CSR_STVAL, CSR_STVEC, IRQ_MEI, IRQ_MSI, IRQ_MTI, MSTATUS_MIE,
    MSTATUS_MPIE, MSTATUS_MPP, SSTATUS_SIE, SSTATUS_SPIE, SSTATUS_SPP,
};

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

// ── M extension: funct7 = 0x01 (f7_5 == 1) ──
const F7_M: u8 = 0x01;

// ── M extension funct3 ──
const MUL: u8 = 0;
const MULH: u8 = 1;
const MULHSU: u8 = 2;
const MULHU: u8 = 3;
const DIV: u8 = 4;
const DIVU: u8 = 5;
const REM: u8 = 6;
const REMU: u8 = 7;

// ── PTE bits ──
pub(crate) const PTE_V: u64 = 1 << 0;
pub(crate) const PTE_R: u64 = 1 << 1;
pub(crate) const PTE_W: u64 = 1 << 2;
pub(crate) const PTE_X: u64 = 1 << 3;
pub(crate) const PTE_U: u64 = 1 << 4;
pub(crate) const PTE_A: u64 = 1 << 6;
pub(crate) const PTE_D: u64 = 1 << 7;

// ── SBI function id ──
pub(crate) const SBI_SET_TIMER: u64 = 0;
pub(crate) const SBI_CONSOLE_PUTCHAR: u64 = 1;
pub(crate) const SBI_CONSOLE_GETCHAR: u64 = 2;
pub(crate) const SBI_CLEAR_IPI: u64 = 3;
pub(crate) const SBI_SEND_IPI: u64 = 4;
pub(crate) const SBI_REMOTE_FENCE_I: u64 = 5;
pub(crate) const SBI_REMOTE_SFENCE_VMA: u64 = 6;
pub(crate) const SBI_REMOTE_SFENCE_VMA_ASID: u64 = 7;
pub(crate) const SBI_SHUTDOWN: u64 = 8;
pub(crate) const SBI_BASE: u64 = 16;
pub(crate) const SBI_GET_SPEC_VERSION: u64 = 0;

// ── CLINT (machine timer) addresses ──
const CLINT_MTIME: u64 = 0xBFF8;
const CLINT_MTIMECMP: u64 = 0xC000;

// ── kegagalan eksekusi instruksi (dipanggil step() → trap) ──
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExecErr {
    LoadFault(u64),
    StoreFault(u64),
    Illegal(u32),
    SbiShutdown,
}

/// Info page fault untuk diturunkan ke CpuFault di step().
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageFaultInfo {
    pub cause: u64,
    pub tval: u64,
    pub va: u64,
}

impl Rv64Cpu {
    /// Privilege saat ini.
    #[inline]
    pub(crate) fn priv_mode(&self) -> Priv {
        self.priv_mode
    }

    // ── Paging Sv39 ──
    /// Translate virtual address → physical address menggunakan page table Sv39.
    /// Kalau paging mati (satp.mode != 8) → identity mapping.
    pub(crate) fn translate(
        &self,
        va: u64,
        write: bool,
        exec: bool,
        mem: &dyn MemoryPort,
    ) -> Result<u64, PageFaultInfo> {
        // Paging mati → identity.
        if (self.satp >> 60) & 0xF != 8 {
            return Ok(va);
        }
        let root_ppn = self.satp & 0x000F_FFFF_FFFFFF; // PPN 44-bit (bits 0-43)
        let mut ppn = root_ppn;
        // 3 level: 2, 1, 0 (setiap level 9-bit index, 4KB page, 8-byte PTE).
        for level in (0..3).rev() {
            let shift = 12 + 9 * level;
            let idx = ((va >> shift) & 0x1FF) as u64;
            let pte_addr = (ppn << 12) + idx * 8;
            let pte = mem.read(pte_addr, 8).map_err(|e| PageFaultInfo {
                cause: if exec {
                    CAUSE_INST_PAGE_FAULT
                } else if write {
                    CAUSE_STORE_PAGE_FAULT
                } else {
                    CAUSE_LOAD_PAGE_FAULT
                },
                tval: e.addr,
                va,
            })?;
            if pte & PTE_V == 0 {
                return Err(PageFaultInfo {
                    cause: if exec {
                        CAUSE_INST_PAGE_FAULT
                    } else if write {
                        CAUSE_STORE_PAGE_FAULT
                    } else {
                        CAUSE_LOAD_PAGE_FAULT
                    },
                    tval: pte_addr,
                    va,
                });
            }
            // Permission check (hanya pada leaf page; non-leaf cuma perlu V bit).
            let is_leaf = level == 0 || (pte & 0x700) != 0;
            if is_leaf {
                let u_allowed = (pte & PTE_U) != 0;
                let priv_u = self.priv_mode == Priv::U;
                if priv_u && !u_allowed {
                    return Err(PageFaultInfo {
                        cause: if exec {
                            CAUSE_INST_PAGE_FAULT
                        } else if write {
                            CAUSE_STORE_PAGE_FAULT
                        } else {
                            CAUSE_LOAD_PAGE_FAULT
                        },
                        tval: pte_addr,
                        va,
                    });
                }
                let r_ok = (pte & PTE_R) != 0;
                let w_ok = (pte & PTE_W) != 0;
                let x_ok = (pte & PTE_X) != 0;
                if exec && !x_ok {
                    return Err(PageFaultInfo {
                        cause: CAUSE_INST_PAGE_FAULT,
                        tval: pte_addr,
                        va,
                    });
                }
                if write && !w_ok {
                    return Err(PageFaultInfo {
                        cause: CAUSE_STORE_PAGE_FAULT,
                        tval: pte_addr,
                        va,
                    });
                }
                if !write && !exec && !r_ok {
                    return Err(PageFaultInfo {
                        cause: CAUSE_LOAD_PAGE_FAULT,
                        tval: pte_addr,
                        va,
                    });
                }
            }
            // Akses/A Dirty bits (simplified: tidak write-back ke page table).
            let _ = (pte & PTE_A, pte & PTE_D);
            if is_leaf {
                let page_mask = (1u64 << shift) - 1;
                let pa = ((pte >> 10) & 0x000F_FFFF_FFFFFF) << 12 | (va & page_mask);
                return Ok(pa);
            }
            // Bukan leaf → lanjut ke level bawah.
            ppn = (pte >> 10) & 0x000F_FFFF_FFFFFF; // PPN 44-bit
        }
        // Tidak seharusnya tercapai.
        Err(PageFaultInfo {
            cause: CAUSE_INST_PAGE_FAULT,
            tval: va,
            va,
        })
    }

    // ── CSR read/write ──
    fn csr_read64(&self, addr: u64) -> u64 {
        self.csr(addr).unwrap_or(0)
    }
    fn csr_write64(&mut self, addr: u64, val: u64) {
        match addr {
            CSR_MSTATUS => self.mstatus = val,
            CSR_MIE => self.mie = val,
            CSR_MTVEC => self.mtvec = val,
            _CSR_MSCRATCH => self.mscratch = val,
            CSR_MEPC => self.mepc = val,
            CSR_MCAUSE => self.mcause = val,
            CSR_MTVAL => self.mtval = val,
            CSR_MIP => self.mip = val,
            // S-mode CSR
            CSR_SSTATUS => self.sstatus = val,
            CSR_SIE => self.sie = val,
            CSR_STVEC => self.stvec = val,
            _CSR_SSCRATCH => self.sscratch = val,
            CSR_SEPC => self.sepc = val,
            CSR_SCAUSE => self.scause = val,
            CSR_STVAL => self.stval = val,
            CSR_SIP => self.sip = val,
            _CSR_SEDELEG => self.sedeleg = val,
            _CSR_SATP => self.satp = val,
            _ => {}
        }
    }

    /// Tulis CSR (public untuk dispatcher).
    pub fn write_csr(&mut self, addr: u64, val: u64) {
        self.csr_write64(addr, val);
    }

    // ── Trap internal ──
    /// Trap ke M-mode (set mepc/mcause/mtval, lompat mtvec).
    pub(crate) fn trap(&mut self, cause: u64, tval: u64, pc: u64) {
        self.mepc = pc;
        self.mcause = cause;
        self.mtval = tval;
        let mie = self.mstatus & MSTATUS_MIE;
        self.mstatus = (self.mstatus & !MSTATUS_MPIE) | (mie << 4);
        self.mstatus &= !MSTATUS_MIE;
        self.mstatus = (self.mstatus & !MSTATUS_MPP) | (self.priv_mode as u64) << 11;
        self.priv_mode = Priv::M;
        self.pc = self.mtvec;
    }

    /// Trap ke S-mode (set sepc/scause/stval, lompat stvec).
    pub(crate) fn trap_s(&mut self, cause: u64, tval: u64, pc: u64) {
        self.sepc = pc;
        self.scause = cause;
        self.stval = tval;
        let sie = self.sstatus & SSTATUS_SIE;
        self.sstatus = (self.sstatus & !SSTATUS_SPIE) | (sie << 4);
        self.sstatus &= !SSTATUS_SIE;
        self.sstatus = (self.sstatus & !SSTATUS_SPP) | (self.priv_mode as u64) << 8;
        self.priv_mode = Priv::S;
        self.pc = self.stvec;
    }

    /// sret: pc = sepc, SIE = SPIE, SPP = U, SPIE = 1.
    pub(crate) fn sret(&mut self) {
        self.pc = self.sepc;
        let spie = (self.sstatus & SSTATUS_SPIE) != 0;
        self.sstatus = (self.sstatus & !SSTATUS_SPP) | (spie as u64) * SSTATUS_SIE;
        self.sstatus |= SSTATUS_SPIE; // SPIE = 1 setelah sret
        self.sstatus &= !SSTATUS_SPP; // SPP = 0 (U-mode)
        self.priv_mode = if spie { Priv::U } else { Priv::S };
    }

    /// mret: pc = mepc, MIE = MPIE, MPIE = 1, MPP = 0. Mirror riscv32.
    pub(crate) fn mret(&mut self) {
        self.pc = self.mepc;
        let mpie = (self.mstatus & MSTATUS_MPIE) != 0;
        self.mstatus = (self.mstatus & !MSTATUS_MPP) | (mpie as u64) * MSTATUS_MIE;
        self.mstatus |= MSTATUS_MPIE; // MPIE = 1 setelah mret
        self.mstatus &= !MSTATUS_MPP; // MPP = 0
        self.priv_mode = Priv::M;
    }

    /// pending_interrupt: cek interrupt M-mode (mie/mip) dan S-mode (sie/sip).
    pub(crate) fn pending_interrupt(&self) -> Option<(u64, bool /* is_s */)> {
        // M-mode interrupt (hanya bila priv=M atau MIE global).
        if self.mstatus & MSTATUS_MIE != 0 {
            let pending = self.mip & self.mie;
            if pending & (1 << IRQ_MSI) != 0 {
                return Some((0x8000_0000 | IRQ_MSI as u64, false));
            }
            if pending & (1 << IRQ_MTI) != 0 {
                return Some((0x8000_0000 | IRQ_MTI as u64, false));
            }
            if pending & (1 << IRQ_MEI) != 0 {
                return Some((0x8000_0000 | IRQ_MEI as u64, false));
            }
        }
        // S-mode interrupt.
        if self.sstatus & SSTATUS_SIE != 0 {
            let pending = self.sip & self.sie;
            if pending & (1 << IRQ_MSI) != 0 {
                return Some((0x8000_0000 | IRQ_MSI as u64, true));
            }
            if pending & (1 << IRQ_MTI) != 0 {
                return Some((0x8000_0000 | IRQ_MTI as u64, true));
            }
            if pending & (1 << IRQ_MEI) != 0 {
                return Some((0x8000_0000 | IRQ_MEI as u64, true));
            }
        }
        None
    }

    /// CLINT timer check: set SIP MTIE (bit 7) dan MIP MTIE bila mtime >= mtimecmp.
    pub(crate) fn check_clint_timer(&mut self) {
        if self.mtime >= self.mtimecmp {
            self.sip |= 1 << IRQ_MTI;
            self.mip |= 1 << IRQ_MTI;
        }
    }

    /// SBI ecall handler. Return `Err(ExecErr::SbiShutdown)` untuk SBI_SHUTDOWN.
    pub(crate) fn sbi_ecall(
        &mut self,
        a0: u64,
        _a1: u64,
        _a2: u64,
        a7: u64,
    ) -> Result<(), ExecErr> {
        match a7 {
            SBI_CONSOLE_PUTCHAR => {
                let c = a0 as u8;
                if c != 0 {
                    print!("{}", c as char);
                    std::io::stdout().flush().ok();
                }
                Ok(())
            }
            SBI_CONSOLE_GETCHAR => {
                self.regs[10] = !0u64; // a0 = -1 (tidak ada input)
                Ok(())
            }
            SBI_SET_TIMER => {
                self.mtimecmp = a0;
                self.sip &= !(1 << IRQ_MTI);
                self.mip &= !(1 << IRQ_MTI);
                Ok(())
            }
            SBI_SHUTDOWN => Err(ExecErr::SbiShutdown),
            SBI_SEND_IPI => {
                // Single-hart system: set MSIE for this hart (target hart ignored)
                self.mip |= 1 << IRQ_MSI;
                Ok(())
            }
            SBI_REMOTE_FENCE_I => {
                // No I-cache in simple interpreter → no-op
                Ok(())
            }
            SBI_REMOTE_SFENCE_VMA => {
                // No TLB in simple interpreter → no-op
                Ok(())
            }
            SBI_REMOTE_SFENCE_VMA_ASID => {
                // No TLB/ASID in simple interpreter → no-op
                Ok(())
            }
            SBI_BASE => {
                // Return implementation ID (0 = not specified) in a0, version in a1
                self.regs[10] = 0; // sbi implementation id
                self.regs[11] = 1; // sbi spec version
                Ok(())
            }
            _ => Ok(()), // SBI tak dikenal → abaikan
        }
    }
}

// ── execute() jalur instruksi ──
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
                let pa = self
                    .translate(ea, false, false, mem)
                    .map_err(|pf| ExecErr::LoadFault(pf.tval))?;
                let v = match op {
                    LB => mem
                        .read(pa, 1)
                        .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?
                        as i8 as u64,
                    LH => mem
                        .read(pa, 2)
                        .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?
                        as i16 as u64,
                    LW => mem
                        .read(pa, 4)
                        .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?
                        as i32 as u64,
                    LD => mem
                        .read(pa, 8)
                        .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?,
                    LBU => mem
                        .read(pa, 1)
                        .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?
                        as u64,
                    LHU => mem
                        .read(pa, 2)
                        .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?
                        as u64,
                    LWU => mem
                        .read(pa, 4)
                        .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?
                        as u64,
                    _ => return Err(ExecErr::Illegal(0)),
                };
                self.regs[rd as usize] = v;
            }
            Instr::Store { op, rs1, rs2, imm } => {
                let ea = self.regs[rs1 as usize].wrapping_add(imm as u64);
                let pa = self
                    .translate(ea, true, false, mem)
                    .map_err(|pf| ExecErr::StoreFault(pf.tval))?;
                let v = self.regs[rs2 as usize];
                match op {
                    SB => mem
                        .write(pa, 1, v as u64)
                        .map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?,
                    SH => mem
                        .write(pa, 2, v as u64)
                        .map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?,
                    SW => mem
                        .write(pa, 4, v as u64)
                        .map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?,
                    SD => mem
                        .write(pa, 8, v)
                        .map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?,
                    _ => return Err(ExecErr::Illegal(0)),
                }
            }
            Instr::OpImm { op, rd, rs1, imm } => {
                let a = self.regs[rs1 as usize];
                let shamt = (imm as u64) & 0x3f;
                let is_srai = ((imm as u64) & 0x400) != 0; // imm bit 10 = funct7 bit 5
                let r = match op {
                    ADDI => a.wrapping_add(imm as u64),
                    SLLI => a.rotate_left(shamt as u32),
                    SLTI => u64::from((a as i64) < (imm as i64)),
                    SLTIU => u64::from(a < (imm as u64)),
                    XORI => a ^ (imm as u64),
                    SRLI => {
                        if is_srai {
                            ((a as i64) >> shamt) as u64
                        } else {
                            a >> shamt
                        }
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
                let f3 = (op & 7) as u8;
                let funct7 = ((op >> 3) & 0x7f) as u8; // funct7 7-bit (op bits [9:3])
                let is_sra = (funct7 & 0x20) != 0; // funct7 bit 5
                let is_m = funct7 == F7_M; // funct7 == 0x01
                let r = if is_m {
                    // M extension: mul/div/rem (funct7 = 0x01)
                    match f3 {
                        MUL => a.wrapping_mul(b),
                        MULH => {
                            // (a * b) >> 64, signed high 64 bits
                            let prod = (a as i128).wrapping_mul(b as i128);
                            (prod >> 64) as u64
                        }
                        MULHSU => {
                            // a signed, b unsigned
                            let prod = (a as i128).wrapping_mul(b as u128 as i128);
                            (prod >> 64) as u64
                        }
                        MULHU => {
                            // (a * b) >> 64, unsigned high 64 bits
                            let prod = (a as u128).wrapping_mul(b as u128);
                            (prod >> 64) as u64
                        }
                        DIV => {
                            // Signed division. Div-by-zero → all ones. Overflow (MIN/-1) → MIN.
                            if b == 0 {
                                u64::MAX
                            } else if a == i64::MIN as u64 && b == (i64::MAX as u64).wrapping_add(1)
                            {
                                a
                            } else {
                                (a as i64).wrapping_div(b as i64) as u64
                            }
                        }
                        DIVU => {
                            if b == 0 {
                                u64::MAX
                            } else {
                                a / b
                            }
                        }
                        REM => {
                            if b == 0 {
                                a
                            } else if a == i64::MIN as u64 && b == 1 {
                                0
                            } else {
                                (a as i64).wrapping_rem(b as i64) as u64
                            }
                        }
                        REMU => {
                            if b == 0 {
                                a
                            } else {
                                a % b
                            }
                        }
                        _ => return Err(ExecErr::Illegal(0)),
                    }
                } else {
                    match f3 {
                        0 if !is_sra => a.wrapping_add(b),     // ADD (funct7=0x00)
                        0 if is_sra => a.wrapping_sub(b),      // SUB (funct7=0x20)
                        1 => a.rotate_left((b & 0x3f) as u32), // SLL
                        SLT => u64::from((a as i64) < (b as i64)),
                        SLTU => u64::from(a < b),
                        XOR => a ^ b,
                        SRL => a >> (b & 0x3f),
                        SRA => ((a as i64) >> (b & 0x3f)) as u64,
                        OR => a | b,
                        AND => a & b,
                        _ => return Err(ExecErr::Illegal(0)),
                    }
                };
                self.regs[rd as usize] = r;
            }
            Instr::Fence => {}
            Instr::FenceI => {} // FENCE.I: no-op for simple interpreter (no I-cache)
            Instr::Amo { op, rd, rs1, rs2 } => {
                let ea = self.regs[rs1 as usize].wrapping_add(0);
                let pa = self
                    .translate(ea, true, false, mem)
                    .map_err(|pf| ExecErr::StoreFault(pf.tval))?;
                let old = mem
                    .read(pa, 8)
                    .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?;
                let b = self.regs[rs2 as usize];

                let new = match op {
                    0b000 => old.wrapping_add(b), // AMOADD.W
                    0b001 => b,                   // AMOSWAP.W
                    0b010 => old,                 // LR.W  (no store)
                    0b011 => b,                   // SC.W  (store b, success=1)
                    _ => return Err(ExecErr::Illegal(0)),
                };
                if op != 0b010 {
                    // LR doesn't write memory
                    mem.write(pa, 8, new)
                        .map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?;
                }
                self.regs[rd as usize] = match op {
                    0b011 => 1, // SC.W success
                    _ => old,
                };
            }
            Instr::C(raw) => {
                // RISC-V C extension (compressed 16-bit instructions).
                // Common subset: ADDI/ADD/LI/LUI/ADDI16SP/LW/SW/MV/JR/JAL/EBREAK.
                let raw = raw as u32;
                let op = raw & 3;
                let funct3 = (raw >> 13) & 7;
                let rd = ((raw >> 7) & 31) as u8;
                let rs1 = ((raw >> 15) & 31) as u8;
                let rs2 = ((raw >> 20) & 31) as u8;
                match op {
                    0b00 => {
                        // C.ADDI (op=00, funct3=000) / C.EBREAK (funct3=000, rs2=00000) / C.NOP
                        if funct3 == 0 && rs1 != 0 && rs2 == 0 && rd != 0 {
                            let imm = (((raw >> 12) & 1) << 5) | (((raw >> 2) & 31) << 0);
                            let imm = sext(imm as u64, 6);
                            self.regs[rd as usize] =
                                self.regs[rs1 as usize].wrapping_add(imm as u64);
                            self.pc = pc.wrapping_add(2);
                            return Ok(());
                        }
                        if funct3 == 0 && rs1 == 0 && rs2 == 0 && rd == 0 {
                            // C.NOP (C.ADDI x0,x0,0 — same encoding as C.EBREAK, treated as NOP)
                            self.pc = pc.wrapping_add(2);
                            return Ok(());
                        }
                    }
                    0b01 => {
                        // C.LI (op=01, rd != 0) / C.ADDI16SP (rd == 0)
                        if rd != 0 {
                            let imm = (((raw >> 12) & 1) << 5)
                                | (((raw >> 6) & 3) << 3)
                                | (((raw >> 5) & 1) << 2)
                                | (((raw >> 2) & 7) << 0);
                            let imm = sext(imm as u64, 6);
                            self.regs[rd as usize] = imm as u64;
                            self.pc = pc.wrapping_add(2);
                            return Ok(());
                        }
                        // C.ADDI16SP
                        let imm = (((raw >> 12) & 1) << 6)
                            | (((raw >> 6) & 3) << 4)
                            | (((raw >> 5) & 1) << 3)
                            | (((raw >> 3) & 1) << 2)
                            | (((raw >> 7) & 1) << 1)
                            | (((raw >> 2) & 1) << 0);
                        let imm = sext(imm as u64, 7);
                        self.regs[2] = self.regs[2].wrapping_add(imm as u64);
                        self.pc = pc.wrapping_add(2);
                        return Ok(());
                    }
                    0b10 => {
                        // C.LW / C.SW
                        let imm = (((raw >> 12) & 1) << 5) | (((raw >> 5) & 7) << 2);
                        let ea = self.regs[rs1 as usize].wrapping_add((imm as u64) << 2);
                        let pa = self
                            .translate(ea, false, false, mem)
                            .map_err(|pf| ExecErr::LoadFault(pf.tval))?;
                        match funct3 {
                            0b010 => {
                                // C.LW
                                let v = mem
                                    .read(pa, 4)
                                    .map_err(|e: AccessFault| ExecErr::LoadFault(e.addr))?;
                                self.regs[rd as usize] = v as u64;
                            }
                            0b011 => {
                                // C.SW
                                let v = self.regs[rs2 as usize];
                                mem.write(pa, 4, v as u64)
                                    .map_err(|e: AccessFault| ExecErr::StoreFault(e.addr))?;
                            }
                            _ => return Err(ExecErr::Illegal(0)),
                        }
                        self.pc = pc.wrapping_add(2);
                        return Ok(());
                    }
                    0b11 => {
                        // C.JAL (op=11, funct3=001) / C.JR (op=11, funct3=000, rs1!=0) / C.MV (op=11, funct3=000, rs1=0)
                        if funct3 == 0b001 {
                            // C.JAL
                            self.regs[1] = pc.wrapping_add(2);
                            let imm = (((raw >> 12) & 1) << 11)
                                | (((raw >> 11) & 1) << 4)
                                | (((raw >> 10) & 1) << 9)
                                | (((raw >> 9) & 1) << 8)
                                | (((raw >> 8) & 1) << 7)
                                | (((raw >> 7) & 1) << 6)
                                | (((raw >> 6) & 1) << 5)
                                | (((raw >> 5) & 1) << 3)
                                | (((raw >> 4) & 1) << 2)
                                | (((raw >> 3) & 1) << 1)
                                | (((raw >> 2) & 1) << 0);
                            let imm = sext(imm as u64, 12);
                            self.pc = pc.wrapping_add(imm as u64);
                            return Ok(());
                        }
                        if funct3 == 0b000 {
                            if rs1 != 0 {
                                // C.JR
                                self.pc = self.regs[rs1 as usize];
                                return Ok(());
                            }
                            // C.MV
                            self.regs[rd as usize] = self.regs[rs2 as usize];
                            self.pc = pc.wrapping_add(2);
                            return Ok(());
                        }
                        if funct3 == 0b100 && rs2 == 0 {
                            // C.JALR
                            self.regs[1] = pc.wrapping_add(2);
                            self.pc = self.regs[rs1 as usize];
                            return Ok(());
                        }
                        return Err(ExecErr::Illegal(0));
                    }
                    _ => return Err(ExecErr::Illegal(0)),
                }
            }
            Instr::Csr {
                op,
                rd,
                rs1,
                csr,
                zimm,
            } => {
                let old = self.csr_read64(csr);
                match op {
                    0b001 => {
                        // CSRRW
                        self.csr_write64(csr, self.regs[rs1 as usize]);
                    }
                    0b010 => {
                        // CSRRS
                        if rs1 != 0 {
                            self.csr_write64(csr, old | self.regs[rs1 as usize]);
                        }
                    }
                    0b011 => {
                        // CSRRC
                        if rs1 != 0 {
                            self.csr_write64(csr, old & !self.regs[rs1 as usize]);
                        }
                    }
                    0b101 => {
                        // CSRRWI
                        self.csr_write64(csr, zimm);
                    }
                    0b110 => {
                        // CSRRSI
                        if zimm != 0 {
                            self.csr_write64(csr, old | zimm);
                        }
                    }
                    0b111 => {
                        // CSRRCI
                        if zimm != 0 {
                            self.csr_write64(csr, old & !zimm);
                        }
                    }
                    _ => return Err(ExecErr::Illegal(0)),
                }
                if rd != 0 {
                    self.regs[rd as usize] = old;
                }
            }
        }
        self.pc = pc.wrapping_add(4);
        Ok(())
    }
}
