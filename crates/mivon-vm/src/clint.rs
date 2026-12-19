//! CLINT - Core Local Interrupter
//! CLINT (Core Local Interrupter) — RISC-V timer dan mode interrupt.
//!
//! CLINT menyediakan:
//!   - MTIME: 64-bit mtime register (wall-clock timer).
//!   - MTIMECMP: per-hart timer compare register.
//!   - MSIP: per-hart machine software interrupt pending.
//!
//! Memory map (RISC-V CLINT spec):
//!   0x0000 - 0x0FFF: MSIP (per-hart 4 bytes, hart_id * 4)
//!   0x1000 - 0x3FFF: reserved
//!   0x4000 - 0x7FFF: MTIMECMP (per-hart 8 bytes, hart_id * 8)
//!   0xBFF8 - 0xBFFF: MTIME (64-bit)
//!   0xBFFC - 0xBFFF: MTIMEH (high 32 bits)

use std::collections::HashMap;

/// Versi blob state CLINT (bump bila layout berubah).
const CLINT_SNAPSHOT_VER: u8 = 1;

/// CLINT controller.
pub struct Clint {
    /// MSIP (Machine Software Interrupt Pending) per hart.
    msip: HashMap<u64, u32>,
    /// MTIMECMP (Machine Timer Compare) per hart.
    mtimecmp: HashMap<u64, u64>,
    /// MTIME (Machine Time) — 64-bit wall-clock.
    mtime: u64,
    /// Base address CLINT.
    base_addr: u64,
    /// Jumlah maksimal hart.
    max_harts: u64,
}

impl Clint {
    /// Buat CLINT baru.
    pub fn new(base_addr: u64, max_harts: u64) -> Self {
        Self {
            msip: HashMap::new(),
            mtimecmp: HashMap::new(),
            mtime: 0,
            base_addr,
            max_harts,
        }
    }

    /// Set MSIP bit untuk hart tertentu.
    pub fn set_msip(&mut self, hart_id: u64, pending: bool) {
        if hart_id < self.max_harts {
            self.msip.insert(hart_id, if pending { 1 } else { 0 });
        }
    }

    /// Set MTIMECMP untuk hart tertentu.
    pub fn set_mtimecmp(&mut self, hart_id: u64, value: u64) {
        if hart_id < self.max_harts {
            self.mtimecmp.insert(hart_id, value);
        }
    }

    /// Set MTIME (wall-clock time).
    pub fn set_mtime(&mut self, value: u64) {
        self.mtime = value;
    }

    /// Inkrement MTIME sejumlah delta.
    pub fn advance_mtime(&mut self, delta: u64) {
        self.mtime = self.mtime.wrapping_add(delta);
    }

    /// Cek apakah MTIME >= MTIMECMP untuk hart tertentu (timer interrupt pending).
    pub fn timer_pending(&self, hart_id: u64) -> bool {
        self.mtimecmp
            .get(&hart_id)
            .map_or(false, |&cmp| self.mtime >= cmp)
    }

    /// Cek apakah MSIP pending untuk hart tertentu.
    pub fn msip_pending(&self, hart_id: u64) -> bool {
        self.msip.get(&hart_id).copied().unwrap_or(0) == 1
    }

    /// Baca register CLINT pada alamat tertentu.
    pub fn read(&mut self, addr: u64, _size: u8) -> Result<u64, String> {
        let offset = addr - self.base_addr;

        // MSIP: 0x0000 - 0x0FFF, per-hart 4 bytes.
        if offset < 0x1000 {
            let hart_id = offset / 4;
            if hart_id < self.max_harts {
                return Ok(self.msip.get(&hart_id).copied().unwrap_or(0) as u64);
            }
            return Err(format!("CLINT hart id {} out of range", hart_id));
        }

        // MTIMECMP: 0x4000 - 0x7FFF, per-hart 8 bytes.
        if offset >= 0x4000 && offset < 0x8000 {
            let hart_id = (offset - 0x4000) / 8;
            let low_offset = (offset - 0x4000) % 8;
            if hart_id < self.max_harts {
                let val = self.mtimecmp.get(&hart_id).copied().unwrap_or(0);
                if low_offset == 0 {
                    return Ok(val & 0xFFFF_FFFF);
                } else {
                    return Ok((val >> 32) & 0xFFFF_FFFF);
                }
            }
            return Err(format!("CLINT hart id {} out of range", hart_id));
        }

        // MTIME: 0xBFF8 - 0xBFFF (low 32 bits).
        if offset == 0xBFF8 || offset == 0xBFFC {
            if offset == 0xBFF8 {
                return Ok(self.mtime & 0xFFFF_FFFF);
            } else {
                return Ok((self.mtime >> 32) & 0xFFFF_FFFF);
            }
        }

        Err(format!(
            "CLINT read at offset 0x{:x}: unsupported register",
            offset
        ))
    }

    /// Tulis register CLINT pada alamat tertentu.
    pub fn write(&mut self, addr: u64, _size: u8, val: u64) -> Result<(), String> {
        let offset = addr - self.base_addr;

        // MSIP: write.
        if offset < 0x1000 {
            let hart_id = offset / 4;
            if hart_id < self.max_harts {
                self.msip.insert(hart_id, val as u32 & 1);
                return Ok(());
            }
            return Err(format!("CLINT hart id {} out of range", hart_id));
        }

        // MTIMECMP: write.
        if offset >= 0x4000 && offset < 0x8000 {
            let hart_id = (offset - 0x4000) / 8;
            let low_offset = (offset - 0x4000) % 8;
            if hart_id < self.max_harts {
                let old = self.mtimecmp.get(&hart_id).copied().unwrap_or(0);
                let merged = if low_offset == 0 {
                    (old & 0xFFFF_FFFF_0000_0000) | (val & 0xFFFF_FFFF)
                } else {
                    (old & 0x0000_0000_FFFF_FFFF) | ((val & 0xFFFF_FFFF) << 32)
                };
                self.mtimecmp.insert(hart_id, merged);
                return Ok(());
            }
            return Err(format!("CLINT hart id {} out of range", hart_id));
        }

        // MTIME: write.
        if offset == 0xBFF8 || offset == 0xBFFC {
            if offset == 0xBFF8 {
                self.mtime = (self.mtime & 0xFFFF_FFFF_0000_0000) | (val & 0xFFFF_FFFF);
            } else {
                self.mtime = (self.mtime & 0x0000_0000_FFFF_FFFF) | ((val & 0xFFFF_FFFF) << 32);
            }
            return Ok(());
        }

        Err(format!(
            "CLINT write at offset 0x{:x}: unsupported register",
            offset
        ))
    }

    /// Base address CLINT.
    pub fn base_addr(&self) -> u64 {
        self.base_addr
    }

    /// MTIME saat ini.
    pub fn mtime(&self) -> u64 {
        self.mtime
    }

    /// Serialisasi state CLINT (mtime + msip/mtimecmp per hart).
    pub fn snapshot_state(&self) -> Vec<u8> {
        let mut w = crate::snapshot::Writer::new();
        w.u8(CLINT_SNAPSHOT_VER);
        w.u64(self.max_harts);
        w.u64(self.mtime);
        for hart in 0..self.max_harts {
            w.u32(self.msip.get(&hart).copied().unwrap_or(0));
            w.u64(self.mtimecmp.get(&hart).copied().unwrap_or(0));
        }
        w.buf
    }

    /// Restore state hasil [`Clint::snapshot_state`]; jumlah hart harus cocok.
    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        use crate::snapshot::Reader;
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != CLINT_SNAPSHOT_VER {
            return Err(format!(
                "clint snapshot: versi {} (didukung {})",
                ver, CLINT_SNAPSHOT_VER
            ));
        }
        let harts = r.u64()?;
        if harts != self.max_harts {
            return Err(format!(
                "clint snapshot: max_harts {} ≠ {}",
                harts, self.max_harts
            ));
        }
        let mtime = r.u64()?;
        let mut msip = HashMap::new();
        let mut mtimecmp = HashMap::new();
        for hart in 0..harts {
            msip.insert(hart, r.u32()?);
            mtimecmp.insert(hart, r.u64()?);
        }
        if !r.done() {
            return Err("clint snapshot: byte sisa setelah state".into());
        }
        self.mtime = mtime;
        self.msip = msip;
        self.mtimecmp = mtimecmp;
        Ok(())
    }
}

impl Default for Clint {
    fn default() -> Self {
        Self::new(0x0200_0000, 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clint_msip_and_mtimecmp() {
        let mut clint = Clint::new(0x0200_0000, 8);

        // Set MSIP hart 0 = 1.
        clint.set_msip(0, true);
        assert!(clint.msip_pending(0));

        // Set MTIMECMP hart 0 = 1000.
        clint.set_mtimecmp(0, 1000);
        assert!(!clint.timer_pending(0)); // mtime = 0 < 1000.

        // Advance MTIME ke 2000.
        clint.set_mtime(2000);
        assert!(clint.timer_pending(0)); // mtime = 2000 >= 1000.
    }

    #[test]
    fn clint_read_write_mtime() {
        let mut clint = Clint::new(0x0200_0000, 8);

        // Write MTIME low = 0x12345678.
        clint.write(0x0200_BFF8, 4, 0x12345678).unwrap();
        // Write MTIME high = 0xABCD.
        clint.write(0x0200_BFFC, 4, 0xABCD).unwrap();

        // Read MTIME low.
        let low = clint.read(0x0200_BFF8, 4).unwrap();
        assert_eq!(low, 0x12345678);

        // Read MTIME high.
        let high = clint.read(0x0200_BFFC, 4).unwrap();
        assert_eq!(high, 0xABCD);

        // Full MTIME.
        let full = clint.mtime();
        assert_eq!(full, 0xABCD_12345678);
    }

    #[test]
    fn clint_snapshot_roundtrip() {
        let mut clint = Clint::new(0x0200_0000, 2);
        clint.set_msip(0, true);
        clint.set_mtimecmp(0, 500);
        clint.set_mtime(700);
        let blob = clint.snapshot_state();

        let mut back = Clint::new(0x0200_0000, 2);
        back.restore_state(&blob).unwrap();
        assert_eq!(back.mtime(), 700);
        assert!(back.msip_pending(0));
        assert!(!back.msip_pending(1));
        assert!(back.timer_pending(0));
        // Dimensi hart beda → error jelas.
        let mut other = Clint::new(0x0200_0000, 4);
        assert!(other
            .restore_state(&blob)
            .unwrap_err()
            .contains("max_harts"));
    }
}
