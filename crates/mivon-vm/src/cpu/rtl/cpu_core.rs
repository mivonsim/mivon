//! CpuCore impl (reset, step, pc, set_pc, raise_interrupt, read_reg, isa,
//! halt_status, snapshot, restore) untuk RtlLinkedCpu.

use super::super::{CpuCore, CpuFault, CpuStep, Isa};
use super::{RtlLinkedCpu, CAUSE_ECALL_M, MAX_CYCLES_PER_STEP};
use crate::mem::MemoryPort;

impl CpuCore for RtlLinkedCpu {
    fn reset(&mut self) {
        self.engine_recreate_engine();
        self.engine_drive_reset();
    }

    fn step(&mut self, mem: &mut dyn MemoryPort) -> Result<CpuStep, CpuFault> {
        let start = self.cycle;
        for _ in 0..MAX_CYCLES_PER_STEP {
            let fetch_done = self.engine_tick(Some(mem))?;
            // Direct RTL Device: byte UART RTL → console host.
            self.engine_capture_console();
            // UART RX handshake: drop rx_wr 1 posedge setelah latch (edge
            // berikutnya terdeteksi UART), lalu deliver byte berikutnya saat
            // UART kosong (rx_pending = 0, read-clear oleh CPU).
            if self.rx_wr_high {
                if let Some(wr) = self.ports.uart_rx_wr {
                    self.engine_poke(wr, 0);
                }
                self.rx_wr_high = false;
            }
            if !self.pending_rx.is_empty() && self.engine_uart_rx_idle() {
                self.engine_deliver_rx_byte();
            }
            // Trap (ebreak/ecall/ilegal) — CPU berhenti.
            if self.engine_bit(self.ports.trap) {
                return Ok(CpuStep::Trap {
                    cause: CAUSE_ECALL_M,
                    tval: self.last_pc,
                });
            }
            if fetch_done {
                return Ok(CpuStep::InstructionExecuted {
                    cycles: self.cycle - start,
                });
            }
            // Transaksi MMIO: RTL decoder yang ack — selesai saat mem_valid
            // turun (host tidak men-drive ready).
            if self.served && self.served_mmio && !self.engine_bit(self.ports.mem_valid) {
                let was_fetch = self.served_instr;
                let addr = self.served_addr;
                self.served = false;
                self.served_mmio = false;
                if was_fetch {
                    self.last_pc = addr;
                    return Ok(CpuStep::InstructionExecuted {
                        cycles: self.cycle - start,
                    });
                }
            }
        }
        Err(CpuFault {
            pc: self.pc(),
            reason: "RTL CPU tidak progress (max cycle per step)".into(),
        })
    }

    fn pc(&self) -> u64 {
        // Probe PC internal RTL bila tersedia (picorv32 `u_cpu.reg_pc`) —
        // akurat saat trap: picorv32 mem-prefetch 1 instruksi melewati ebreak
        // sehingga alamat fetch terakhir host = ebreak + 4.
        if let Some(id) = self.ports.reg_pc {
            return self.dbg.engine.state.read_signal(id).to_u64();
        }
        self.last_pc
    }

    fn set_pc(&mut self, _addr: u64) {
        // PC dikontrol RTL (PROGADDR_RESET / PROGADDR_IRQ) — tidak bisa
        // di-set dari host pada CPU RTL.
    }

    fn raise_interrupt(&mut self, _irq: u32, _level: bool) {
        // R4: wire ke port `irq` RTL. Belum diimplementasikan.
    }

    fn read_reg(&self, _idx: usize) -> u64 {
        // Register file internal RTL; tanpa RVFI port tidak bisa dibaca.
        0
    }

    fn reg_write(&mut self, _idx: usize, _val: u64) {
        // Register file internal RTL; tanpa RVFI port tidak bisa ditulis.
    }

    fn isa(&self) -> Isa {
        Isa::RiscV32
    }

    /// Byte yang ditulis CPU RTL ke Direct RTL Device (UART console).
    fn console_output(&self) -> &[u8] {
        &self.console_out
    }

    fn snapshot(&self) -> Result<Vec<u8>, String> {
        self.engine_snapshot()
    }

    fn restore(&mut self, blob: &[u8]) -> Result<(), String> {
        self.engine_restore(blob)
    }
}
