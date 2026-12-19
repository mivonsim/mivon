//! Block Device - emulasi disk
//! Block Device — emulasi disk untuk OS boot.
//!
//! Mendukung membaca berkas disk image (raw format) dan menyajikannya
//! sebagai block device yang dapat diakses oleh guest OS melalui MMIO
//! register sederhana.
//!
//! Register block device (offset dari base address):
//!   0x00: SECTOR_L (low 32 bits of sector address)
//!   0x04: SECTOR_H (high 32 bits)
//!   0x08: SECTOR_COUNT (jumlah sector yang akan dibaca/ditulis)
//!   0x0C: DATA_BUFFER (data register, 4 bytes per access)
//!   0x10: CMD (0=read, 1=write, 2=flush)
//!   0x14: STATUS (0=idle, 1=busy, 2=error, 3=done)
//!   0x18: IRQ_ENABLE (0=disable, 1=enable)
//!   0x1C: IRQ_STATUS (read: pending, write 1=clear)

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};

/// Sektor ukuran standar (512 bytes).
pub const SECTOR_SIZE: u64 = 512;

/// Versi blob state block device (bump bila layout berubah).
const BLOCK_SNAPSHOT_VER: u8 = 1;

/// Block device command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockCmd {
    Read = 0,
    Write = 1,
    Flush = 2,
}

/// Block device status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockStatus {
    Idle = 0,
    Busy = 1,
    Error = 2,
    Done = 3,
}

/// Block device emulator.
pub struct BlockDevice {
    /// Image file (opsional — untuk mode tanpa file, semua nol).
    image: Option<File>,
    /// Ukuran total disk dalam byte.
    disk_size: u64,
    /// Register: sector address low.
    sector_l: u32,
    /// Register: sector address high.
    sector_h: u32,
    /// Register: sector count.
    sector_count: u32,
    /// Register: data buffer offset (untuk multi-sector access).
    data_offset: u32,
    /// Register: command.
    cmd: BlockCmd,
    /// Register: status.
    status: BlockStatus,
    /// Register: IRQ enable.
    irq_enable: bool,
    /// Register: IRQ status (pending).
    irq_pending: bool,
    /// Base address.
    base_addr: u64,
    /// Data buffer cache (untuk membaca sector dari file).
    data_buffer: Vec<u8>,
    /// Jumlah sektor yang berhasil dibaca (command Read).
    sectors_read: u64,
    /// Jumlah sektor yang berhasil ditulis (command Write ke image).
    sectors_written: u64,
}

impl BlockDevice {
    /// Buat block device baru tanpa disk image (semua nol).
    pub fn new(base_addr: u64, disk_size: u64) -> Self {
        Self {
            image: None,
            disk_size,
            sector_l: 0,
            sector_h: 0,
            sector_count: 0,
            data_offset: 0,
            cmd: BlockCmd::Read,
            status: BlockStatus::Idle,
            irq_enable: false,
            irq_pending: false,
            base_addr,
            data_buffer: vec![0u8; SECTOR_SIZE as usize],
            sectors_read: 0,
            sectors_written: 0,
        }
    }

    /// Buat block device dengan disk image file.
    pub fn with_image(base_addr: u64, image_path: &str) -> Result<Self, String> {
        // Buka read+write agar command Write benar-benar bisa menulis image.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(image_path)
            .map_err(|e| format!("cannot open disk image '{}': {}", image_path, e))?;
        let disk_size = file
            .metadata()
            .map_err(|e| format!("cannot stat disk image: {}", e))?
            .len();

        Ok(Self {
            image: Some(file),
            disk_size,
            sector_l: 0,
            sector_h: 0,
            sector_count: 0,
            data_offset: 0,
            cmd: BlockCmd::Read,
            status: BlockStatus::Idle,
            irq_enable: false,
            irq_pending: false,
            base_addr,
            data_buffer: vec![0u8; SECTOR_SIZE as usize],
            sectors_read: 0,
            sectors_written: 0,
        })
    }

    /// Baca satu sector dari disk image.
    fn read_sector(&mut self, sector: u64) -> Result<Vec<u8>, String> {
        let offset = sector * SECTOR_SIZE;
        if offset >= self.disk_size {
            return Ok(vec![0u8; SECTOR_SIZE as usize]); // Baca di luar disk = nol.
        }

        if let Some(ref mut file) = self.image {
            file.seek(SeekFrom::Start(offset))
                .map_err(|e| format!("disk seek: {}", e))?;
            let mut buf = vec![0u8; SECTOR_SIZE as usize];
            let n = file
                .read(&mut buf)
                .map_err(|e| format!("disk read: {}", e))?;
            // Pad dengan nol jika baca kurang dari satu sector penuh.
            if n < SECTOR_SIZE as usize {
                buf[n..].fill(0);
            }
            Ok(buf)
        } else {
            Ok(vec![0u8; SECTOR_SIZE as usize])
        }
    }

    /// Tulis satu sector ke disk image (hanya jika file tersedia).
    fn write_sector(&mut self, sector: u64, data: &[u8]) -> Result<(), String> {
        if let Some(ref mut file) = self.image {
            let offset = sector * SECTOR_SIZE;
            file.seek(SeekFrom::Start(offset))
                .map_err(|e| format!("disk seek: {}", e))?;
            file.write_all(data)
                .map_err(|e| format!("disk write: {}", e))?;
        }
        // Jika tidak ada file, tulis diabaikan (read-only mode).
        Ok(())
    }

    /// Eksekusi command yang sedang aktif.
    fn execute_cmd(&mut self) -> Result<(), String> {
        match self.cmd {
            BlockCmd::Read => {
                let sector = ((self.sector_h as u64) << 32) | (self.sector_l as u64);
                let count = self.sector_count as u64;
                if sector + count > self.disk_size / SECTOR_SIZE {
                    self.status = BlockStatus::Error;
                    return Err("block device: sector out of range".into());
                }
                // Baca sector pertama ke buffer.
                let data = self.read_sector(sector)?;
                self.data_buffer = data;
                self.data_offset = 0;
                self.sectors_read = self.sectors_read.saturating_add(1);
                self.status = BlockStatus::Done;
                if self.irq_enable {
                    self.irq_pending = true;
                }
            }
            BlockCmd::Write => {
                // Tulis isi data buffer ke sector pertama (bila ada image).
                let sector = ((self.sector_h as u64) << 32) | (self.sector_l as u64);
                if sector >= self.disk_size / SECTOR_SIZE {
                    self.status = BlockStatus::Error;
                    return Err("block device: sector out of range".into());
                }
                if self.image.is_some() {
                    let data = self.data_buffer.clone();
                    self.write_sector(sector, &data)?;
                    self.sectors_written = self.sectors_written.saturating_add(1);
                }
                self.data_offset = 0;
                self.status = BlockStatus::Done;
                if self.irq_enable {
                    self.irq_pending = true;
                }
            }
            BlockCmd::Flush => {
                self.status = BlockStatus::Done;
                if self.irq_enable {
                    self.irq_pending = true;
                }
            }
        }
        Ok(())
    }

    /// Baca register block device.
    pub fn read(&mut self, addr: u64, _size: u8) -> Result<u64, String> {
        let offset = addr - self.base_addr;

        match offset {
            0x00 => Ok(self.sector_l as u64),
            0x04 => Ok(self.sector_h as u64),
            0x08 => Ok(self.sector_count as u64),
            0x0C => {
                // Data buffer: baca 4 bytes dari data_buffer pada data_offset.
                let offset = self.data_offset as usize;
                if offset + 4 <= self.data_buffer.len() {
                    let val = u32::from_le_bytes([
                        self.data_buffer[offset],
                        self.data_buffer[offset + 1],
                        self.data_buffer[offset + 2],
                        self.data_buffer[offset + 3],
                    ]) as u64;
                    self.data_offset += 4;
                    Ok(val)
                } else {
                    Ok(0)
                }
            }
            0x10 => Ok(self.cmd as u64),
            0x14 => Ok(self.status as u64),
            0x18 => Ok(if self.irq_enable { 1 } else { 0 }),
            0x1C => Ok(if self.irq_pending { 1 } else { 0 }),
            _ => Err(format!(
                "block device read at offset 0x{:x}: unsupported",
                offset
            )),
        }
    }

    /// Tulis register block device.
    pub fn write(&mut self, addr: u64, _size: u8, val: u64) -> Result<(), String> {
        let offset = addr - self.base_addr;

        match offset {
            0x00 => {
                self.sector_l = val as u32;
                Ok(())
            }
            0x04 => {
                self.sector_h = val as u32;
                Ok(())
            }
            0x08 => {
                self.sector_count = val as u32;
                Ok(())
            }
            0x0C => {
                // Data buffer: tulis 4 bytes ke data_buffer.
                let offset = self.data_offset as usize;
                if offset + 4 <= self.data_buffer.len() {
                    self.data_buffer[offset] = val as u8;
                    self.data_buffer[offset + 1] = (val >> 8) as u8;
                    self.data_buffer[offset + 2] = (val >> 16) as u8;
                    self.data_buffer[offset + 3] = (val >> 24) as u8;
                    self.data_offset += 4;
                }
                Ok(())
            }
            0x10 => {
                self.cmd = match val {
                    0 => BlockCmd::Read,
                    1 => BlockCmd::Write,
                    2 => BlockCmd::Flush,
                    _ => return Err(format!("block device: invalid command {}", val)),
                };
                Ok(())
            }
            0x14 => {
                // Status: write tidak berarti apa-apa (read-only).
                Ok(())
            }
            0x18 => {
                self.irq_enable = val != 0;
                Ok(())
            }
            0x1C => {
                // IRQ status: write 1 untuk clear.
                if val & 1 == 1 {
                    self.irq_pending = false;
                }
                Ok(())
            }
            _ => Err(format!(
                "block device write at offset 0x{:x}: unsupported",
                offset
            )),
        }
    }

    /// Trigger eksekusi command (dipanggil setelah SECTOR_COUNT dan DATA_BUFFER diisi).
    pub fn trigger_cmd(&mut self) -> Result<(), String> {
        self.status = BlockStatus::Busy;
        let result = self.execute_cmd();
        if result.is_err() {
            self.status = BlockStatus::Error;
        }
        result
    }

    /// Clear IRQ pending.
    pub fn clear_irq(&mut self) {
        self.irq_pending = false;
    }

    /// Cek apakah IRQ pending.
    pub fn irq_pending(&self) -> bool {
        self.irq_pending
    }

    /// IRQ sedang di-assert ke CPU (pending + enable).
    pub fn irq_asserted(&self) -> bool {
        self.irq_pending && self.irq_enable
    }

    /// Status device saat ini.
    pub fn status(&self) -> BlockStatus {
        self.status
    }

    /// Alamat sektor aktif (SECTOR_H:SECTOR_L).
    pub fn sector_address(&self) -> u64 {
        ((self.sector_h as u64) << 32) | self.sector_l as u64
    }

    /// Jumlah sektor pada operasi terakhir.
    pub fn sector_count(&self) -> u32 {
        self.sector_count
    }

    /// Base address.
    pub fn base_addr(&self) -> u64 {
        self.base_addr
    }

    /// Ukuran disk.
    pub fn disk_size(&self) -> u64 {
        self.disk_size
    }

    /// Jumlah sektor yang berhasil dibaca sejak reset.
    pub fn sectors_read(&self) -> u64 {
        self.sectors_read
    }

    /// Jumlah sektor yang berhasil ditulis ke image sejak reset.
    pub fn sectors_written(&self) -> u64 {
        self.sectors_written
    }

    /// Serialisasi state register + data buffer + statistik sektor.
    /// Image file (host config) tidak ikut — dipertahankan saat restore.
    pub fn snapshot_state(&self) -> Vec<u8> {
        let mut w = crate::snapshot::Writer::new();
        w.u8(BLOCK_SNAPSHOT_VER);
        w.u64(self.disk_size);
        w.u32(self.sector_l);
        w.u32(self.sector_h);
        w.u32(self.sector_count);
        w.u32(self.data_offset);
        w.u8(self.cmd as u8);
        w.u8(self.status as u8);
        w.u8(u8::from(self.irq_enable));
        w.u8(u8::from(self.irq_pending));
        w.blob(&self.data_buffer);
        w.u64(self.sectors_read);
        w.u64(self.sectors_written);
        w.buf
    }

    /// Restore state hasil [`BlockDevice::snapshot_state`]; ukuran disk harus
    /// cocok dengan image yang sedang terpasang.
    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        use crate::snapshot::Reader;
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != BLOCK_SNAPSHOT_VER {
            return Err(format!(
                "block snapshot: versi {} (didukung {})",
                ver, BLOCK_SNAPSHOT_VER
            ));
        }
        let disk_size = r.u64()?;
        if disk_size != self.disk_size {
            return Err(format!(
                "block snapshot: ukuran disk {} ≠ {} (cek image storage)",
                disk_size, self.disk_size
            ));
        }
        let sector_l = r.u32()?;
        let sector_h = r.u32()?;
        let sector_count = r.u32()?;
        let data_offset = r.u32()?;
        let cmd = match r.u8()? {
            0 => BlockCmd::Read,
            1 => BlockCmd::Write,
            2 => BlockCmd::Flush,
            v => return Err(format!("block snapshot: command tidak dikenal {}", v)),
        };
        let status = match r.u8()? {
            0 => BlockStatus::Idle,
            1 => BlockStatus::Busy,
            2 => BlockStatus::Error,
            3 => BlockStatus::Done,
            v => return Err(format!("block snapshot: status tidak dikenal {}", v)),
        };
        let irq_enable = r.u8()? != 0;
        let irq_pending = r.u8()? != 0;
        let data_buffer = r.blob()?.to_vec();
        let sectors_read = r.u64()?;
        let sectors_written = r.u64()?;
        if !r.done() {
            return Err("block snapshot: byte sisa setelah state".into());
        }
        self.sector_l = sector_l;
        self.sector_h = sector_h;
        self.sector_count = sector_count;
        self.data_offset = data_offset;
        self.cmd = cmd;
        self.status = status;
        self.irq_enable = irq_enable;
        self.irq_pending = irq_pending;
        self.data_buffer = data_buffer;
        self.sectors_read = sectors_read;
        self.sectors_written = sectors_written;
        Ok(())
    }
}

impl Default for BlockDevice {
    fn default() -> Self {
        Self::new(0x1001_0000, 0x1000_0000) // 16MB default disk
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::Path;

    #[test]
    fn block_read_write_registers() {
        let mut dev = BlockDevice::new(0x1001_0000, 0x1000_0000);

        // Tulis sector address.
        dev.write(0x1001_0000, 4, 5).unwrap(); // SECTOR_L = 5
        dev.write(0x1001_0004, 4, 0).unwrap(); // SECTOR_H = 0
        dev.write(0x1001_0008, 4, 1).unwrap(); // SECTOR_COUNT = 1

        // Baca kembali.
        assert_eq!(dev.read(0x1001_0000, 4).unwrap(), 5);
        assert_eq!(dev.read(0x1001_0004, 4).unwrap(), 0);
        assert_eq!(dev.read(0x1001_0008, 4).unwrap(), 1);
    }

    #[test]
    fn block_cmd_read_sector() {
        // Buat disk image sementara dengan data tes.
        let dir = std::env::temp_dir().join(format!("mivon_block_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img_path = dir.join("disk.img");
        let mut file = std::fs::File::create(&img_path).unwrap();
        // Tulis pattern di sector 0.
        let mut sector_data = [0u8; 512];
        sector_data[0] = 0xAA;
        sector_data[1] = 0xBB;
        file.write_all(&sector_data).unwrap();
        drop(file);

        let mut dev = BlockDevice::with_image(0x1001_0000, img_path.to_str().unwrap()).unwrap();
        assert_eq!(dev.disk_size(), 512);

        // Set sector 0, count 1, command read.
        dev.write(0x1001_0000, 4, 0).unwrap(); // SECTOR_L = 0
        dev.write(0x1001_0008, 4, 1).unwrap(); // SECTOR_COUNT = 1
        dev.write(0x1001_0010, 4, 0).unwrap(); // CMD = Read
        dev.trigger_cmd().unwrap();

        // Baca data buffer.
        assert_eq!(dev.read(0x1001_000C, 4).unwrap(), 0x0000_BBAA); // Little-endian: AA BB 00 00

        // Bersihkan.
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn block_irq() {
        let mut dev = BlockDevice::new(0x1001_0000, 0x1000_0000);
        assert!(!dev.irq_pending());

        dev.write(0x1001_0018, 4, 1).unwrap(); // IRQ_ENABLE = 1
        dev.write(0x1001_0010, 4, 2).unwrap(); // CMD = Flush
        dev.trigger_cmd().unwrap();

        assert!(dev.irq_pending());

        dev.write(0x1001_001C, 4, 1).unwrap(); // Clear IRQ.
        assert!(!dev.irq_pending());
    }

    #[test]
    fn block_sector_stats_and_write_persist() {
        let dir = std::env::temp_dir().join(format!("mivon_block_rw_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img_path = dir.join("disk.img");
        std::fs::write(&img_path, vec![0u8; 1024]).unwrap();

        let mut dev = BlockDevice::with_image(0x1001_0000, img_path.to_str().unwrap()).unwrap();
        assert_eq!(dev.sectors_read(), 0);
        assert_eq!(dev.sectors_written(), 0);

        // Tulis 0x11223344 ke sector 1 lewat DATA_BUFFER + CMD Write.
        dev.write(0x1001_0000, 4, 1).unwrap();
        dev.write(0x1001_0008, 4, 1).unwrap();
        dev.write(0x1001_000C, 4, 0x1122_3344).unwrap();
        dev.write(0x1001_0010, 4, 1).unwrap();
        dev.trigger_cmd().unwrap();
        assert_eq!(dev.sectors_written(), 1);

        // Baca kembali sector 1 lewat CMD Read.
        dev.write(0x1001_0010, 4, 0).unwrap();
        dev.trigger_cmd().unwrap();
        assert_eq!(dev.sectors_read(), 1);
        assert_eq!(dev.read(0x1001_000C, 4).unwrap(), 0x1122_3344);
        // Trigger Read lagi agar data_offset kembali 0 sebelum snapshot.
        dev.trigger_cmd().unwrap();
        assert_eq!(dev.sectors_read(), 2);

        // State (register + statistik) ikut snapshot; ukuran disk harus cocok.
        let blob = dev.snapshot_state();
        let mut back = BlockDevice::new(0x1001_0000, 1024);
        back.restore_state(&blob).unwrap();
        assert_eq!(back.sectors_read(), 2);
        assert_eq!(back.sectors_written(), 1);
        assert_eq!(back.sector_address(), 1);
        assert_eq!(back.read(0x1001_000C, 4).unwrap(), 0x1122_3344);
        let mut wrong = BlockDevice::new(0x1001_0000, 2048);
        assert!(wrong
            .restore_state(&blob)
            .unwrap_err()
            .contains("ukuran disk"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
