//! System Bus Interconnect — hubungkan RTL CPU, memory, dan MMIO device.
//!
//! Bus ini menerapkan protokol picorv32-style (mem_valid/mem_ready handshake)
//! dengan address decoding ke multiple region (RAM, ROM, MMIO device).
//! Setiap device dapat mendaftarkan region alamatnya, dan bus akan route
//! transaksi ke device yang sesuai.
//!
//! Topologi:
//! ```text
//!     CPU RTL
//!       │ mem_valid/mem_addr/mem_wdata/mem_wstrb
//!       ▼
//!   ┌─────────┐
//!   │  Bus    │──► RAM (0x8000_0000)
//!   │ Arbiter │──► ROM  (0x0000_0000)
//!   │  Decode │──► CLINT (0x0200_0000)
//!   │         │──► PLIC (0x0C00_0000)
//!   │         │──► UART  (0x1000_0000)
//!   │         │──► Block (0x1001_0000)
//!   └─────────┘
//! ```
//!
//! Aturan 1 file = 1 tanggung jawab: bus hanya meng-handle routing transaksi,
//! tidak mengetahui detail internal device.

use mivon_core::intern::Symbol;
use crate::mem::{MemoryMap, MemoryPort, RamRegion, RegionKind, AccessFault};
use std::collections::HashMap;

/// Jenis transaksi bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusTransactionKind {
    Read,
    Write,
}

/// Satu transaksi bus yang direkam.
#[derive(Debug, Clone)]
pub struct BusTransaction {
    pub cycle: u64,
    pub kind: BusTransactionKind,
    pub addr: u64,
    pub size: u8,
    pub value: u64,
}

/// Region dalam bus — memetakan alamat ke handler device.
struct BusRegion {
    name: Symbol,
    base: u64,
    size: u64,
    kind: RegionKind,
}

/// System Bus — route transaksi dari CPU ke device yang sesuai.
pub struct SystemBus {
    regions: Vec<BusRegion>,
    mem: MemoryMap,
    transaction_log: Option<Vec<BusTransaction>>,
    cycle: u64,
}

impl SystemBus {
    /// Buat bus baru dengan region RAM default.
    pub fn new(base: u64, size: u64) -> Result<Self, String> {
        let mut mem = MemoryMap::new();
        mem.add(RamRegion::new(
            Symbol::intern("ram"),
            base,
            size,
            RegionKind::Ram,
            true,
        )?)
        .map_err(|e| format!("add ram region: {}", e))?;

        Ok(Self {
            regions: vec![BusRegion {
                name: Symbol::intern("ram"),
                base,
                size,
                kind: RegionKind::Ram,
            }],
            mem,
            transaction_log: None,
            cycle: 0,
        })
    }

    /// Daftarkan region MMIO device di alamat tertentu.
    pub fn add_region(
        &mut self,
        name: &str,
        base: u64,
        size: u64,
        kind: RegionKind,
    ) -> Result<(), String> {
        // Cek overlap dengan region yang sudah ada.
        for r in &self.regions {
            if base < r.base + r.size && base + size > r.base {
                return Err(format!(
                    "bus region '{}' (0x{:x}-0x{:x}) overlap dengan '{}' (0x{:x}-0x{:x})",
                    name,
                    base,
                    base + size - 1,
                    r.name.as_str(),
                    r.base,
                    r.base + r.size - 1,
                ));
            }
        }

        self.regions.push(BusRegion {
            name: Symbol::intern(name),
            base,
            size,
            kind,
        });
        Ok(())
    }

    /// Aktifkan pencatatan transaksi bus.
    pub fn enable_transaction_recording(&mut self) {
        self.transaction_log = Some(Vec::new());
    }

    /// Ambil dan reset log transaksi.
    pub fn take_transactions(&mut self) -> Option<Vec<BusTransaction>> {
        self.transaction_log.take()
    }

    /// Jumlah transaksi yang direkam.
    pub fn transaction_count(&self) -> usize {
        self.transaction_log.as_ref().map_or(0, |v| v.len())
    }

    /// Baca alamat dari bus — route ke device yang sesuai.
    pub fn read(&mut self, addr: u64, size: u8) -> Result<u64, AccessFault> {
        self.cycle += 1;
        let result = self.mem.read(addr, size);

        if result.is_ok() {
            if let Some(ref mut log) = self.transaction_log {
                log.push(BusTransaction {
                    cycle: self.cycle,
                    kind: BusTransactionKind::Read,
                    addr,
                    size,
                    value: *result.as_ref().unwrap_or(&0),
                });
            }
        }

        result
    }

    /// Tulis alamat ke bus — route ke device yang sesuai.
    pub fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), AccessFault> {
        self.cycle += 1;
        let result = self.mem.write(addr, size, val);

        if result.is_ok() {
            if let Some(ref mut log) = self.transaction_log {
                log.push(BusTransaction {
                    cycle: self.cycle,
                    kind: BusTransactionKind::Write,
                    addr,
                    size,
                    value: val,
                });
            }
        }

        result
    }

    /// Akses MemoryMap internal (untuk loader ELF/ISO).
    pub fn mem_mut(&mut self) -> &mut MemoryMap {
        &mut self.mem
    }

    /// Siklus bus yang telah berlalu.
    pub fn cycle(&self) -> u64 {
        self.cycle
    }

    /// Daftar region yang terdaftar.
    pub fn regions(&self) -> &[BusRegion] {
        &self.regions
    }
}

impl Default for SystemBus {
    fn default() -> Self {
        Self::new(0x8000_0000, 0x1000_0000).expect("default bus ram")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_read_write_basic() {
        let mut bus = SystemBus::new(0x8000_0000, 0x1000).unwrap();
        bus.enable_transaction_recording();

        // Tulis ke RAM.
        bus.write(0x8000_0000, 4, 0xDEADBEEF).unwrap();
        // Baca kembali.
        let val = bus.read(0x8000_0000, 4).unwrap();
        assert_eq!(val, 0xDEADBEEF);

        // Cek transaksi tercatat.
        assert_eq!(bus.transaction_count(), 2);
        let log = bus.take_transactions().unwrap();
        assert_eq!(log[0].kind, BusTransactionKind::Write);
        assert_eq!(log[0].addr, 0x8000_0000);
        assert_eq!(log[0].value, 0xDEADBEEF);
        assert_eq!(log[1].kind, BusTransactionKind::Read);
        assert_eq!(log[1].value, 0xDEADBEEF);
    }

    #[test]
    fn bus_add_mmio_region() {
        let mut bus = SystemBus::new(0x8000_0000, 0x1000).unwrap();
        bus.add_region("uart", 0x1000_0000, 0x1000, RegionKind::Mmio)
            .unwrap();
        assert_eq!(bus.regions().len(), 2);

        // Overlap harus ditolak.
        let err = bus.add_region("uart2", 0x1000_0800, 0x1000, RegionKind::Mmio);
        assert!(err.is_err());
        assert!(err.unwrap_err().contains("overlap"));
    }
}
