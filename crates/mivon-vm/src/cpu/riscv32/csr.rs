//! CSR read/write, trap, mret, pending_interrupt untuk Rv32Cpu.

use super::{Rv32Cpu, IRQ_MEI, IRQ_MSI, IRQ_MTI, MSTATUS_MIE, MSTATUS_MPIE, MSTATUS_MPP};

impl Rv32Cpu {
    pub(crate) fn trap(&mut self, cause: u64, tval: u64, inst_pc: u64) {
        self.mepc = inst_pc;
        self.mcause = cause;
        self.mtval = tval;
        self.mie = 0;
        self.mstatus = (self.mstatus & !MSTATUS_MIE) | ((self.mstatus & MSTATUS_MIE) << 4);
        self.mstatus |= MSTATUS_MPP;
        self.mstatus &= !MSTATUS_MIE;
        self.pc = self.mtvec & !1;
    }

    pub(crate) fn mret(&mut self) {
        self.pc = self.mepc & !1;
        self.mstatus &= !MSTATUS_MPP;
        self.mstatus = (self.mstatus & !MSTATUS_MIE) | ((self.mstatus & MSTATUS_MPIE) >> 4);
        self.mstatus &= !MSTATUS_MPIE;
    }

    pub(crate) fn pending_interrupt(&self) -> Option<u32> {
        let pending = self.mip & self.mie;
        if pending & (1 << IRQ_MSI) != 0 {
            Some(IRQ_MSI)
        } else if pending & (1 << IRQ_MTI) != 0 {
            Some(IRQ_MTI)
        } else if pending & (1 << IRQ_MEI) != 0 {
            Some(IRQ_MEI)
        } else {
            None
        }
    }

    pub(crate) fn csr_read(&self, addr: u64) -> Option<u64> {
        match addr {
            0x300 => Some(self.mstatus as u64), // mstatus
            0x304 => Some(self.mie as u64),     // mie
            0x305 => Some(self.mtvec),          // mtvec
            0x340 => Some(self.mscratch),       // mscratch
            0x341 => Some(self.mepc),           // mepc
            0x342 => Some(self.mcause),         // mcause
            0x343 => Some(self.mtval),          // mtval
            0x344 => Some(self.mip as u64),     // mip
            _ => None,
        }
    }

    pub(crate) fn csr_write(&mut self, addr: u64, val: u64) -> bool {
        match addr {
            0x300 => {
                self.mstatus = val as u32;
                true
            } // mstatus
            0x304 => {
                self.mie = val as u32;
                true
            } // mie
            0x305 => {
                self.mtvec = val;
                true
            } // mtvec
            0x340 => {
                self.mscratch = val;
                true
            } // mscratch
            0x341 => {
                self.mepc = val;
                true
            } // mepc
            0x342 => {
                self.mcause = val;
                true
            } // mcause
            0x343 => {
                self.mtval = val;
                true
            } // mtval
            0x344 => {
                self.mip = val as u32;
                true
            } // mip
            _ => false,
        }
    }

    pub(crate) fn write_rd(&mut self, rd: u8, val: u64) {
        if rd != 0 {
            self.regs[rd as usize] = val;
        }
    }
}
