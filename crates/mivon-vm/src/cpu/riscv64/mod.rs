//! Interpreter RISC-V RV64IM + Zicsr — mode Interpreter (R2), XLEN=64.
//!
//! Set instruksi: RV64I (LUI/AUIPC/JAL/JALR/branch/load/store/OP-IMM/OP/
//! FENCE/ECALL/EBREAK/MRET) + M (mul/div/rem) + Zicsr (csrrw/csrrs/csrrc +
//! varian immediate) + interrupt machine (mie/mip, MSIE/MTIE/MEIE).
//!
//! Submodul (1 file = 1 tanggung jawab):
//! - csr   — CSR read/write, trap, mret, pending_interrupt
//! - decode — sext, Decoded/Instr enums, decode()
//! - execute — ExecErr, execute() (jalur instruksi)
//! - step — CpuCore impl (reset, step, pc, set_pc, raise_interrupt, …)
//! - snapshot — snapshot()/restore()
//! - tests — uji unit

pub mod csr;
pub mod decode;
pub mod execute;
pub mod step;
pub mod snapshot;
pub mod tests;

use decode::{decode, Decoded, Instr, sext};

use crate::cpu::{CpuCore, CpuFault, CpuStep, Isa};
use crate::mem::MemoryPort;
use crate::snapshot::{Reader, Writer};

const RV64_SNAPSHOT_VER: u8 = 1;

// ── mstatus bits ──
pub(crate) const MSTATUS_MIE: u64 = 0x8;
pub(crate) const MSTATUS_MPIE: u64 = 0x80;
pub(crate) const MSTATUS_MPP: u64 = 0x1800;

// ── CSR address ──
pub(crate) const CSR_MSTATUS: u64 = 0x300;
pub(crate) const CSR_MIE: u64 = 0x304;
pub(crate) const CSR_MTVEC: u64 = 0x305;
pub(crate) const CSR_MSCRATCH: u64 = 0x340;
pub(crate) const CSR_MEPC: u64 = 0x341;
pub(crate) const CSR_MCAUSE: u64 = 0x342;
pub(crate) const CSR_MTVAL: u64 = 0x343;
pub(crate) const CSR_MIP: u64 = 0x344;

// ── Trap cause (exception) ──
pub(crate) const CAUSE_INST_ACCESS_FAULT: u64 = 1;
pub(crate) const CAUSE_ILLEGAL_INSTRUCTION: u64 = 2;
pub(crate) const CAUSE_BREAKPOINT: u64 = 3;
pub(crate) const CAUSE_LOAD_ACCESS_FAULT: u64 = 5;
pub(crate) const CAUSE_STORE_ACCESS_FAULT: u64 = 7;
pub(crate) const CAUSE_ECALL_M: u64 = 11;

// ── Interrupt pending (mip/mie) ──
pub(crate) const IRQ_MSI: u32 = 3;
pub(crate) const IRQ_MTI: u32 = 7;
pub(crate) const IRQ_MEI: u32 = 11;

/// CPU RISC-V 64-bit (RV64IM + Zicsr).
#[derive(Debug, Clone)]
pub struct Rv64Cpu {
    regs: [u64; 32],
    pc: u64,
    // CSR (64-bit pada RV64)
    mstatus: u64,
    mtvec: u64,
    mepc: u64,
    mcause: u64,
    mtval: u64,
    mscratch: u64,
    mie: u64,
    mip: u64,
    /// Garis interrupt level-sensitive dari `raise_interrupt` (16 line).
    irq_level: [bool; 16],
    /// Jumlah instruksi/step dieksekusi.
    cycles: u64,
    /// Kondisi berhenti guest (`ebreak` → trap internal, PC=p mtvec).
    halt: Option<(u64, u64)>,
}

impl Rv64Cpu {
    pub fn new() -> Self {
        let mut cpu = Self {
            regs: [0; 32],
            pc: 0,
            mstatus: 0,
            mtvec: 0,
            mepc: 0,
            mcause: 0,
            mtval: 0,
            mscratch: 0,
            mie: 0,
            mip: 0,
            irq_level: [false; 16],
            cycles: 0,
            halt: None,
        };
        cpu.reset();
        cpu
    }

    /// Baca CSR umum (dipakai test). CSR tak dikenal → None.
    pub fn csr(&self, addr: u64) -> Option<u64> {
        match addr {
            CSR_MSTATUS => Some(self.mstatus),
            CSR_MIE => Some(self.mie),
            CSR_MTVEC => Some(self.mtvec),
            CSR_MSCRATCH => Some(self.mscratch),
            CSR_MEPC => Some(self.mepc),
            CSR_MCAUSE => Some(self.mcause),
            CSR_MTVAL => Some(self.mtval),
            CSR_MIP => Some(self.mip),
            _ => None,
        }
    }

    pub fn cycles(&self) -> u64 {
        self.cycles
    }

    /// Eksekusi `n` langkah; berhenti lebih awal bila trap ECALL/EBREAK
    /// diterima dan PC tidak berubah. Return jumlah langkah aktual.
    pub fn run_steps(&mut self, n: u64, mem: &mut dyn MemoryPort) -> Result<u64, CpuFault> {
        let mut done = 0;
        for _ in 0..n {
            let before = self.mcause;
            self.step(mem)?;
            done += 1;
            if self.mcause != before {
                break;
            }
        }
        Ok(done)
    }
}

impl Default for Rv64Cpu {
    fn default() -> Self {
        Self::new()
    }
}
