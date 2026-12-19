//! MMIO device bus untuk interpreter.
//!
//! Kontrak device (`MmioDevice`) + region terdaftar (`MmioRegion`). Dispatch
//! alamat dilakukan oleh `MemoryMap` (lihat `mem.rs`): akses ke region MMIO
//! diteruskan ke device, bukan ke backing RAM. Satu tanggung jawab per file.

use std::cell::RefCell;

use mivon_core::intern::Symbol;

/// Info ringkas device untuk GUI / diagnostik.
#[derive(Debug, Clone, Default)]
pub struct MmioDeviceInfo {
    pub kind: String,
    pub state: String,
    pub irq: Option<u32>,
    pub irq_pending: bool,
    pub reads: u64,
    pub writes: u64,
    pub detail: String,
}

/// Kontrak device MMIO yang dapat dipetakan ke ruang alamat guest.
pub trait MmioDevice {
    /// Baca register device pada `addr` (alamat absolut guest).
    fn read(&mut self, addr: u64, size: u8) -> Result<u64, String>;
    /// Tulis register device pada `addr` (alamat absolut guest).
    fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), String>;
    /// Majukan waktu device (mis. timer) sejumlah `cycles` instruksi.
    fn tick(&mut self, _cycles: u64) {}
    /// Tambahkan level garis IRQ device ke `out` (`irq`, asserted).
    fn irq_levels(&self, _out: &mut Vec<(u32, bool)>) {}
    /// Ambil byte output baru (mis. console UART) sejak pemanggilan terakhir.
    fn take_output(&mut self) -> Vec<u8> {
        Vec::new()
    }
    /// Info ringkas untuk UI/diagnostik.
    fn info(&self) -> MmioDeviceInfo {
        MmioDeviceInfo::default()
    }
    /// Serialisasi state device untuk snapshot mesin. `None` = device belum
    /// mendukung snapshot (dilewati; restore membiarkan state default).
    fn snapshot_state(&self) -> Option<Vec<u8>> {
        None
    }
    /// Restore state device hasil [`MmioDevice::snapshot_state`].
    fn restore_state(&mut self, _blob: &[u8]) -> Result<(), String> {
        Err("device tidak mendukung restore snapshot".into())
    }
    /// Level sumber IRQ eksternal (source id PLIC, asserted) — dipakai
    /// `MemoryMap` untuk sinkronisasi device → PLIC.
    fn irq_sources(&self, _out: &mut Vec<(u32, bool)>) {}
    /// Update bit pending sumber di PLIC (dipanggil `MemoryMap`).
    fn set_plic_pending(&mut self, _source: u32, _level: bool) {}
}

/// Satu region MMIO terdaftar di `MemoryMap`.
pub struct MmioRegion {
    pub name: Symbol,
    pub base: u64,
    pub size: u64,
    device: RefCell<Box<dyn MmioDevice>>,
}

impl MmioRegion {
    pub fn new(name: &str, base: u64, size: u64, device: Box<dyn MmioDevice>) -> Self {
        Self {
            name: Symbol::intern(name),
            base,
            size,
            device: RefCell::new(device),
        }
    }

    pub fn contains(&self, addr: u64) -> bool {
        addr >= self.base && addr < self.base.saturating_add(self.size)
    }

    pub fn read(&self, addr: u64, size: u8) -> Result<u64, String> {
        self.device.borrow_mut().read(addr, size)
    }

    pub fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), String> {
        self.device.get_mut().write(addr, size, val)
    }

    pub fn tick(&mut self, cycles: u64) {
        self.device.get_mut().tick(cycles);
    }

    pub fn irq_levels(&self, out: &mut Vec<(u32, bool)>) {
        self.device.borrow().irq_levels(out);
    }

    pub fn take_output(&mut self) -> Vec<u8> {
        self.device.get_mut().take_output()
    }

    pub fn info(&self) -> MmioDeviceInfo {
        self.device.borrow().info()
    }

    pub fn snapshot_state(&self) -> Option<Vec<u8>> {
        self.device.borrow().snapshot_state()
    }

    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        self.device.get_mut().restore_state(blob)
    }

    pub fn irq_sources(&self, out: &mut Vec<(u32, bool)>) {
        self.device.borrow().irq_sources(out);
    }

    pub fn set_plic_pending(&mut self, source: u32, level: bool) {
        self.device.get_mut().set_plic_pending(source, level);
    }
}
