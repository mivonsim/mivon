//! CSR read/write, trap, mret, pending_interrupt untuk Rv64Cpu.
//!
//! `trap`, `pending_interrupt` didefinisikan di execute.rs; `mret` di sini.

use super::{Rv64Cpu, MSTATUS_MIE, MSTATUS_MPIE, MSTATUS_MPP};

impl Rv64Cpu {
    /// mret: pc = mepc, MIE = MPIE, MPIE = 1, MPP = 0. Mirror riscv32.
    pub(crate) fn mret(&mut self) {
        self.pc = self.mepc;
        let mpie = (self.mstatus & MSTATUS_MPIE) != 0;
        self.mstatus = (self.mstatus & !MSTATUS_MPP) | (mpie as u64) * MSTATUS_MIE;
        self.mstatus |= MSTATUS_MPIE; // MPIE = 1 setelah mret
        self.mstatus &= !MSTATUS_MPP; // MPP = 0
    }
}
