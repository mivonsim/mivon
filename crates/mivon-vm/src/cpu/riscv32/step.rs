//! CpuCore impl (reset, step, pc, set_pc, raise_interrupt, read_reg, isa,
//! halt_status) untuk Rv32Cpu.

use crate::cpu::{CpuCore, CpuFault, CpuStep, Isa};
use crate::mem::MemoryPort;

use super::{
    CAUSE_BREAKPOINT, CAUSE_ECALL_M, CAUSE_ILLEGAL_INSTRUCTION, CAUSE_INST_ACCESS_FAULT,
    CAUSE_LOAD_ACCESS_FAULT, CAUSE_STORE_ACCESS_FAULT, Rv32Cpu,
    IRQ_MEI, IRQ_MSI, IRQ_MTI, MSTATUS_MIE,
};
use super::decode::{decode, Decoded};
use super::execute::ExecErr;

impl CpuCore for Rv32Cpu {
    fn reset(&mut self) {
        self.regs = [0; 32];
        self.pc = 0;
        self.mstatus = 0;
        self.mtvec = 0;
        self.mepc = 0;
        self.mcause = 0;
        self.mtval = 0;
        self.mscratch = 0;
        self.mie = 0;
        self.mip = 0;
        self.irq_level = [false; 16];
        self.cycles = 0;
        self.halt = None;
    }

    fn step(&mut self, mem: &mut dyn MemoryPort) -> Result<CpuStep, CpuFault> {
        self.cycles += 1;

        // ── Interrupt check (sebelum fetch) ──
        if self.mstatus & MSTATUS_MIE != 0 {
            if let Some(irq) = self.pending_interrupt() {
                self.trap(0x8000_0000 | irq as u64, 0, self.pc);
                return Ok(CpuStep::InstructionExecuted { cycles: 1 });
            }
        }

        let pc = self.pc;
        let raw = match mem.read(pc, 4) {
            Ok(v) => v as u32,
            Err(_) => {
                // Instruksi access fault → trap internal.
                self.trap(CAUSE_INST_ACCESS_FAULT, pc, pc);
                return Ok(CpuStep::InstructionExecuted { cycles: 1 });
            }
        };

        match decode(raw) {
            Decoded::Illegal => self.trap(CAUSE_ILLEGAL_INSTRUCTION, raw as u64, pc),
            Decoded::Ecall => self.trap(CAUSE_ECALL_M, 0, pc),
            Decoded::Ebreak => {
                // ebreak = berhenti (setara `trap` CPU RTL: ebreak/ecall/
                // ilegal menghentikan mesin). Trap internal tetap diambil
                // (mcause/mepc/mtvec) — hanya ditandai utk `halt_status`.
                self.trap(CAUSE_BREAKPOINT, 0, pc);
                self.halt = Some((CAUSE_BREAKPOINT, pc));
            }
            Decoded::Mret => self.mret(),
            Decoded::Instr(instr) => match self.execute(pc, instr, mem) {
                Ok(()) => {}
                Err(ExecErr::LoadFault(addr)) => self.trap(CAUSE_LOAD_ACCESS_FAULT, addr, pc),
                Err(ExecErr::StoreFault(addr)) => self.trap(CAUSE_STORE_ACCESS_FAULT, addr, pc),
                Err(ExecErr::Illegal(raw)) => self.trap(CAUSE_ILLEGAL_INSTRUCTION, raw as u64, pc),
            },
        }
        Ok(CpuStep::InstructionExecuted { cycles: 1 })
    }

    fn pc(&self) -> u64 {
        self.pc
    }

    fn set_pc(&mut self, addr: u64) {
        self.pc = addr & !1;
    }

    fn raise_interrupt(&mut self, irq: u32, level: bool) {
        if irq >= 16 {
            return;
        }
        self.irq_level[irq as usize] = level;
        let mask = 1u32 << irq;
        if level {
            self.mip |= mask;
        } else {
            self.mip &= !mask;
        }
    }

    fn read_reg(&self, idx: usize) -> u64 {
        if idx == 0 {
            0
        } else {
            self.regs[idx]
        }
    }

    fn reg_write(&mut self, idx: usize, val: u64) {
        if idx != 0 {
            self.regs[idx] = val;
        }
    }

    fn isa(&self) -> Isa {
        Isa::RiscV32
    }

    fn halt_status(&self) -> Option<(u64, u64)> {
        self.halt
    }

    fn snapshot(&self) -> Result<Vec<u8>, String> {
        self.snapshot()
    }

    fn restore(&mut self, blob: &[u8]) -> Result<(), String> {
        self.restore(blob)
    }
}
