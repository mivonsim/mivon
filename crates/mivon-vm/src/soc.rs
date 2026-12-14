//! SoC Integrator — mengintegrasikan RTL CPU (sumber kebenaran) dengan bus,
//! memori, dan peripheral devices untuk Full-System Virtualization.
//!
//! Filosofi 00-overview.md: RTL adalah sumber kebenaran hardware. SoC
//! Integrator tidak memaksa perubahan pada desain RTL user — RTL CPU
//! dieksekusi asli melalui SimulationEngine, bus dan device adalah model
//! pendamping yang sesuai protokol picorv32-style.
//!
//! Topologi SoC:
//! ```text
//!     RTL CPU (picorv32-style)
//!       │ mem_valid/mem_addr/mem_wdata/mem_wstrb
//!       ▼
//!   ┌─────────────────┐
//!   │   SoC Integrator│──► RAM (0x8000_0000)
//!   │   (Bus Arbiter) │──► CLINT (0x0200_0000)
//!   │   + Devices     │──► PLIC (0x0C00_0000)
//!   │                 │──► UART  (0x1000_0000)
//!   │                 │──► Block (0x1001_0000)
//!   └─────────────────┘
//! ```

use std::collections::HashMap;

use crate::bus::{BusTransaction, BusTransactionKind, SystemBus};
use crate::clint::Clint;
use crate::plic::Plic;
use crate::serial::Serial16550;
use crate::block::BlockDevice;
use crate::mem::{MemoryMap, MemoryPort, RamRegion, RegionKind};
use crate::cpu::CpuCore;

use mivon_core::intern::Symbol;
use mivon_simulator::simulator::{
    DebugMode, EventKind, EventRegion, RegionEvent, SimulationEngine,
};
use mivon_simulator::simulator::checkpoint::SimCheckpoint;
use mivon_simulator::debugger::Debugger as MivonDebugger;

/// SoC — seluruh komponen hardware virtual dalam satu instance.
pub struct Soc {
    /// Bus sistem (mem-routing + transaction log).
    bus: SystemBus,
    /// CLINT (timer interrupt).
    clint: Clint,
    /// PLIC (platform level interrupt controller).
    plic: Plic,
    /// UART 16550 (console).
    uart: Serial16550,
    /// Block device (disk image).
    block: BlockDevice,
    /// Engine RTL (eksekusi CPU asli).
    engine: Option<SimulationEngine>,
    /// Debugger (step, breakpoint, watchpoint).
    debugger: Option<MivonDebugger>,
    /// Clock cycle saat ini.
    cycle: u64,
    /// Apakah SoC telah di-boot (RAM diisi, device siap).
    initialized: bool,
}

impl Soc {
    /// Buat SoC baru dengan RAM berukuran `ram_size` byte mulai dari `ram_base`.
    pub fn new(ram_base: u64, ram_size: u64) -> Result<Self, String> {
        let mut bus = SystemBus::new(ram_base, ram_size)?;

        // CLINT di 0x0200_0000 (ukuran 0x10000).
        let clint = Clint::new(0x0200_0000, 8);
        bus.add_region("clint", 0x0200_0000, 0x10000, RegionKind::Mmio)?;

        // PLIC di 0x0C00_0000 (ukuran 0x1000000).
        let plic = Plic::new(0x0C00_0000, 0x1000_0000, 1024, 8);
        bus.add_region("plic", 0x0C00_0000, 0x1000_0000, RegionKind::Mmio)?;

        // UART 16550 di 0x1000_0000 (ukuran 0x1000).
        let uart = Serial16550::new();
        bus.add_region("uart", 0x1000_0000, 0x1000, RegionKind::Mmio)?;

        // Block device di 0x1001_0000 (ukuran 0x1000).
        let block = BlockDevice::new(0x1001_0000, 0x1000_0000);
        bus.add_region("block", 0x1001_0000, 0x1000, RegionKind::Mmio)?;

        Ok(Self {
            bus,
            clint,
            plic,
            uart,
            block,
            engine: None,
            debugger: None,
            cycle: 0,
            initialized: false,
        })
    }

    /// Muat ELF ke RAM SoC.
    pub fn load_elf(&mut self, elf_path: &str) -> Result<u64, String> {
        use crate::elf::{load_elf, parse_elf};
        let bytes = std::fs::read(elf_path)
            .map_err(|e| format!("cannot read '{}': {}", elf_path, e))?;
        let (_hdr, _) = parse_elf(&bytes)
            .map_err(|e| format!("ELF '{}': {}", elf_path, e))?;
        let mem = self.bus.mem_mut();
        let entry = load_elf(&bytes, mem)
            .map_err(|e| format!("ELF load '{}': {}", elf_path, e))?;
        Ok(entry)
    }

    /// Muat ISO x86 boot image ke RAM SoC.
    pub fn load_iso(&mut self, iso_path: &str) -> Result<(), String> {
        use crate::iso::{parse_eltorito, read_boot_image};
        let mut file = std::fs::File::open(iso_path)
            .map_err(|e| format!("cannot open '{}': {}", iso_path, e))?;
        let eltorito = parse_eltorito(&mut file)
            .map_err(|e| format!("ISO '{}': {}", iso_path, e))?;
        if eltorito.entry.media_type != 0 {
            return Err(format!(
                "ISO media type {} bukan no-emulation (0)",
                eltorito.entry.media_type
            ));
        }
        let bytes = read_boot_image(&mut file, &eltorito.entry, 0x10000)
            .map_err(|e| format!("ISO read '{}': {}", iso_path, e))?;
        let mem = self.bus.mem_mut();
        // Muat ke 0x7C00 (BIOS boot convention).
        for (i, b) in bytes.iter().enumerate() {
            mem.write(0x7C00 + i as u64, 1, *b as u64)
                .map_err(|e| format!("ISO load write: {}", e))?;
        }
        Ok(())
    }

    /// Inisialisasi SoC (siap untuk run).
    pub fn init(&mut self) -> Result<(), String> {
        self.initialized = true;
        Ok(())
    }

    /// Jalankan satu step SoC (satu instruksi CPU + device poling).
    pub fn step(&mut self) -> Result<(), String> {
        if !self.initialized {
            return Err("SoC belum di-init".into());
        }

        // Jalankan engine RTL (menjalankan seluruh simulasi hingga selesai
        // atau trap).
        if let Some(ref mut engine) = self.engine {
            engine.run().map_err(|e| format!("engine run: {}", e))?;
            self.cycle = engine.state.time;
        }

        // Poling device (UART TX, block, CLINT, PLIC).
        self.poll_devices()?;

        Ok(())
    }

    /// Poling semua device (cek interrupt, update status).
    fn poll_devices(&mut self) -> Result<(), String> {
        // UART: cek tx_done, kirim ke stdout jika ada.
        // CLINT: advance mtime per step.
        self.clint.advance_mtime(1);

        // PLIC: cek interrupt pending dari device.
        // UART IRQ → PLIC source 1.
        if self.uart.irq_pending() {
            self.plic.set_pending(1, true)?;
        }

        // CLINT timer interrupt → PLIC source 7 (timer).
        if self.clint.timer_pending(0) {
            self.plic.set_pending(7, true)?;
        }

        Ok(())
    }

    /// Jalankan SoC hingga trap / max_steps.
    pub fn run(&mut self, max_steps: u64) -> Result<SocOutcome, String> {
        if !self.initialized {
            return Err("SoC belum di-init".into());
        }

        let mut steps = 0u64;
        for _ in 0..max_steps {
            self.step()?;
            steps += 1;

            // Cek trap dari CPU (melalui engine).
            if let Some(ref engine) = self.engine {
                if engine.state.time >= max_steps {
                    break;
                }
            }
        }

        Ok(SocOutcome {
            steps,
            cycles: self.cycle,
            console: self.uart.console_output(),
        })
    }

    /// Dapatkan output console UART.
    pub fn console_output(&self) -> Vec<u8> {
        self.uart.console_output()
    }

    /// Simpan snapshot SoC.
    pub fn snapshot(&mut self) -> Result<Vec<u8>, String> {
        // TODO: implementasi snapshot lengkap SoC.
        Ok(Vec::new())
    }

    /// Restore snapshot SoC.
    pub fn restore(&mut self, _data: &[u8]) -> Result<(), String> {
        // TODO: implementasi restore lengkap SoC.
        Ok(())
    }

    /// Set engine RTL (dipanggil setelah CPU RTL di-elaborasi).
    pub fn set_engine(&mut self, engine: SimulationEngine) {
        self.engine = Some(engine);
    }

    /// Dapatkan referensi engine.
    pub fn engine(&self) -> Option<&SimulationEngine> {
        self.engine.as_ref()
    }

    /// Dapatkan referensi mutable engine.
    pub fn engine_mut(&mut self) -> Option<&mut SimulationEngine> {
        self.engine.as_mut()
    }
}

/// Hasil eksekusi SoC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocOutcome {
    /// Jumlah instruksi yang dieksekusi.
    pub steps: u64,
    /// Jumlah clock cycle.
    pub cycles: u64,
    /// Output console UART.
    pub console: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soc_create_and_init() {
        let soc = Soc::new(0x8000_0000, 0x1000_0000).unwrap();
        assert!(soc.engine.is_none());
        assert_eq!(soc.cycle, 0);
    }

    #[test]
    fn soc_load_elf_placeholder() {
        let mut soc = Soc::new(0x8000_0000, 0x1000_0000).unwrap();
        soc.init().unwrap();
        // load_elf tanpa file akan gagal (benar — tidak ada file test).
        let err = soc.load_elf("/tmp/nonexistent.elf").unwrap_err();
        assert!(err.contains("cannot read"));
    }
}
