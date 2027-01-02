//! Virtio-blk MMIO device untuk block device yang dikenali Linux.
//!
//! Implementasi virtio-blk over MMIO (legacy interface). Linux mengenal
//! perangkat ini melalui driver `virtio_blk` dan dapat menggunakannya untuk
//! rootfs. Device diexpose sebagai MMIO region yang terdaftar di
//! `MemoryMap`.
//!
//! Register (4-byte setiap, offset dari base address):
//!   0x00: MagicValue       = 0x74726976 ("virt")
//!   0x04: Version          = 1 (legacy)
//!   0x08: DeviceId         = 2 (block)
//!   0x0C: VendorId         = 0x554D4551 ("VMQ")
//!   0x10: HostFeatures     (32-bit)
//!   0x14: HostFeaturesSel
//!   0x20: GuestFeatures    (32-bit)
//!   0x24: GuestFeaturesSel
//!   0x28: QueueNumMax      = 8
//!   0x2C: QueueNum
//!   0x30: QueueReady       (0=not ready, 1=ready)
//!   0x34: QueueNotify
//!   0x3C: InterruptStatus
//!   0x40: InterruptEnable
//!   0x50: Config[0..3]     = capacity low (sectors)
//!   0x54: Config[4..7]     = capacity high (sectors)
//!
//! Virtqueue (queue 0, ukuran tetap 8 entri):
//!   Descriptor table:  addr(8) + len(4) + flags(2) + next(2) = 16 bytes/entry
//!   Available ring:    flags(2) + idx(2) + ring[8](2 each) = 20 bytes
//!   Used ring:         flags(2) + idx(2) + ring[8](8 each: id(4)+len(4)) = 68 bytes
//!
//! File ini berisi `VirtioBlk` (logika device) dan `VirtioBlkMmio` (wrapper
//! MmioDevice). Runner menjaga `Rc<RefCell<VirtioBlk>>` untuk memanggil
//! `process_notify` langsung, lewat `VirtioBlkMmio` untuk MMIO read/write.
//!
//! Snapshot/restore didukung.

use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::rc::Rc;

use crate::mem::MemoryPort;
use crate::mmio::{MmioDevice, MmioDeviceInfo};
use mivon_core::intern::Symbol;

// ── Virtio constants ──────────────────────────────────────────────────────

const VIRTIO_MMIO_MAGIC: u32 = 0x74726976; // "virt"
const VIRTIO_MMIO_VERSION: u32 = 1; // legacy interface
const VIRTIO_ID_BLOCK: u32 = 2; // block device
const VIRTIO_VENDOR_ID: u32 = 0x554D_4551; // "VMQ"

// Register offsets (dalam byte, alignment 4-byte).
const REG_MAGIC: u64 = 0x00;
const REG_VERSION: u64 = 0x04;
const REG_DEVICE_ID: u64 = 0x08;
const REG_VENDOR_ID: u64 = 0x0C;
const REG_HOST_FEATURES: u64 = 0x10;
const REG_HOST_FEATURES_SEL: u64 = 0x14;
const REG_GUEST_FEATURES: u64 = 0x20;
const REG_GUEST_FEATURES_SEL: u64 = 0x24;
const REG_QUEUE_NUM_MAX: u64 = 0x28;
const REG_QUEUE_NUM: u64 = 0x2C;
const REG_QUEUE_READY: u64 = 0x30;
const REG_QUEUE_NOTIFY: u64 = 0x34;
const REG_INTERRUPT_STATUS: u64 = 0x3C;
const REG_INTERRUPT_ENABLE: u64 = 0x40;
const REG_CONFIG_LOW: u64 = 0x50; // capacity sectors low 32-bit
const REG_CONFIG_HIGH: u64 = 0x54; // capacity sectors high 32-bit

// Feature bits.
const VIRTIO_BLK_F_RO: u32 = 1 << 0; // read-only
const VIRTIO_BLK_F_DISCARD: u32 = 1 << 13; // discard support

// Descriptor flags.
const VIRTQ_DESC_F_NEXT: u16 = 0x1;
const VIRTQ_DESC_F_WRITE: u16 = 0x2;
const VIRTQ_DESC_F_INDIRECT: u16 = 0x4;

// Virtio-blk request types.
const VIRTIO_BLK_T_IN: u32 = 0; // read device -> driver
const VIRTIO_BLK_T_OUT: u32 = 1; // write driver -> device
const VIRTIO_BLK_T_FLUSH: u32 = 4;

// Virtio-blk status.
const VIRTIO_BLK_S_OK: u32 = 0;
const VIRTIO_BLK_S_IOERR: u32 = 1;
const VIRTIO_BLK_S_UNSUPP: u32 = 2;

// Queue size (harus power of 2).
const QUEUE_SIZE: u16 = 8;
const DESC_SIZE: u64 = 16;
const AVAIL_SIZE: u64 = 20;
const USED_SIZE: u64 = 68;

// Harga fitur host.
const HOST_FEATURES: u32 = VIRTIO_BLK_F_RO | VIRTIO_BLK_F_DISCARD;

// IRQ line untuk virtio-blk.
const VIRTIO_BLK_IRQ: u32 = 6;

// ── VirtioBlk (logika device, tidak melalui trait) ────────────────────────

/// Virtio-blk MMIO device. Disk image dibuka sebagai File untuk read/write.
/// Guest mengakses device melalui MMIO registers + virtqueue di guest RAM.
pub struct VirtioBlk {
    /// Base address MMIO.
    base_addr: u64,
    /// Ukuran disk dalam sektor (512 byte setiap).
    capacity_sectors: u64,
    /// Disk image file (opsional; tanpa file, semua read = nol, write diabaikan).
    image: Option<File>,
    /// Register: host features selector.
    host_features_sel: u32,
    /// Register: guest features (ditulis driver).
    guest_features: u32,
    /// Register: guest features selector.
    guest_features_sel: u32,
    /// Register: queue number (0 = queue 0).
    queue_num: u16,
    /// Register: queue ready (driver set 1 saat siap).
    queue_ready: bool,
    /// Register: queue notify (driver tulis queue index untuk memicu pemrosesan).
    queue_notify: u16,
    /// Flag: pending notify yang menunggu diproses.
    notify_pending: bool,
    /// Register: interrupt status (bit 0 = used ring update).
    interrupt_status: u32,
    /// Register: interrupt enable (driver set 1 untuk mengizinkan IRQ).
    interrupt_enable: bool,
    /// Virtqueue: alamat guest physical descriptor table.
    vq_desc_addr: u64,
    /// Virtqueue: alamat guest physical available ring.
    vq_avail_addr: u64,
    /// Virtqueue: alamat guest physical used ring.
    vq_used_addr: u64,
    /// Statistik.
    reads: u64,
    writes: u64,
}

impl VirtioBlk {
    /// Buat virtio-blk device tanpa disk image (read = nol, write diabaikan).
    pub fn new(base_addr: u64, capacity_sectors: u64) -> Self {
        Self {
            base_addr,
            capacity_sectors,
            image: None,
            host_features_sel: 0,
            guest_features: 0,
            guest_features_sel: 0,
            queue_num: 0,
            queue_ready: false,
            queue_notify: 0,
            notify_pending: false,
            interrupt_status: 0,
            interrupt_enable: false,
            vq_desc_addr: 0,
            vq_avail_addr: 0,
            vq_used_addr: 0,
            reads: 0,
            writes: 0,
        }
    }

    /// Buat virtio-blk device dengan disk image file.
    pub fn with_image(base_addr: u64, image_path: &str) -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(image_path)
            .map_err(|e| format!("cannot open disk image '{}': {}", image_path, e))?;
        let capacity_sectors = file
            .metadata()
            .map_err(|e| format!("cannot stat disk image: {}", e))?
            .len()
            / 512;

        Ok(Self {
            base_addr,
            capacity_sectors,
            image: Some(file),
            host_features_sel: 0,
            guest_features: 0,
            guest_features_sel: 0,
            queue_num: 0,
            queue_ready: false,
            queue_notify: 0,
            notify_pending: false,
            interrupt_status: 0,
            interrupt_enable: false,
            vq_desc_addr: 0,
            vq_avail_addr: 0,
            vq_used_addr: 0,
            reads: 0,
            writes: 0,
        })
    }

    /// Cek apakah ada pending notify yang menunggu diproses.
    pub fn has_notify(&self) -> bool {
        self.notify_pending
    }

    /// Ambil nomor queue yang notify.
    pub fn queue_notify(&self) -> u16 {
        self.queue_notify
    }

    /// Proses satu virtqueue: baca avail ring, eksekusi request, tulis used ring,
    /// generate interrupt. `mem` adalah MemoryPort untuk mengakses guest memory.
    pub fn process_notify(&mut self, queue: u16, mem: &mut dyn MemoryPort) -> Result<(), String> {
        if !self.queue_ready {
            return Ok(());
        }
        if queue != 0 {
            return Ok(());
        }

        // Helper closures untuk membaca/tulis guest memory dengan konversi
        // AccessFault → String.
        let mut rd = |m: &mut dyn MemoryPort, a: u64, s: u8| -> Result<u64, String> {
            m.read(a, s).map_err(|e| e.reason)
        };
        let mut wr = |m: &mut dyn MemoryPort, a: u64, s: u8, v: u64| -> Result<(), String> {
            m.write(a, s, v).map_err(|e| e.reason)
        };

        // Baca avail ring idx.
        let avail_idx = rd(mem, self.vq_avail_addr + 2, 2)? as u16;
        // Baca used ring idx.
        let used_idx = rd(mem, self.vq_used_addr + 2, 2)? as u16;

        // Jika tidak ada request baru, selesai.
        if avail_idx == used_idx {
            return Ok(());
        }

        // Proses satu request (ambil dari avail ring[used_idx % QUEUE_SIZE]).
        let ring_index = (used_idx as u64 % QUEUE_SIZE as u64) * 2;
        let desc_idx = rd(mem, self.vq_avail_addr + 4 + ring_index, 2)? as u16 as u64;

        // Baca descriptor: addr(8) + len(4) + flags(2) + next(2)
        // @ desc_addr + desc_idx * DESC_SIZE
        let desc_addr = self.vq_desc_addr + desc_idx * DESC_SIZE;
        let addr = Self::read_guest_u64(mem, desc_addr)?;
        let len = rd(mem, desc_addr + 8, 4)? as u32;
        let _flags = rd(mem, desc_addr + 12, 2)? as u16;
        let _next = rd(mem, desc_addr + 14, 2)? as u16;

        // Request header: type(4) + reserved(4) + sector(8) = 16 bytes @ addr
        let req_type = rd(mem, addr, 4)? as u32;
        let _reserved = rd(mem, addr + 4, 4)?;
        let sector = Self::read_guest_u64(mem, addr + 8)?;

        let mut status: u32 = VIRTIO_BLK_S_OK;

        match req_type {
            VIRTIO_BLK_T_IN => {
                // Read: device -> driver. Baca dari disk image, tulis ke guest mem.
                if (sector as u64) * 512 < self.capacity_sectors * 512 {
                    if let Some(ref mut file) = self.image {
                        file.seek(SeekFrom::Start(sector * 512))
                            .map_err(|e| format!("disk seek: {}", e))?;
                        let mut buf = [0u8; 512];
                        file.read_exact(&mut buf)
                            .map_err(|e| format!("disk read: {}", e))?;
                        // Tulis 512 byte ke guest memory @ addr+16 (setelah header)
                        for (i, &b) in buf.iter().enumerate() {
                            wr(mem, addr + 16 + i as u64, 1, b as u64)?;
                        }
                    }
                }
                self.reads += 1;
            }
            VIRTIO_BLK_T_OUT => {
                // Write: driver -> device. Baca 512 byte dari guest mem, tulis ke disk.
                if (sector as u64) * 512 < self.capacity_sectors * 512 {
                    let mut buf = [0u8; 512];
                    for i in 0..512 {
                        buf[i] = rd(mem, addr + 16 + i as u64, 1)? as u8;
                    }
                    if let Some(ref mut file) = self.image {
                        file.seek(SeekFrom::Start(sector * 512))
                            .map_err(|e| format!("disk seek: {}", e))?;
                        file.write_all(&buf)
                            .map_err(|e| format!("disk write: {}", e))?;
                    }
                }
                self.writes += 1;
            }
            VIRTIO_BLK_T_FLUSH => {
                status = VIRTIO_BLK_S_OK;
            }
            _ => {
                status = VIRTIO_BLK_S_UNSUPP;
            }
        }

        // Tulis status ke guest memory setelah data area.
        let _ = wr(mem, addr + 16 + 512, 4, status as u64);

        // Tulis used ring: id = desc_idx, len = 0.
        let used_idx_new = (used_idx as u64 + 1) % QUEUE_SIZE as u64;
        let used_ring_addr = self.vq_used_addr + 4 + (used_idx as u64) * 8;
        wr(mem, used_ring_addr, 2, desc_idx as u64)?;
        wr(mem, used_ring_addr + 2, 2, 0)?;

        // Update used ring idx.
        Self::write_guest_u64(mem, self.vq_used_addr + 2, used_idx_new)?;

        // Set interrupt status.
        if self.interrupt_enable {
            self.interrupt_status |= 1; // used ring update
        }

        Ok(())
    }

    /// Clear interrupt pending dan notify flag. Dipanggil pemanggil setelah
    /// memproses notify.
    pub fn clear_notify(&mut self) {
        self.notify_pending = false;
        if self.interrupt_enable {
            self.interrupt_status &= !1;
        }
    }

    // ── Helper static: baca/tulis u64 lewat MemoryPort ──────────────────

    fn read_guest_u64(mem: &mut dyn MemoryPort, addr: u64) -> Result<u64, String> {
        let lo = mem.read(addr, 4).map_err(|e| e.reason)?;
        let hi = mem.read(addr + 4, 4).map_err(|e| e.reason)?;
        Ok(lo | (hi << 32))
    }

    fn write_guest_u64(mem: &mut dyn MemoryPort, addr: u64, val: u64) -> Result<(), String> {
        mem.write(addr, 4, val & 0xFFFF_FFFF)
            .map_err(|e| e.reason)?;
        mem.write(addr + 4, 4, (val >> 32) & 0xFFFF_FFFF)
            .map_err(|e| e.reason)?;
        Ok(())
    }
}

impl Default for VirtioBlk {
    fn default() -> Self {
        Self::new(0x1004_0000, 0x20000) // 16MB disk (32768 sectors)
    }
}

// ── VirtioBlkMmio (MmioDevice wrapper di belakang Rc<RefCell<VirtioBlk>>) ─

/// Wrapper yang mengaitkan `VirtioBlk` dengan trait `MmioDevice`.
/// Runner menyimpan `Rc<RefCell<VirtioBlk>>` secara terpisah untuk memanggil
/// `process_notify` langsung, lewat wrapper ini untuk MMIO read/write.
pub struct VirtioBlkMmio {
    inner: Rc<RefCell<VirtioBlk>>,
}

impl VirtioBlkMmio {
    pub fn new(inner: Rc<RefCell<VirtioBlk>>) -> Self {
        Self { inner }
    }
}

impl MmioDevice for VirtioBlkMmio {
    fn read(&mut self, addr: u64, size: u8) -> Result<u64, String> {
        self.inner.borrow_mut().mmio_read(addr, size)
    }

    fn write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), String> {
        let result = self.inner.borrow_mut().mmio_write(addr, size, val);
        // Tandai notify pending bila QueueNotify ditulis.
        if addr == self.inner.borrow().base_addr + REG_QUEUE_NOTIFY {
            self.inner.borrow_mut().notify_pending = true;
        }
        result
    }

    fn tick(&mut self, _cycles: u64) {}

    fn irq_levels(&self, out: &mut Vec<(u32, bool)>) {
        let inner = self.inner.borrow();
        out.push((VIRTIO_BLK_IRQ, inner.interrupt_status & 1 != 0));
    }

    fn info(&self) -> MmioDeviceInfo {
        let inner = self.inner.borrow();
        MmioDeviceInfo {
            kind: "virtio-blk".to_string(),
            state: if inner.queue_ready {
                "ready".to_string()
            } else {
                "init".to_string()
            },
            irq: Some(VIRTIO_BLK_IRQ),
            irq_pending: inner.interrupt_status & 1 != 0,
            reads: inner.reads,
            writes: inner.writes,
            detail: format!("capacity={} sectors", inner.capacity_sectors),
        }
    }

    fn snapshot_state(&self) -> Option<Vec<u8>> {
        self.inner.borrow().snapshot_state()
    }

    fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        self.inner.borrow_mut().restore_state(blob)
    }
}

// ── Snapshot ──────────────────────────────────────────────────────────────

impl VirtioBlk {
    /// Serialisasi state register + statistik. Image file tidak ikut.
    pub fn snapshot_state(&self) -> Option<Vec<u8>> {
        use crate::snapshot::Writer;
        let mut w = Writer::new();
        w.u8(1); // version
        w.u64(self.capacity_sectors);
        w.u32(self.host_features_sel);
        w.u32(self.guest_features);
        w.u32(self.guest_features_sel);
        w.u16(self.queue_num);
        w.u8(u8::from(self.queue_ready));
        w.u16(self.queue_notify);
        w.u8(u8::from(self.notify_pending));
        w.u32(self.interrupt_status);
        w.u8(u8::from(self.interrupt_enable));
        w.u64(self.vq_desc_addr);
        w.u64(self.vq_avail_addr);
        w.u64(self.vq_used_addr);
        w.u64(self.reads);
        w.u64(self.writes);
        Some(w.buf)
    }

    /// Restore state hasil [`VirtioBlk::snapshot_state`].
    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        use crate::snapshot::Reader;
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != 1 {
            return Err(format!("virtio-blk snapshot: versi {} (didukung 1)", ver));
        }
        self.capacity_sectors = r.u64()?;
        self.host_features_sel = r.u32()?;
        self.guest_features = r.u32()?;
        self.guest_features_sel = r.u32()?;
        self.queue_num = r.u16()?;
        self.queue_ready = r.u8()? != 0;
        self.queue_notify = r.u16()?;
        self.notify_pending = r.u8()? != 0;
        self.interrupt_status = r.u32()?;
        self.interrupt_enable = r.u8()? != 0;
        self.vq_desc_addr = r.u64()?;
        self.vq_avail_addr = r.u64()?;
        self.vq_used_addr = r.u64()?;
        self.reads = r.u64()?;
        self.writes = r.u64()?;
        Ok(())
    }
}

// ── MMIO register read/write (inherent methods, dipakai VirtioBlkMmio) ─────

impl VirtioBlk {
    /// Baca register MMIO.
    pub fn mmio_read(&mut self, addr: u64, size: u8) -> Result<u64, String> {
        let offset = addr - self.base_addr;
        let val = match offset {
            REG_MAGIC => VIRTIO_MMIO_MAGIC as u64,
            REG_VERSION => VIRTIO_MMIO_VERSION as u64,
            REG_DEVICE_ID => VIRTIO_ID_BLOCK as u64,
            REG_VENDOR_ID => VIRTIO_VENDOR_ID as u64,
            REG_HOST_FEATURES => {
                ((HOST_FEATURES >> (self.host_features_sel * 32)) & 0xFFFF_FFFF) as u64
            }
            REG_HOST_FEATURES_SEL => self.host_features_sel as u64,
            REG_GUEST_FEATURES => self.guest_features as u64,
            REG_GUEST_FEATURES_SEL => self.guest_features_sel as u64,
            REG_QUEUE_NUM_MAX => QUEUE_SIZE as u64,
            REG_QUEUE_NUM => self.queue_num as u64,
            REG_QUEUE_READY => u64::from(self.queue_ready),
            REG_QUEUE_NOTIFY => self.queue_notify as u64,
            REG_INTERRUPT_STATUS => self.interrupt_status as u64,
            REG_INTERRUPT_ENABLE => u64::from(self.interrupt_enable),
            REG_CONFIG_LOW => (self.capacity_sectors & 0xFFFF_FFFF) as u64,
            REG_CONFIG_HIGH => ((self.capacity_sectors >> 32) & 0xFFFF_FFFF) as u64,
            _ => {
                return Err(format!(
                    "virtio-blk read at offset 0x{:x}: unsupported",
                    offset
                ))
            }
        };
        if size == 1 {
            Ok(val & 0xFF)
        } else if size == 2 {
            Ok(val & 0xFFFF)
        } else {
            Ok(val)
        }
    }

    /// Tulis register MMIO.
    pub fn mmio_write(&mut self, addr: u64, size: u8, val: u64) -> Result<(), String> {
        let offset = addr - self.base_addr;
        let val32 = val as u32;

        match offset {
            REG_HOST_FEATURES_SEL => {
                self.host_features_sel = val32;
                Ok(())
            }
            REG_GUEST_FEATURES => {
                self.guest_features = val32;
                Ok(())
            }
            REG_GUEST_FEATURES_SEL => {
                self.guest_features_sel = val32;
                Ok(())
            }
            REG_QUEUE_NUM => {
                self.queue_num = val32 as u16;
                Ok(())
            }
            REG_QUEUE_READY => {
                self.queue_ready = val != 0;
                Ok(())
            }
            REG_QUEUE_NOTIFY => {
                self.queue_notify = val32 as u16;
                Ok(())
            }
            REG_INTERRUPT_ENABLE => {
                self.interrupt_enable = val != 0;
                Ok(())
            }
            REG_INTERRUPT_STATUS => {
                // Driver writes 1 to clear interrupt.
                if val & 1 == 1 {
                    self.interrupt_status &= !1;
                }
                Ok(())
            }
            _ => Err(format!(
                "virtio-blk write at offset 0x{:x}: unsupported",
                offset
            )),
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mem::MemoryMap;
    use crate::mem::{MemoryPort, RamRegion, RegionKind};
    use mivon_core::intern::Symbol;

    fn mem_1mb() -> MemoryMap {
        let mut m = MemoryMap::new();
        let region =
            RamRegion::new(Symbol::intern("ram"), 0x0, 0x10_0000, RegionKind::Ram, true).unwrap();
        m.add(region).unwrap();
        m
    }

    #[test]
    fn virtio_blk_registers_readable() {
        let mut dev = VirtioBlk::new(0x1000, 1024);
        assert_eq!(dev.mmio_read(0x1000, 4).unwrap(), VIRTIO_MMIO_MAGIC as u64);
        assert_eq!(
            dev.mmio_read(0x1004, 4).unwrap(),
            VIRTIO_MMIO_VERSION as u64
        );
        assert_eq!(dev.mmio_read(0x1008, 4).unwrap(), VIRTIO_ID_BLOCK as u64);
        assert_eq!(dev.mmio_read(0x100C, 4).unwrap(), VIRTIO_VENDOR_ID as u64);
        assert_eq!(dev.mmio_read(0x1028, 4).unwrap(), QUEUE_SIZE as u64);
        assert_eq!(dev.mmio_read(0x1050, 4).unwrap(), 1024 as u64);
    }

    #[test]
    fn virtio_blk_guest_features_write() {
        let mut dev = VirtioBlk::new(0x1000, 1024);
        dev.mmio_write(0x1020, 4, 0x1).unwrap(); // guest features = 1
        assert_eq!(dev.mmio_read(0x1020, 4).unwrap(), 1);
    }

    #[test]
    fn virtio_blk_queue_ready() {
        let mut dev = VirtioBlk::new(0x1000, 1024);
        assert!(!dev.queue_ready);
        dev.mmio_write(0x1030, 4, 1).unwrap(); // queue ready = 1
        assert!(dev.queue_ready);
    }

    #[test]
    fn virtio_blk_interrupt() {
        let mut dev = VirtioBlk::new(0x1000, 1024);
        dev.mmio_write(0x1040, 4, 1).unwrap(); // interrupt enable = 1
        dev.interrupt_status |= 1; // simulate used ring update
        assert!(dev.interrupt_status & 1 != 0);
        // Clear interrupt.
        dev.mmio_write(0x103C, 4, 1).unwrap();
        assert_eq!(dev.interrupt_status & 1, 0);
    }

    #[test]
    fn virtio_blk_snapshot_roundtrip() {
        let mut dev = VirtioBlk::new(0x1000, 2048);
        dev.queue_ready = true;
        dev.interrupt_enable = true;
        dev.interrupt_status = 1;
        dev.reads = 100;
        dev.writes = 50;

        let blob = dev.snapshot_state().unwrap();
        let mut dev2 = VirtioBlk::new(0x1000, 1024);
        dev2.restore_state(&blob).unwrap();

        assert_eq!(dev2.capacity_sectors, 2048);
        assert!(dev2.queue_ready);
        assert!(dev2.interrupt_enable);
        assert_eq!(dev2.interrupt_status, 1);
        assert_eq!(dev2.reads, 100);
        assert_eq!(dev2.writes, 50);
    }

    #[test]
    fn virtio_blk_process_notify_read() -> Result<(), String> {
        let mut mem = mem_1mb();
        // Setup virtqueue di guest memory.
        // desc table @ 0x1000, avail @ 0x1080, used @ 0x10A0
        // desc[0]: addr=0x2000, len=512, flags=0 (read), next=0
        mem.write(0x1000, 8, 0x2000).map_err(|e| e.reason)?; // addr low
        mem.write(0x1008, 8, 0x0).map_err(|e| e.reason)?; // addr high
        mem.write(0x1010, 4, 512).map_err(|e| e.reason)?; // len
        mem.write(0x1014, 2, 0).map_err(|e| e.reason)?; // flags
        mem.write(0x1016, 2, 0).map_err(|e| e.reason)?; // next
                                                        // avail ring: flags=0, idx=1, ring[0]=0
        mem.write(0x1080, 2, 0).map_err(|e| e.reason)?; // flags
        mem.write(0x1082, 2, 1).map_err(|e| e.reason)?; // idx
        mem.write(0x1084, 2, 0).map_err(|e| e.reason)?; // ring[0] = desc_idx 0
                                                        // used ring: flags=0, idx=0
        mem.write(0x10A0, 2, 0).map_err(|e| e.reason)?; // flags
        mem.write(0x10A2, 2, 0).map_err(|e| e.reason)?; // idx
                                                        // Data buffer @ 0x2000 (isi akan ditimpa oleh read)
        mem.write(0x2000, 8, 0xAA).map_err(|e| e.reason)?;

        let mut dev = VirtioBlk::new(0x10000, 1024);
        dev.vq_desc_addr = 0x1000;
        dev.vq_avail_addr = 0x1080;
        dev.vq_used_addr = 0x10A0;
        dev.queue_ready = true;
        dev.queue_notify = 0;
        dev.notify_pending = true;

        // Tanpa image file, read = nol. Hanya cek used ring diupdate.
        let result = dev.process_notify(0, &mut mem);
        assert!(result.is_ok());

        // Used ring idx harus diupdate ke 1.
        let used_idx = mem.read(0x10A2, 2).map_err(|e| e.reason)?;
        assert_eq!(used_idx, 1);

        // Used ring[0].id = desc_idx = 0.
        let used_id = mem.read(0x10A4, 4).map_err(|e| e.reason)?;
        assert_eq!(used_id, 0);

        Ok(())
    }
}
