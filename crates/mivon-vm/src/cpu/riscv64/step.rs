//! CpuCore impl (reset, step, pc, set_pc, raise_interrupt, read_reg, isa,
//! halt_status) untuk Rv64Cpu.

use crate::cpu::{CpuCore, CpuFault, CpuStep, Isa};
use crate::mem::MemoryPort;

use super::decode::{decode, Decoded};
use super::execute::{
    ExecErr, SBI_CLEAR_IPI, SBI_CONSOLE_GETCHAR, SBI_CONSOLE_PUTCHAR, SBI_REMOTE_FENCE_I,
    SBI_REMOTE_SFENCE_VMA, SBI_REMOTE_SFENCE_VMA_ASID, SBI_SEND_IPI, SBI_SET_TIMER, SBI_SHUTDOWN,
};
use super::{
    Priv, Rv64Cpu, CAUSE_BREAKPOINT, CAUSE_ECALL_M, CAUSE_ECALL_S, CAUSE_ECALL_U,
    CAUSE_ILLEGAL_INSTRUCTION, IRQ_MTI, MSTATUS_MIE, SSTATUS_SIE,
};
use crate::uefi::{handle_uefi_ecall, UEFI_ALLOCATE_PAGES};

impl CpuCore for Rv64Cpu {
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
        self.sstatus = 0;
        self.stvec = 0;
        self.sepc = 0;
        self.scause = 0;
        self.stval = 0;
        self.sscratch = 0;
        self.sie = 0;
        self.sip = 0;
        self.sedeleg = 0;
        self.satp = 0;
        self.priv_mode = Priv::M;
        self.irq_level = [false; 16];
        self.mtime = 0;
        self.mtimecmp = u64::MAX;
        self.cycles = 0;
        self.halt = None;
        self.kernel_entry_point = 0;
        self.uefi_exit_boot_services_called = false;
    }

    fn step(&mut self, mem: &mut dyn MemoryPort) -> Result<CpuStep, CpuFault> {
        self.cycles += 1;

        // Debug output for first 50 instructions and every 100k after
        if self.cycles <= 50 || self.cycles % 100000 == 0 {
            let raw = mem.read(self.pc, 4).unwrap_or(0);
            eprintln!("DEBUG step: cycles={} pc=0x{:x} raw=0x{:08x} mstatus=0x{:x} priv={:?} regs[10]=0x{:x} regs[11]=0x{:x} regs[17]=0x{:x}",
                self.cycles, self.pc, raw, self.mstatus, self.priv_mode,
                self.reg_read(10), self.reg_read(11), self.reg_read(17));
        }

        // ── CLINT timer check ──
        self.check_clint_timer();

        // ── Interrupt check (sebelum fetch) ──
        // Cek delegasi timer ke S-mode via sedeleg (bit 7 = MTI).
        let mti_delegated = self.sedeleg & (1 << IRQ_MTI) != 0;
        if let Some((cause, is_s)) = self.pending_interrupt() {
            // Timer interrupt delegated ke S-mode?
            if cause == (0x8000_0000 | IRQ_MTI as u64) && mti_delegated {
                if self.sstatus & SSTATUS_SIE != 0 && self.priv_mode != Priv::M {
                    self.trap_s(cause, 0, self.pc);
                    return Ok(CpuStep::InstructionExecuted { cycles: 1 });
                }
            } else if is_s && self.sstatus & SSTATUS_SIE != 0 && self.priv_mode != Priv::M {
                self.trap_s(cause, 0, self.pc);
                return Ok(CpuStep::InstructionExecuted { cycles: 1 });
            } else if !is_s && self.mstatus & MSTATUS_MIE != 0 {
                self.trap(cause, 0, self.pc);
                return Ok(CpuStep::InstructionExecuted { cycles: 1 });
            }
        }

        let pc = self.pc;
        // ── Fetch dengan paging translate ──
        let pa = match Rv64Cpu::translate(self, pc, false, true, mem) {
            Ok(v) => v,
            Err(pf) => {
                return Err(CpuFault {
                    pc,
                    reason: format!(
                        "instruction page fault @0x{:x} cause={} tval=0x{:x}",
                        pf.va, pf.cause, pf.tval
                    ),
                });
            }
        };
        // ── Baca 2 byte pertama, cek apakah instruksi terkompresi (C extension) ──
        let raw16 = match mem.read(pa, 2) {
            Ok(v) => v as u16,
            Err(_) => {
                return Err(CpuFault {
                    pc,
                    reason: format!("instruction access fault @0x{pa:x}"),
                });
            }
        };
        let raw = if raw16 & 3 != 3 {
            // Instruksi terkompresi (C extension): 16-bit
            raw16 as u32
        } else {
            // Instruksi 32-bit: baca 2 byte lagi
            let raw_hi = match mem.read(pa + 2, 2) {
                Ok(v) => v as u32,
                Err(_) => {
                    return Err(CpuFault {
                        pc,
                        reason: format!("instruction access fault @0x{:x}", pa + 2),
                    });
                }
            };
            (raw_hi << 16) | raw16 as u32
        };

        match decode(raw) {
            Decoded::Illegal => self.trap(CAUSE_ILLEGAL_INSTRUCTION, raw as u64, pc),
            Decoded::Ecall => {
                // ECALL dari M/S/U mode → trap ke mode yang lebih tinggi (kecuali M).
                // S-mode ECALL dengan a7 = SBI function ID → handle via OpenSBI langsung.
                // S-mode ECALL dengan a7 = UEFI function ID → handle via UEFI langsung.
                match self.priv_mode {
                    Priv::U => self.trap_s(CAUSE_ECALL_U, 0, pc),
                    Priv::S => {
                        let a7 = self.regs[17];
                        if a7 >= UEFI_ALLOCATE_PAGES {
                            // UEFI ECALL call via trampoline
                            match handle_uefi_ecall(self, mem, a7) {
                                Ok(pc_advanced) => {
                                    if pc_advanced {
                                        self.pc = pc.wrapping_add(4);
                                    }
                                    // If pc_advanced is false, handle_uefi_ecall already set pc
                                }
                                Err(_) => self.trap_s(CAUSE_ECALL_S, 0, pc),
                            }
                        } else {
                            match a7 {
                                SBI_SET_TIMER
                                | SBI_CONSOLE_PUTCHAR
                                | SBI_CONSOLE_GETCHAR
                                | SBI_CLEAR_IPI
                                | SBI_SEND_IPI
                                | SBI_REMOTE_FENCE_I
                                | SBI_REMOTE_SFENCE_VMA
                                | SBI_REMOTE_SFENCE_VMA_ASID
                                | SBI_SHUTDOWN => {
                                    match self.sbi_ecall(
                                        self.regs[10],
                                        self.regs[11],
                                        self.regs[12],
                                        a7,
                                    ) {
                                        Ok(()) => self.pc = pc.wrapping_add(4),
                                        Err(ExecErr::SbiShutdown) => {
                                            self.halt = Some((0, pc));
                                            return Ok(CpuStep::InstructionExecuted { cycles: 1 });
                                        }
                                        Err(_) => self.trap_s(CAUSE_ECALL_S, 0, pc),
                                    }
                                }
                                _ => self.trap_s(CAUSE_ECALL_S, 0, pc),
                            }
                        }
                    }
                    Priv::M => self.trap(CAUSE_ECALL_M, 0, pc),
                }
            }
            Decoded::Ebreak => {
                // ebreak = berhenti (setara `trap` CPU RTL).
                self.trap(CAUSE_BREAKPOINT, 0, pc);
                self.halt = Some((CAUSE_BREAKPOINT, pc));
            }
            Decoded::Mret => {
                if self.priv_mode != Priv::M {
                    self.trap(CAUSE_ILLEGAL_INSTRUCTION, 0, pc);
                } else {
                    Rv64Cpu::mret(self);
                }
            }
            Decoded::Sret => {
                if self.priv_mode != Priv::M && self.priv_mode != Priv::S {
                    self.trap(CAUSE_ILLEGAL_INSTRUCTION, 0, pc);
                } else {
                    Rv64Cpu::sret(self);
                }
            }
            Decoded::Instr(instr) => match self.execute(pc, instr, mem) {
                Ok(()) => {
                    // PC only advances if execute() didn't change it (JAL/JALR set PC directly)
                    if self.pc == pc {
                        // C instructions are 2 bytes, others are 4 bytes
                        let is_c = raw16 & 3 != 3;
                        self.pc = pc.wrapping_add(if is_c { 2 } else { 4 });
                    }
                }
                Err(ExecErr::LoadFault(addr)) => {
                    return Err(CpuFault {
                        pc,
                        reason: format!("load access fault @0x{addr:x}"),
                    });
                }
                Err(ExecErr::StoreFault(addr)) => {
                    return Err(CpuFault {
                        pc,
                        reason: format!("store access fault @0x{addr:x}"),
                    });
                }
                Err(ExecErr::Illegal(raw)) => self.trap(CAUSE_ILLEGAL_INSTRUCTION, raw as u64, pc),
                Err(ExecErr::SbiShutdown) => {
                    self.halt = Some((0, pc));
                    return Ok(CpuStep::InstructionExecuted { cycles: 1 });
                }
            },
        }
        Ok(CpuStep::InstructionExecuted { cycles: 1 })
    }

    fn pc(&self) -> u64 {
        self.pc
    }

    fn set_pc(&mut self, addr: u64) {
        self.pc = addr & !3; // instruksi RISC-V selalu 4-byte aligned
    }

    fn raise_interrupt(&mut self, irq: u32, level: bool) {
        if irq >= 16 {
            return;
        }
        self.irq_level[irq as usize] = level;
        let mask = 1u64 << irq;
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
        Isa::RiscV64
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
