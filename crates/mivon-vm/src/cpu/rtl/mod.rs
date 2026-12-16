//! RTL-linked CPU — EMULATOR.md §7.2 mode 3.
//!
//! CPU berasal dari **RTL user** (.sv/.v), bukan model software Rust. Mesin
//! (register file, ALU, control) dijalankan oleh mivon RTL engine (Tier A);
//! sisi Rust hanya menyediakan memori (`MemoryPort`) + orkestrasi bus.
//!
//! Submodul (1 file = 1 tanggung jawab):
//! - compile — compile_cpu_rtl, resolve_ports (elaborasi .sv/.v → IrDesign)
//! - engine  — recreate_engine, drive_reset, poke, schedule_write, bit/val,
//!             step_once, tick, serve, capture_console
//! - uart    — push_uart_input, deliver_rx_byte, uart_rx_idle
//! - snapshot — snapshot/restore state engine RTL + state bus/host
//! - cpu_core — CpuCore impl, read_signal/signal_names/signal_width/debug_tick

use mivon_ir::{IrDesign, LogicVec, SignalId};
use mivon_simulator::debugger::Debugger;
use mivon_simulator::simulator::{SimulationEngine, SimulationLimit};

use super::{CpuCore, CpuFault, CpuStep, Isa};
use crate::mem::MemoryPort;

/// Versi blob snapshot Direct RTL CPU (`CpuCore::snapshot`) — bump bila
/// layout field berubah.
const RTL_SNAPSHOT_VER: u8 = 1;

/// Batas cycle RTL per `step()` (guard: CPU macet / reset tidak selesai).
const MAX_CYCLES_PER_STEP: u64 = 10_000;
/// Trap cause untuk ecall (mode machine) — sama dengan interpreter.
const CAUSE_ECALL_M: u64 = 11;

/// Id sinyal port bus CPU RTL (di-resolve dari module top flattened).
#[derive(Debug, Clone)]
pub struct CpuPorts {
    clk: SignalId,
    resetn: SignalId,
    mem_valid: SignalId,
    mem_instr: SignalId,
    mem_addr: SignalId,
    mem_wdata: SignalId,
    mem_wstrb: SignalId,
    mem_ready: SignalId,
    mem_rdata: SignalId,
    trap: SignalId,
    /// Direct RTL Device: decode MMIO di RTL (opsional — None = RAM-only).
    mmio_sel: Option<SignalId>,
    /// Console UART RTL (opsional): tx_done pulse + byte untuk host.
    uart_tx_done: Option<SignalId>,
    uart_tx_byte: Option<SignalId>,
    /// UART RX (input host → device RTL, opsional): strobe + byte input.
    uart_rx_wr: Option<SignalId>,
    uart_rx_din: Option<SignalId>,
    uart_rx_pending: Option<SignalId>,
    /// Probe PC internal CPU (opsional, picorv32-specific `u_cpu.reg_pc`).
    /// Dipakai `pc()` — lebih akurat daripada alamat fetch terakhir host,
    /// karena picorv32 mem-prefetch 1 instruksi melewati ebreak/trap.
    reg_pc: Option<SignalId>,
}

pub mod compile;
pub mod engine;
pub mod snapshot;
pub mod uart;
pub mod cpu_core;

use compile::{compile_cpu_rtl, resolve_ports};

/// CPU RTL-linked: eksekusi instruksi terjadi di RTL (`.sv`/`.v`), bukan .rs.
pub struct RtlLinkedCpu {
    /// Design RTL CPU (wrapper + file CPU) hasil elaborasi.
    design: IrDesign,
    /// Engine RTL dengan mode step (1 time unit per `step_cycle`).
    dbg: Debugger,
    ports: CpuPorts,
    /// Total time unit RTL yang sudah dikonsumsi.
    cycle: u64,
    /// PC instruksi terakhir yang selesai di-fetch (fetch terakhir).
    last_pc: u64,
    /// Transaksi bus yang sedang dilayani (menunggu posedge berikutnya).
    served: bool,
    served_instr: bool,
    served_addr: u64,
    /// Transaksi yang dilayani adalah MMIO (decoder RTL yang ack — host
    /// tidak men-drive mem_ready; penyelesaian dideteksi dari mem_valid turun).
    served_mmio: bool,
    /// Byte yang ditulis CPU ke Direct RTL Device (UART console) selama run.
    pub console_out: Vec<u8>,
    /// Input host → device RTL (UART RX): byte di-deliver ke `rx_wr`/`rx_din`
    /// saat `rx_pending` UART kosong (satu byte per read-clear).
    pending_rx: std::collections::VecDeque<u8>,
    /// rx_wr sedang tinggi (tunggu 1 posedge agar edge-detect UART latch,
    /// lalu drop ke 0 agar byte berikutnya bisa membuat edge baru).
    rx_wr_high: bool,
}

impl Default for RtlLinkedCpu {
    fn default() -> Self {
        // Hanya untuk test-token; `from_files` adalah konstruktor utama.
        let mut cpu = Self {
            design: mivon_ir::IrDesign::default(),
            dbg: Debugger {
                engine: SimulationEngine::new_with_limit(
                    mivon_ir::IrDesign::default(),
                    SimulationLimit::Unlimited,
                ),
            },
            ports: CpuPorts {
                clk: 0,
                resetn: 0,
                mem_valid: 0,
                mem_instr: 0,
                mem_addr: 0,
                mem_wdata: 0,
                mem_wstrb: 0,
                mem_ready: 0,
                mem_rdata: 0,
                trap: 0,
                mmio_sel: None,
                uart_tx_done: None,
                uart_tx_byte: None,
                uart_rx_wr: None,
                uart_rx_din: None,
                uart_rx_pending: None,
                reg_pc: None,
            },
            cycle: 0,
            last_pc: 0,
            served: false,
            served_instr: false,
            served_addr: 0,
            served_mmio: false,
            console_out: Vec::new(),
            pending_rx: std::collections::VecDeque::new(),
            rx_wr_high: false,
        };
        cpu.engine_recreate_engine();
        cpu
    }
}

impl RtlLinkedCpu {
    /// Kompilasi file RTL CPU + resolve port bus. Belum reset — panggil
    /// `reset()` sebelum `step()`.
    pub fn from_files(files: &[String], top: &str) -> Result<Self, String> {
        let design = compile_cpu_rtl(files, top)?;
        let ports = resolve_ports(&design)?;
        let mut cpu = Self {
            design,
            dbg: Debugger {
                engine: SimulationEngine::new_with_limit(
                    // placeholder — diganti di reset()
                    mivon_ir::IrDesign::default(),
                    SimulationLimit::Unlimited,
                ),
            },
            ports,
            cycle: 0,
            last_pc: 0,
            served: false,
            served_instr: false,
            served_addr: 0,
            served_mmio: false,
            console_out: Vec::new(),
            pending_rx: std::collections::VecDeque::new(),
            rx_wr_high: false,
        };
        cpu.engine_recreate_engine();
        Ok(cpu)
    }

    /// Baca sinyal internal CPU RTL (debug/probe). Nama hierarkis (`u_cpu.reg_pc`).
    pub fn read_signal(&self, name: &str) -> Option<u64> {
        let id = self
            .design
            .top
            .signals
            .iter()
            .position(|s| s.name.as_str() == name)?;
        Some(self.dbg.engine.state.read_signal(id).to_u64())
    }

    /// Nama semua sinyal top design (debug/probe flatten naming).
    pub fn signal_names(&self) -> Vec<String> {
        self.design
            .top
            .signals
            .iter()
            .map(|s| s.name.as_str().to_string())
            .collect()
    }

    /// Lebar sinyal top design (debug/probe).
    pub fn signal_width(&self, name: &str) -> Option<usize> {
        let id = self
            .design
            .top
            .signals
            .iter()
            .position(|s| s.name.as_str() == name)?;
        Some(self.design.top.signals[id].width)
    }

    /// Satu tick clock (high+low) DENGAN layanan bus — untuk probing manual
    /// per cycle. Tidak menunggu fetch selesai (beda dari `step()`).
    pub fn debug_tick(&mut self, mem: &mut dyn MemoryPort) -> Result<(), CpuFault> {
        self.engine_tick(Some(mem)).map(|_| ())
    }

    /// Baca PC (probe internal RTL bila tersedia, else last_pc).
    pub(crate) fn pc(&self) -> u64 {
        // Probe PC internal RTL bila tersedia (picorv32 `u_cpu.reg_pc`) —
        // akurat saat trap: picorv32 mem-prefetch 1 instruksi melewati ebreak
        // sehingga alamat fetch terakhir host = ebreak + 4.
        if let Some(id) = self.ports.reg_pc {
            return self.dbg.engine.state.read_signal(id).to_u64();
        }
        self.last_pc
    }
}
