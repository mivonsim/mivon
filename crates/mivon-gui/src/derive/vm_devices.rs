//! Adapter device MMIO untuk runtime VM GUI.
//!
//! Membungkus device `mivon-vm` (UART 16550, CLINT, PLIC, block device) ke
//! kontrak `MmioDevice` dan memasangnya di `MemoryMap` pada peta alamat
//! standar RISC-V: CLINT `0x0200_0000`, PLIC `0x0C00_0000`, UART
//! `0x1000_0000`, block `0x1001_0000`. Satu tanggung jawab: komposisi device.

use std::path::Path;

use mivon_vm::block::BlockDevice;
use mivon_vm::clint::Clint;
use mivon_vm::mem::MemoryMap;
use mivon_vm::mmio::{MmioDevice, MmioDeviceInfo, MmioRegion};
use mivon_vm::plic::Plic;
use mivon_vm::serial::Serial16550;

pub const UART_BASE: u64 = 0x1000_0000;
pub const UART_SIZE: u64 = 0x1000;
pub const CLINT_BASE: u64 = 0x0200_0000;
pub const CLINT_SIZE: u64 = 0x10000;
pub const PLIC_BASE: u64 = 0x0C00_0000;
pub const PLIC_SIZE: u64 = 0x100000;
pub const BLOCK_BASE: u64 = 0x1001_0000;
pub const BLOCK_SIZE: u64 = 0x1000;

/// Nomor IRQ RISC-V: machine software, machine timer, machine external.
pub const IRQ_M_SOFT: u32 = 3;
pub const IRQ_M_TIMER: u32 = 7;
pub const IRQ_M_EXT: u32 = 11;

/// Ukuran disk default bila machine tidak punya image storage.
const DEFAULT_BLOCK_SIZE: u64 = 16 * 1024 * 1024;

/// Info runtime satu device MMIO untuk halaman GUI.
#[derive(Debug, Clone, Default)]
pub struct VmDeviceRuntime {
    pub name: String,
    pub base: u64,
    pub size: u64,
    pub kind: String,
    pub state: String,
    pub irq: Option<u32>,
    pub irq_pending: bool,
    pub reads: u64,
    pub writes: u64,
    pub detail: String,
}

struct UartDevice {
    base: u64,
    uart: Serial16550,
    reads: u64,
    writes: u64,
    last_out: usize,
    pending_out: Vec<u8>,
}

impl UartDevice {
    fn new(base: u64) -> Self {
        Self {
            base,
            uart: Serial16550::new(),
            reads: 0,
            writes: 0,
            last_out: 0,
            pending_out: Vec::new(),
        }
    }

    fn sync_out(&mut self) {
        if self.uart.out.len() > self.last_out {
            self.pending_out
                .extend_from_slice(&self.uart.out[self.last_out..]);
            self.last_out = self.uart.out.len();
        }
    }
}

impl MmioDevice for UartDevice {
    fn read(&mut self, addr: u64, size: u8) -> Result<u64, String> {
        self.reads += 1;
        let offset = addr.saturating_sub(self.base) as u16;
        Ok(self.uart.read(offset, size))
    }

    fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), String> {
        self.writes += 1;
        let offset = addr.saturating_sub(self.base) as u16;
        self.uart.write(offset, size, val);
        self.sync_out();
        Ok(())
    }

    fn take_output(&mut self) -> Vec<u8> {
        self.sync_out();
        std::mem::take(&mut self.pending_out)
    }

    fn info(&self) -> MmioDeviceInfo {
        MmioDeviceInfo {
            kind: "uart16550".to_string(),
            state: "active".to_string(),
            irq: None,
            irq_pending: false,
            reads: self.reads,
            writes: self.writes,
            detail: format!(
                "tx {} bytes · rx {}",
                self.uart.out.len(),
                if self.uart.rx_pending() {
                    "ada"
                } else {
                    "kosong"
                }
            ),
        }
    }
}

struct ClintDevice {
    clint: Clint,
    reads: u64,
    writes: u64,
}

impl ClintDevice {
    fn new(base: u64) -> Self {
        Self {
            clint: Clint::new(base, 1),
            reads: 0,
            writes: 0,
        }
    }
}

impl MmioDevice for ClintDevice {
    fn read(&mut self, addr: u64, size: u8) -> Result<u64, String> {
        self.reads += 1;
        self.clint.read(addr, size)
    }

    fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), String> {
        self.writes += 1;
        self.clint.write(addr, size, val)
    }

    fn tick(&mut self, cycles: u64) {
        self.clint.advance_mtime(cycles);
    }

    fn irq_levels(&self, out: &mut Vec<(u32, bool)>) {
        out.push((IRQ_M_TIMER, self.clint.timer_pending(0)));
        out.push((IRQ_M_SOFT, self.clint.msip_pending(0)));
    }

    fn info(&self) -> MmioDeviceInfo {
        let timer = self.clint.timer_pending(0);
        let soft = self.clint.msip_pending(0);
        MmioDeviceInfo {
            kind: "clint".to_string(),
            state: if timer {
                "timer pending".to_string()
            } else if soft {
                "software pending".to_string()
            } else {
                "running".to_string()
            },
            irq: Some(IRQ_M_TIMER),
            irq_pending: timer || soft,
            reads: self.reads,
            writes: self.writes,
            detail: format!(
                "mtime={} · timer={} · msip={}",
                self.clint.mtime(),
                timer,
                soft
            ),
        }
    }
}

struct PlicDevice {
    plic: Plic,
    reads: u64,
    writes: u64,
}

impl PlicDevice {
    fn new(base: u64) -> Self {
        Self {
            plic: Plic::new(base, PLIC_SIZE, 1024, 1),
            reads: 0,
            writes: 0,
        }
    }
}

impl MmioDevice for PlicDevice {
    fn read(&mut self, addr: u64, size: u8) -> Result<u64, String> {
        self.reads += 1;
        self.plic.read(addr, size)
    }

    fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), String> {
        self.writes += 1;
        self.plic.write(addr, size, val)
    }

    fn irq_levels(&self, out: &mut Vec<(u32, bool)>) {
        out.push((IRQ_M_EXT, self.plic.any_pending(0)));
    }

    fn info(&self) -> MmioDeviceInfo {
        let pending = self.plic.any_pending(0);
        MmioDeviceInfo {
            kind: "plic".to_string(),
            state: if pending { "pending" } else { "idle" }.to_string(),
            irq: Some(IRQ_M_EXT),
            irq_pending: pending,
            reads: self.reads,
            writes: self.writes,
            detail: format!("claimed {} interrupt", self.plic.total_interrupts()),
        }
    }
}

struct BlockMmio {
    base: u64,
    block: BlockDevice,
    reads: u64,
    writes: u64,
}

impl BlockMmio {
    fn new(base: u64, block: BlockDevice) -> Self {
        Self {
            base,
            block,
            reads: 0,
            writes: 0,
        }
    }
}

impl MmioDevice for BlockMmio {
    fn read(&mut self, addr: u64, size: u8) -> Result<u64, String> {
        self.reads += 1;
        self.block.read(addr, size)
    }

    fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), String> {
        self.writes += 1;
        let res = self.block.write(addr, size, val);
        // CMD (offset 0x10) = trigger eksekusi bila command ditulis.
        if res.is_ok() && addr.saturating_sub(self.base) == 0x10 {
            let _ = self.block.trigger_cmd();
        }
        res
    }

    fn irq_levels(&self, out: &mut Vec<(u32, bool)>) {
        out.push((IRQ_M_EXT, self.block.irq_asserted()));
    }

    fn info(&self) -> MmioDeviceInfo {
        MmioDeviceInfo {
            kind: "block".to_string(),
            state: format!("{:?}", self.block.status()),
            irq: Some(IRQ_M_EXT),
            irq_pending: self.block.irq_asserted(),
            reads: self.reads,
            writes: self.writes,
            detail: format!(
                "disk {} · sector {} x{}",
                crate::derive::vm::fmt_size(self.block.disk_size()),
                self.block.sector_address(),
                self.block.sector_count()
            ),
        }
    }
}

/// Pasang device standar RISC-V ke `MemoryMap` (CLINT, PLIC, UART, block).
/// `storage_image` opsional: bila file ada dipakai sebagai disk image block.
pub fn attach_standard_devices(
    mem: &mut MemoryMap,
    storage_image: Option<&Path>,
) -> Result<(), String> {
    mem.add_mmio(MmioRegion::new(
        "clint",
        CLINT_BASE,
        CLINT_SIZE,
        Box::new(ClintDevice::new(CLINT_BASE)),
    ))?;
    mem.add_mmio(MmioRegion::new(
        "plic",
        PLIC_BASE,
        PLIC_SIZE,
        Box::new(PlicDevice::new(PLIC_BASE)),
    ))?;
    mem.add_mmio(MmioRegion::new(
        "uart",
        UART_BASE,
        UART_SIZE,
        Box::new(UartDevice::new(UART_BASE)),
    ))?;
    let block = match storage_image {
        Some(path) if path.exists() => {
            BlockDevice::with_image(BLOCK_BASE, &path.to_string_lossy())?
        }
        _ => BlockDevice::new(BLOCK_BASE, DEFAULT_BLOCK_SIZE),
    };
    mem.add_mmio(MmioRegion::new(
        "block",
        BLOCK_BASE,
        BLOCK_SIZE,
        Box::new(BlockMmio::new(BLOCK_BASE, block)),
    ))?;
    Ok(())
}

/// Kumpulkan info runtime semua device MMIO dari `MemoryMap`.
pub fn collect_runtime_devices(mem: &MemoryMap) -> Vec<VmDeviceRuntime> {
    mem.mmio_infos()
        .into_iter()
        .map(|(name, base, size, info)| VmDeviceRuntime {
            name,
            base,
            size,
            kind: info.kind,
            state: info.state,
            irq: info.irq,
            irq_pending: info.irq_pending,
            reads: info.reads,
            writes: info.writes,
            detail: info.detail,
        })
        .collect()
}

/// Cari device runtime untuk device MHIR: cocokkan base dulu, lalu jenis
/// (uart/serial, plic, clint/timer, block/disk/storage/virtio).
pub fn find_runtime_device<'a>(
    devices: &'a [VmDeviceRuntime],
    base: Option<u64>,
    kind: &str,
) -> Option<&'a VmDeviceRuntime> {
    if let Some(b) = base {
        if let Some(d) = devices.iter().find(|d| d.base == b) {
            return Some(d);
        }
    }
    let k = kind.to_ascii_lowercase();
    let want = if k.contains("uart") || k.contains("serial") {
        "uart"
    } else if k.contains("plic") {
        "plic"
    } else if k.contains("clint") || k.contains("timer") {
        "clint"
    } else if k.contains("block")
        || k.contains("disk")
        || k.contains("storage")
        || k.contains("virtio")
    {
        "block"
    } else {
        return None;
    };
    devices
        .iter()
        .find(|d| d.kind.to_ascii_lowercase().contains(want) || d.name.eq_ignore_ascii_case(want))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mivon_core::intern::Symbol;
    use mivon_vm::mem::{MemoryPort, RamRegion, RegionKind};

    fn map_with_devices() -> MemoryMap {
        let mut mem = MemoryMap::new();
        mem.add(
            RamRegion::new(
                Symbol::intern("ram"),
                0x8000_0000,
                1024 * 1024,
                RegionKind::Ram,
                false,
            )
            .unwrap(),
        )
        .unwrap();
        attach_standard_devices(&mut mem, None).unwrap();
        mem
    }

    #[test]
    fn uart_mmio_write_emits_console_output() {
        let mut mem = map_with_devices();
        mem.write(UART_BASE, 1, b'H' as u64).unwrap();
        mem.write(UART_BASE, 1, b'i' as u64).unwrap();
        assert_eq!(mem.take_device_output(), b"Hi");
        // LSR (offset 5): THRE + TEMT set, RX kosong.
        assert_eq!(mem.read(UART_BASE + 5, 1).unwrap(), 0x60);
        let devices = collect_runtime_devices(&mem);
        let uart = find_runtime_device(&devices, None, "uart").unwrap();
        assert_eq!(uart.kind, "uart16550");
        assert_eq!(uart.writes, 2);
    }

    #[test]
    fn clint_timer_irq_asserts_after_mtimecmp() {
        let mut mem = map_with_devices();
        // MTIMECMP hart 0 = 10 (low 32 bit di offset 0x4000).
        mem.write(CLINT_BASE + 0x4000, 4, 10).unwrap();
        mem.write(CLINT_BASE + 0x4004, 4, 0).unwrap();
        let levels = mem.device_irq_levels();
        assert!(levels.iter().any(|(irq, lvl)| *irq == IRQ_M_TIMER && !*lvl));
        mem.tick_devices(20);
        let levels = mem.device_irq_levels();
        assert!(levels.iter().any(|(irq, lvl)| *irq == IRQ_M_TIMER && *lvl));
        assert!(mem.read(CLINT_BASE + 0xBFF8, 4).unwrap() >= 20);
    }

    #[test]
    fn block_device_registers_and_mmio_overlap() {
        let mut mem = map_with_devices();
        // STATUS (offset 0x14) = Idle (0).
        assert_eq!(mem.read(BLOCK_BASE + 0x14, 4).unwrap(), 0);
        let devices = collect_runtime_devices(&mem);
        let block = find_runtime_device(&devices, Some(BLOCK_BASE), "block").unwrap();
        assert_eq!(block.kind, "block");
        assert_eq!(block.reads, 1);
        // Overlap dengan region MMIO lain harus ditolak.
        let dup = MmioRegion::new(
            "uart2",
            UART_BASE,
            UART_SIZE,
            Box::new(UartDevice::new(UART_BASE)),
        );
        assert!(mem.add_mmio(dup).is_err());
    }
}
