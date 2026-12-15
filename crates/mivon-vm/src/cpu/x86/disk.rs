//! FileDisk & baca disk/CD untuk X86Cpu.
//! Disk backend dari file mentah (ISO / image). `lba` = sektor 512-byte.

use std::io::{Read, Seek, SeekFrom};

use super::{CpuFault, FLAG_PF, FLAG_SF, FLAG_ZF, X86Cpu};
use crate::mem::MemoryPort;

/// Backend disk untuk INT 13h (ISO mentah / image).
pub trait X86Disk {
    /// Baca `count` sektor (512-byte unit, HDD) mulai `lba`.
    fn read(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), String>;
    fn total_sectors(&self) -> u64;
    /// Baca byte mentah mulai offset byte file (dipakai CD 2048-byte sector:
    /// INT 13h AH=42/AH=4B dengan drive CD → LBA dalam blok 2048).
    fn read_bytes(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), String>;
}

/// Disk backend dari file mentah (ISO / image). `lba` = sektor 512-byte.
pub struct FileDisk {
    file: std::fs::File,
    len: u64,
}

impl FileDisk {
    pub fn open(path: &str) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| format!("{}: {}", path, e))?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        Ok(Self { file, len })
    }
}

impl X86Disk for FileDisk {
    fn read(&mut self, lba: u64, count: u16, buf: &mut [u8]) -> Result<(), String> {
        let need = lba
            .checked_mul(512)
            .and_then(|o| o.checked_add((count as u64) * 512));
        let Some(need) = need else {
            return Err("overflow".into());
        };
        if need > self.len {
            buf.fill(0);
            let avail = self.len.saturating_sub(lba * 512);
            let n = (avail / 512) as u16 * 512;
            if n == 0 {
                return Ok(());
            }
            self.file
                .seek(SeekFrom::Start(lba * 512))
                .map_err(|e| e.to_string())?;
            self.file
                .read_exact(&mut buf[..n as usize])
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        self.file
            .seek(SeekFrom::Start(lba * 512))
            .map_err(|e| e.to_string())?;
        self.file.read_exact(buf).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn total_sectors(&self) -> u64 {
        self.len / 512
    }

    fn read_bytes(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), String> {
        if offset >= self.len {
            buf.fill(0);
            return Ok(());
        }
        let avail = self.len.saturating_sub(offset) as usize;
        let n = avail.min(buf.len());
        self.file
            .seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        self.file
            .read_exact(&mut buf[..n])
            .map_err(|e| e.to_string())?;
        buf[n..].fill(0);
        Ok(())
    }
}

impl X86Cpu {
    /// Baca sektor disk untuk INT 13h (dl = drive, CHS→LBA handled di caller).
    pub(crate) fn read_disk(
        &mut self,
        lba: u64,
        count: u16,
        buf: &mut [u8],
    ) -> Result<(), String> {
        let mut disk = self.disk.as_deref_mut().ok_or("disk tak tersedia")?;
        if self.cd_drive.is_some() {
            // Drive CD: INT 13h AH=42/AH=4B baca dalam blok 2048-byte.
            disk.read_bytes(lba * 2048, buf)
        } else {
            disk.read(lba, count, buf)
        }
    }

    pub(crate) fn is_cd_drive(&self, dl: u8) -> bool {
        self.cd_drive == Some(dl)
    }

    pub(crate) fn read_cd_blocks(
        &mut self,
        lba: u64,
        count: u16,
        buf: &mut [u8],
    ) -> Result<(), String> {
        let mut disk = self.disk.as_deref_mut().ok_or("disk tak tersedia")?;
        disk.read_bytes(lba * 2048, buf)
    }

    /// Muat boot sector ke 0x0000:0x7C00.
    pub fn load_boot_sector(
        &mut self,
        mem: &mut dyn MemoryPort,
        data: &[u8],
    ) -> Result<(), CpuFault> {
        self.write8(mem, 0x0000, 0x7c00, 0)?; // pastikan region ada
        for (i, b) in data.iter().take(512).enumerate() {
            self.write8(mem, 0x0000, 0x7c00 + i as u32, *b)?;
        }
        self.cs = 0x0000;
        self.ip = 0x7c00;
        self.ds = 0x0000;
        self.es = 0x0000;
        self.ss = 0x0000;
        self.sp_set(0x7c00);
        Ok(())
    }

    /// Muat boot image ISO (cdboot/GRUB) ke 0x0000:0x7C00 seperti BIOS CD.
    pub fn load_boot_image(
        &mut self,
        mem: &mut dyn MemoryPort,
        data: &[u8],
        drive: u8,
    ) -> Result<(), CpuFault> {
        let cap = (0x9FC00 - 0x7C00).min(data.len());
        self.write8(mem, 0x0000, 0x7c00, 0)?;
        #[allow(clippy::needless_range_loop)]
        for i in 0..cap {
            self.write8(mem, 0x0000, 0x7c00 + i as u32, data[i])?;
        }
        self.cs = 0x0000;
        self.ip = 0x7c00;
        self.ds = 0x0000;
        self.es = 0x0000;
        self.ss = 0x0000;
        self.sp_set(0x7c00);
        self.dl_set(drive);
        self.cd_drive = Some(drive);
        Ok(())
    }
}
