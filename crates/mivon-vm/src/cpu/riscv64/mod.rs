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

// ── mstatus bits (M-mode) ──
pub(crate) const MSTATUS_MIE: u64 = 0x8;
pub(crate) const MSTATUS_MPIE: u64 = 0x80;
pub(crate) const MSTATUS_MPP: u64 = 0x1800;

// ── sstatus bits (S-mode) ──
pub(crate) const SSTATUS_SIE: u64 = 0x2;
pub(crate) const SSTATUS_SPIE: u64 = 0x20;
pub(crate) const SSTATUS_SPP: u64 = 0x100;

// ── CSR address ──
pub(crate) const CSR_MSTATUS: u64 = 0x300;
pub(crate) const CSR_MIE: u64 = 0x304;
pub(crate) const CSR_MTVEC: u64 = 0x305;
pub(crate) const CSR_MSCRATCH: u64 = 0x340;
pub(crate) const CSR_MEPC: u64 = 0x341;
pub(crate) const CSR_MCAUSE: u64 = 0x342;
pub(crate) const CSR_MTVAL: u64 = 0x343;
pub(crate) const CSR_MIP: u64 = 0x344;

// ── S-mode CSR address ──
pub(crate) const CSR_SSTATUS: u64 = 0x100;
pub(crate) const CSR_SEDELEG: u64 = 0x102;
pub(crate) const CSR_SIE: u64 = 0x104;
pub(crate) const CSR_STVEC: u64 = 0x105;
pub(crate) const CSR_SSCRATCH: u64 = 0x140;
pub(crate) const CSR_SEPC: u64 = 0x141;
pub(crate) const CSR_SCAUSE: u64 = 0x142;
pub(crate) const CSR_STVAL: u64 = 0x143;
pub(crate) const CSR_SIP: u64 = 0x144;
pub(crate) const CSR_SATP: u64 = 0x180;

// ── Trap cause (exception) ──
pub(crate) const CAUSE_INST_ACCESS_FAULT: u64 = 1;
pub(crate) const CAUSE_ILLEGAL_INSTRUCTION: u64 = 2;
pub(crate) const CAUSE_BREAKPOINT: u64 = 3;
pub(crate) const CAUSE_LOAD_ACCESS_FAULT: u64 = 5;
pub(crate) const CAUSE_STORE_ACCESS_FAULT: u64 = 7;
pub(crate) const CAUSE_ECALL_U: u64 = 8;
pub(crate) const CAUSE_ECALL_S: u64 = 9;
pub(crate) const CAUSE_ECALL_M: u64 = 11;
pub(crate) const CAUSE_INST_PAGE_FAULT: u64 = 12;
pub(crate) const CAUSE_LOAD_PAGE_FAULT: u64 = 13;
pub(crate) const CAUSE_STORE_PAGE_FAULT: u64 = 15;

// ── Interrupt pending (mip/mie) ──
pub(crate) const IRQ_MSI: u32 = 3;
pub(crate) const IRQ_MTI: u32 = 7;
pub(crate) const IRQ_MEI: u32 = 11;

// ── Privilege mode ──
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Priv {
    U = 0,
    S = 1,
    M = 3,
}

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
    // S-mode CSR
    sstatus: u64,
    stvec: u64,
    sepc: u64,
    scause: u64,
    stval: u64,
    sscratch: u64,
    sie: u64,
    sip: u64,
    sedeleg: u64,      // S-mode exception delegation
    satp: u64,
    // Privilege mode (M default saat reset).
    priv_mode: Priv,
    /// Garis interrupt level-sensitive dari `raise_interrupt` (16 line).
    irq_level: [bool; 16],
    /// mtime (CLINT machine timer, low 32-bit di 0xBFF8, high di 0xBFFC).
    mtime: u64,
    /// mtimecmp (CLINT timer compare).
    mtimecmp: u64,
    /// Jumlah instruksi/step dieksekusi.
    cycles: u64,
    /// Kondisi berhenti guest (`ebreak` → trap internal, PC=p mtvec).
    halt: Option<(u64, u64)>,
    /// Entry point kernel untuk UEFI ExitBootServices.
    pub(crate) kernel_entry_point: u64,
    /// Tandai bahwa ExitBootServices telah dipanggil.
    pub(crate) uefi_exit_boot_services_called: bool,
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
            sstatus: 0,
            stvec: 0,
            sepc: 0,
            scause: 0,
            stval: 0,
            sscratch: 0,
            sie: 0,
            sip: 0,
            sedeleg: 0,
            satp: 0,
            priv_mode: Priv::M,
            irq_level: [false; 16],
            mtime: 0,
            mtimecmp: u64::MAX,
            cycles: 0,
            halt: None,
            kernel_entry_point: 0,
            uefi_exit_boot_services_called: false,
        };
        cpu.reset();
        cpu
    }

    /// Set privilege mode (0=U, 1=S, 3=M). Dipakai oleh dispatcher/OpenSBI stub.
    pub fn set_priv_mode(&mut self, mode: u64) {
        self.priv_mode = match mode {
            0 => Priv::U,
            1 => Priv::S,
            3 => Priv::M,
            _ => Priv::M,
        };
    }

    /// Set kernel entry point untuk UEFI ExitBootServices.
    pub fn set_kernel_entry_point(&mut self, entry: u64) {
        self.kernel_entry_point = entry;
    }

    /// Baca kernel entry point (dipakai oleh UEFI ExitBootServices handler).
    pub fn kernel_entry_point(&self) -> u64 {
        self.kernel_entry_point
    }

    /// Set PC (program counter) untuk UEFI ExitBootServices handler.
    pub fn set_pc_direct(&mut self, pc: u64) {
        self.pc = pc;
    }

    /// Baca register x0-x31 (dipakai oleh UEFI handler).
    pub fn reg_read(&self, idx: usize) -> u64 {
        if idx == 0 {
            0
        } else {
            self.regs[idx]
        }
    }

    /// Tulis register x0-x31 (dipakai oleh UEFI handler).
    pub fn reg_write(&mut self, idx: usize, val: u64) {
        if idx != 0 {
            self.regs[idx] = val;
        }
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
            // S-mode CSR
            CSR_SSTATUS => Some(self.sstatus),
            CSR_SEDELEG => Some(self.sedeleg),
            CSR_SIE => Some(self.sie),
            CSR_STVEC => Some(self.stvec),
            CSR_SSCRATCH => Some(self.sscratch),
            CSR_SEPC => Some(self.sepc),
            CSR_SCAUSE => Some(self.scause),
            CSR_STVAL => Some(self.stval),
            CSR_SIP => Some(self.sip),
            CSR_SATP => Some(self.satp),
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
