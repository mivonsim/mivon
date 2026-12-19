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
use mivon_vm::snapshot::{Reader, Writer};

pub const UART_BASE: u64 = 0x1000_0000;
pub const UART_SIZE: u64 = 0x1000;
pub const CLINT_BASE: u64 = 0x0200_0000;
pub const CLINT_SIZE: u64 = 0x10000;
pub const PLIC_BASE: u64 = 0x0C00_0000;
/// Ukuran region PLIC 4 MiB (offset register hingga 0x20_xxxx).
pub const PLIC_SIZE: u64 = 0x40_0000;
pub const BLOCK_BASE: u64 = 0x1001_0000;
pub const BLOCK_SIZE: u64 = 0x1000;

/// Nomor IRQ RISC-V: machine software, machine timer, machine external.
pub const IRQ_M_SOFT: u32 = 3;
pub const IRQ_M_TIMER: u32 = 7;
pub const IRQ_M_EXT: u32 = 11;

/// Source id PLIC untuk UART0 (standar RISC-V virt) dan block device.
pub const UART_PLIC_SOURCE: u32 = 10;
pub const BLOCK_PLIC_SOURCE: u32 = 1;

/// Ukuran disk default bila machine tidak punya image storage.
const DEFAULT_BLOCK_SIZE: u64 = 16 * 1024 * 1024;

/// Versi blob wrapper state device (statistik + blob device).
const DEVICE_SNAPSHOT_VER: u8 = 1;

/// Bungkus statistik akses + blob state device untuk snapshot mesin.
fn wrap_device_state(reads: u64, writes: u64, inner: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(DEVICE_SNAPSHOT_VER);
    w.u64(reads);
    w.u64(writes);
    w.blob(inner);
    w.buf
}

/// Buka bungkus hasil [`wrap_device_state`] → (reads, writes, blob device).
fn unwrap_device_state(blob: &[u8]) -> Result<(u64, u64, &[u8]), String> {
    let mut r = Reader::new(blob);
    let ver = r.u8()?;
    if ver != DEVICE_SNAPSHOT_VER {
        return Err(format!(
            "device snapshot: versi {} (didukung {})",
            ver, DEVICE_SNAPSHOT_VER
        ));
    }
    let reads = r.u64()?;
    let writes = r.u64()?;
    let inner = r.blob()?;
    if !r.done() {
        return Err("device snapshot: byte sisa setelah state".into());
    }
    Ok((reads, writes, inner))
}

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

    fn snapshot_state(&self) -> Option<Vec<u8>> {
        Some(wrap_device_state(
            self.reads,
            self.writes,
            &self.uart.snapshot_state(),
        ))
    }

    fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let (reads, writes, inner) = unwrap_device_state(blob)?;
        self.uart.restore_state(inner)?;
        self.reads = reads;
        self.writes = writes;
        // Output yang sudah ada di console GUI tidak diulang setelah restore.
        self.last_out = self.uart.out.len();
        self.pending_out.clear();
        Ok(())
    }

    fn irq_sources(&self, out: &mut Vec<(u32, bool)>) {
        out.push((UART_PLIC_SOURCE, self.uart.irq_pending()));
    }

    fn info(&self) -> MmioDeviceInfo {
        let pending = self.uart.irq_pending();
        MmioDeviceInfo {
            kind: "uart16550".to_string(),
            state: if pending { "irq pending" } else { "active" }.to_string(),
            irq: Some(UART_PLIC_SOURCE),
            irq_pending: pending,
            reads: self.reads,
            writes: self.writes,
            detail: format!(
                "tx {} bytes · rx {} · ier 0x{:02x}",
                self.uart.out.len(),
                if self.uart.rx_pending() {
                    "ada"
                } else {
                    "kosong"
                },
                self.uart.ier()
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

    fn snapshot_state(&self) -> Option<Vec<u8>> {
        Some(wrap_device_state(
            self.reads,
            self.writes,
            &self.clint.snapshot_state(),
        ))
    }

    fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let (reads, writes, inner) = unwrap_device_state(blob)?;
        self.clint.restore_state(inner)?;
        self.reads = reads;
        self.writes = writes;
        Ok(())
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

    fn snapshot_state(&self) -> Option<Vec<u8>> {
        Some(wrap_device_state(
            self.reads,
            self.writes,
            &self.plic.snapshot_state(),
        ))
    }

    fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let (reads, writes, inner) = unwrap_device_state(blob)?;
        self.plic.restore_state(inner)?;
        self.reads = reads;
        self.writes = writes;
        Ok(())
    }

    fn set_plic_pending(&mut self, source: u32, level: bool) {
        let _ = self.plic.set_pending(source as u64, level);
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

    fn snapshot_state(&self) -> Option<Vec<u8>> {
        Some(wrap_device_state(
            self.reads,
            self.writes,
            &self.block.snapshot_state(),
        ))
    }

    fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let (reads, writes, inner) = unwrap_device_state(blob)?;
        self.block.restore_state(inner)?;
        self.reads = reads;
        self.writes = writes;
        Ok(())
    }

    fn irq_sources(&self, out: &mut Vec<(u32, bool)>) {
        out.push((BLOCK_PLIC_SOURCE, self.block.irq_asserted()));
    }

    fn info(&self) -> MmioDeviceInfo {
        MmioDeviceInfo {
            kind: "block".to_string(),
            state: format!("{:?}", self.block.status()),
            irq: Some(BLOCK_PLIC_SOURCE),
            irq_pending: self.block.irq_asserted(),
            reads: self.reads,
            writes: self.writes,
            detail: format!(
                "disk {} · sector {} x{} · sektor r{} w{}",
                crate::derive::vm::fmt_size(self.block.disk_size()),
                self.block.sector_address(),
                self.block.sector_count(),
                self.block.sectors_read(),
                self.block.sectors_written()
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
    use mivon_vm::cpu::Rv32Cpu;
    use mivon_vm::machine::Machine;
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

    #[test]
    fn uart_irq_pending_and_plic_source() {
        let mut d = UartDevice::new(UART_BASE);
        d.uart.push_rx(b'X');
        // RX ada tapi IER ERBFI belum aktif → IRQ belum asserted.
        let info = d.info();
        assert!(!info.irq_pending);
        assert_eq!(info.irq, Some(UART_PLIC_SOURCE));
        // Aktifkan IER bit 0 → IRQ asserted.
        d.write(UART_BASE + 1, 1, 1).unwrap();
        let info = d.info();
        assert!(info.irq_pending);
        assert_eq!(info.state, "irq pending");
        let mut src = Vec::new();
        d.irq_sources(&mut src);
        assert_eq!(src, vec![(UART_PLIC_SOURCE, true)]);
        // Baca RBR menghabiskan RX → IRQ hilang.
        assert_eq!(d.read(UART_BASE, 1).unwrap(), b'X' as u64);
        assert!(!d.info().irq_pending);
    }

    #[test]
    fn block_irq_flows_through_plic_external_line() {
        let mut mem = map_with_devices();
        // PLIC: priority source 1 = 2, enable source 1 hart 0.
        mem.write(PLIC_BASE + 0x100, 4, 2).unwrap();
        mem.write(PLIC_BASE + 0x201000, 4, 1 << BLOCK_PLIC_SOURCE)
            .unwrap();
        // Block: IRQ enable + CMD Flush (write 0x10 memicu trigger_cmd).
        mem.write(BLOCK_BASE + 0x18, 4, 1).unwrap();
        mem.write(BLOCK_BASE + 0x10, 4, 2).unwrap();
        mem.sync_plic_sources();
        let levels = mem.device_irq_levels();
        assert!(
            levels.iter().any(|(irq, lvl)| *irq == IRQ_M_EXT && *lvl),
            "PLIC harus menaikkan garis external IRQ: {:?}",
            levels
        );
        let devices = collect_runtime_devices(&mem);
        let block = find_runtime_device(&devices, Some(BLOCK_BASE), "block").unwrap();
        assert!(block.irq_pending);
        assert_eq!(block.irq, Some(BLOCK_PLIC_SOURCE));
        // Clear IRQ block → garis external turun.
        mem.write(BLOCK_BASE + 0x1C, 4, 1).unwrap();
        mem.sync_plic_sources();
        let levels = mem.device_irq_levels();
        assert!(levels.iter().any(|(irq, lvl)| *irq == IRQ_M_EXT && !*lvl));
    }

    #[test]
    fn block_info_reports_sector_stats() {
        let mut mem = map_with_devices();
        mem.write(BLOCK_BASE, 4, 2).unwrap(); // sector 2
        mem.write(BLOCK_BASE + 8, 4, 1).unwrap(); // count 1
        mem.write(BLOCK_BASE + 0x10, 4, 0).unwrap(); // CMD Read
        let devices = collect_runtime_devices(&mem);
        let block = find_runtime_device(&devices, Some(BLOCK_BASE), "block").unwrap();
        assert_eq!(block.state, "Done");
        assert!(
            block.detail.contains("sektor r1 w0"),
            "detail={}",
            block.detail
        );
    }

    #[test]
    fn device_snapshot_roundtrip_via_machine() {
        let mut mem = map_with_devices();
        // UART: set LCR + tulis satu byte ke THR.
        mem.write(UART_BASE + 3, 1, 0x03).unwrap();
        mem.write(UART_BASE, 1, b'H' as u64).unwrap();
        // CLINT: mtimecmp = 50 lalu mtime maju ke 60 → timer pending.
        mem.write(CLINT_BASE + 0x4000, 4, 50).unwrap();
        mem.write(CLINT_BASE + 0x4004, 4, 0).unwrap();
        mem.tick_devices(60);
        // PLIC: priority source 10 = 3, enable source 10 hart 0.
        mem.write(PLIC_BASE + 0x100 + 9 * 4, 4, 3).unwrap();
        mem.write(PLIC_BASE + 0x201000, 4, 1 << UART_PLIC_SOURCE)
            .unwrap();
        // Block: sector_l = 5, count = 1.
        mem.write(BLOCK_BASE, 4, 5).unwrap();
        mem.write(BLOCK_BASE + 8, 4, 1).unwrap();

        let machine = Machine::new(Box::new(Rv32Cpu::new()), mem, 1);
        let snap = machine.snapshot().unwrap();
        assert_eq!(snap.devices.len(), 4, "UART/CLINT/PLIC/block tersnapshot");

        let mut restored = Machine::new(Box::new(Rv32Cpu::new()), map_with_devices(), 1);
        restored.restore(&snap).unwrap();

        assert!(restored.mem.read(CLINT_BASE + 0xBFF8, 4).unwrap() >= 60);
        let levels = restored.mem.device_irq_levels();
        assert!(levels.iter().any(|(irq, lvl)| *irq == IRQ_M_TIMER && *lvl));
        assert_eq!(restored.mem.read(PLIC_BASE + 0x100 + 9 * 4, 4).unwrap(), 3);
        assert_eq!(
            restored.mem.read(PLIC_BASE + 0x201000, 4).unwrap(),
            1 << UART_PLIC_SOURCE
        );
        assert_eq!(restored.mem.read(BLOCK_BASE, 4).unwrap(), 5);
        assert_eq!(restored.mem.read(BLOCK_BASE + 8, 4).unwrap(), 1);
        assert_eq!(restored.mem.read(UART_BASE + 3, 1).unwrap(), 0x03);

        let devices = collect_runtime_devices(&restored.mem);
        let uart = find_runtime_device(&devices, Some(UART_BASE), "uart").unwrap();
        assert_eq!(uart.writes, 2, "hitungan akses register ikut pulih");
    }
}
