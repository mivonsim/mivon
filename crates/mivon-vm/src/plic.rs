// PLIC - Platform Level Interrupt Controller
// PLIC (Platform Level Interrupt Controller) — RISC-V standard.
use std::collections::HashMap;

/// Versi blob state PLIC (bump bila layout berubah).
const PLIC_SNAPSHOT_VER: u8 = 1;
//
// PLIC mengelola interrupt dari multiple source (UART, block, timer, dll)
// dan route ke CPU target dengan priority dan threshold. Setiap CPU hart
// memiliki own threshold register; interrupt dengan priority di atas
// threshold akan trigger.
//
// Memory map (RISC-V PLIC spec):
//   0x0000_0000 - 0x0000_00FF: reserved
//   0x0000_0100 - 0x0000_01FF: source 1 priority
//   0x0000_0200 - 0x0000_02FF: source 2 priority
//   ...
//   0x0020_0000 - 0x0020_3FFF: source 1-1023 priority (4 bytes each)
//   0x0020_4000 - 0x0020_7FFF: pending bits (4 bytes each, read-only)
//   0x0020_1000 - 0x0020_1FFF: enable bits for hart 0 (4 bytes each)
//   0x0020_2000 - 0x0020_2FFF: enable bits for hart 1
//   0x0020_1000 - 0x0020_1FFF: context 0: claim/complete (0x0000)
//   0x0020_1000 - 0x0020_1FFF: context 0: priority threshold (0x0004)
//   0x0020_2000 - 0x0020_2FFF: context 1: claim/complete (0x0000)
//   0x0020_2000 - 0x0020_2FFF: context 1: priority threshold (0x0004)
pub struct Plic {
    /// Priority per source (index = source id).
    priorities: Vec<u32>,
    /// Pending bits per source.
    pending: Vec<bool>,
    /// Enable bits per hart per source.
    enable: HashMap<u64, Vec<bool>>, // hart_id -> vec of bool
    /// Priority threshold per hart context.
    threshold: HashMap<u64, u32>, // hart_id -> threshold
    /// Total interrupt yang telah diproses.
    total_interrupts: u64,
    /// Base address PLIC.
    base_addr: u64,
    /// Ukuran total PLIC region.
    size: u64,
    /// Jumlah source maksimal.
    max_sources: u64,
    /// Jumlah hart maksimal.
    max_harts: u64,
}

impl Plic {
    /// Buat PLIC baru dengan base address dan ukuran tertentu.
    pub fn new(base_addr: u64, size: u64, max_sources: u64, max_harts: u64) -> Self {
        // Source 0 adalah reserved (tidak ada interrupt 0).
        let priorities = vec![0u32; max_sources as usize];
        let pending = vec![false; max_sources as usize];
        let mut enable = HashMap::new();
        let mut threshold = HashMap::new();

        for hart in 0..max_harts {
            enable.insert(hart, vec![false; max_sources as usize]);
            threshold.insert(hart, 0u32);
        }

        Self {
            priorities,
            pending,
            enable,
            threshold,
            total_interrupts: 0,
            base_addr,
            size,
            max_sources,
            max_harts,
        }
    }

    /// Set priority untuk source tertentu.
    pub fn set_priority(&mut self, source_id: u64, priority: u32) -> Result<(), String> {
        if source_id == 0 || source_id >= self.max_sources {
            return Err(format!(
                "PLIC source id {} out of range (1-{})",
                source_id,
                self.max_sources - 1
            ));
        }
        self.priorities[source_id as usize] = priority;
        Ok(())
    }

    /// Set pending bit untuk source.
    pub fn set_pending(&mut self, source_id: u64, pending: bool) -> Result<(), String> {
        if source_id == 0 || source_id >= self.max_sources {
            return Err(format!(
                "PLIC source id {} out of range (1-{})",
                source_id,
                self.max_sources - 1
            ));
        }
        self.pending[source_id as usize] = pending;
        Ok(())
    }

    /// Set enable bit untuk source pada hart tertentu.
    pub fn set_enable(
        &mut self,
        hart_id: u64,
        source_id: u64,
        enabled: bool,
    ) -> Result<(), String> {
        if hart_id >= self.max_harts {
            return Err(format!("PLIC hart id {} out of range", hart_id));
        }
        if source_id == 0 || source_id >= self.max_sources {
            return Err(format!("PLIC source id {} out of range", source_id));
        }
        self.enable
            .get_mut(&hart_id)
            .ok_or_else(|| format!("hart {} not found", hart_id))?[source_id as usize] = enabled;
        Ok(())
    }

    /// Set priority threshold untuk hart context.
    pub fn set_threshold(&mut self, hart_id: u64, threshold: u32) -> Result<(), String> {
        if hart_id >= self.max_harts {
            return Err(format!("PLIC hart id {} out of range", hart_id));
        }
        self.threshold.insert(hart_id, threshold);
        Ok(())
    }

    /// Claim interrupt untuk hart tertentu — mengembalikan source id tertinggi
    /// prioritas yang pending dan enabled, atau 0 jika tidak ada.
    pub fn claim(&mut self, hart_id: u64) -> Result<u64, String> {
        if hart_id >= self.max_harts {
            return Err(format!("PLIC hart id {} out of range", hart_id));
        }

        let threshold = self.threshold.get(&hart_id).copied().unwrap_or(0);
        let enable = self.enable.get(&hart_id).unwrap();

        // Cari source dengan prioritas tertinggi yang pending dan enabled.
        let mut best_source: u64 = 0;
        let mut best_priority: u32 = 0;

        for source_id in 1..self.max_sources {
            if self.pending[source_id as usize]
                && enable[source_id as usize]
                && self.priorities[source_id as usize] > threshold
            {
                let priority = self.priorities[source_id as usize];
                if priority > best_priority {
                    best_priority = priority;
                    best_source = source_id;
                }
            }
        }

        if best_source > 0 {
            self.total_interrupts += 1;
        }
        Ok(best_source)
    }

    /// Complete interrupt — tandai selesai diproses.
    pub fn complete(&mut self, hart_id: u64, source_id: u64) -> Result<(), String> {
        if hart_id >= self.max_harts {
            return Err(format!("PLIC hart id {} out of range", hart_id));
        }
        if source_id == 0 || source_id >= self.max_sources {
            return Err(format!("PLIC source id {} out of range", source_id));
        }
        // Claim/complete: clear pending bit.
        self.pending[source_id as usize] = false;
        Ok(())
    }

    /// Baca register PLIC pada alamat tertentu.
    pub fn read(&mut self, addr: u64, _size: u8) -> Result<u64, String> {
        let offset = addr - self.base_addr;

        // Priority register: 0x0000_0100 + (source_id - 1) * 4
        if offset >= 0x100 && offset < 0x1000 {
            let source_id = ((offset - 0x100) / 4) + 1;
            if source_id < self.max_sources {
                return Ok(self.priorities[source_id as usize] as u64);
            }
        }

        // Pending register: 0x0020_4000 + (source_id / 32) * 4
        if offset >= 0x204000 && offset < 0x208000 {
            let word_offset = (offset - 0x204000) / 4;
            let mut val: u64 = 0;
            for i in 0..32 {
                let source_id = word_offset * 32 + i as u64;
                if source_id < self.max_sources && self.pending[source_id as usize] {
                    val |= 1u64 << i;
                }
            }
            return Ok(val);
        }

        // Enable register: 0x0020_1000 + hart_id * 0x100 + (source_id / 32) * 4
        if offset >= 0x201000 && offset < 0x202000 {
            let hart_id = (offset - 0x201000) / 0x100;
            let word_offset = ((offset - 0x201000) % 0x100) / 4;
            let mut val: u64 = 0;
            if let Some(enable) = self.enable.get(&hart_id) {
                for i in 0..32 {
                    let source_id = word_offset * 32 + i as u64;
                    if source_id < self.max_sources && enable[source_id as usize] {
                        val |= 1u64 << i;
                    }
                }
            }
            return Ok(val);
        }

        // Context 0: claim/complete at 0x201000, priority threshold at 0x201004
        // Context N: base + N * 0x1000
        if offset >= 0x201000 && offset < 0x202000 {
            let hart_id = (offset - 0x201000) / 0x1000;
            let reg_offset = (offset - 0x201000) % 0x1000;
            match reg_offset {
                0x0000 => {
                    // Claim register.
                    return self.claim(hart_id);
                }
                0x0004 => {
                    // Priority threshold register.
                    return Ok(self.threshold.get(&hart_id).copied().unwrap_or(0) as u64);
                }
                _ => {}
            }
        }

        Err(format!(
            "PLIC read at offset 0x{:x}: unsupported register",
            offset
        ))
    }

    /// Tulis register PLIC pada alamat tertentu.
    pub fn write(&mut self, addr: u64, _size: u8, val: u64) -> Result<(), String> {
        let offset = addr - self.base_addr;

        // Priority register.
        if offset >= 0x100 && offset < 0x1000 {
            let source_id = ((offset - 0x100) / 4) + 1;
            if source_id < self.max_sources {
                self.priorities[source_id as usize] = val as u32;
                return Ok(());
            }
        }

        // Enable register.
        if offset >= 0x201000 && offset < 0x202000 {
            let hart_id = (offset - 0x201000) / 0x100;
            let word_offset = ((offset - 0x201000) % 0x100) / 4;
            if let Some(enable) = self.enable.get_mut(&hart_id) {
                for i in 0..32 {
                    let source_id = word_offset * 32 + i as u64;
                    if source_id < self.max_sources {
                        enable[source_id as usize] = (val >> i) & 1 == 1;
                    }
                }
            }
            return Ok(());
        }

        // Context 0: priority threshold at 0x201004.
        if offset >= 0x201000 && offset < 0x202000 {
            let hart_id = (offset - 0x201000) / 0x1000;
            let reg_offset = (offset - 0x201000) % 0x1000;
            match reg_offset {
                0x0004 => {
                    // Priority threshold register.
                    self.threshold.insert(hart_id, val as u32);
                    return Ok(());
                }
                _ => {}
            }
        }

        Err(format!(
            "PLIC write at offset 0x{:x}: unsupported register",
            offset
        ))
    }

    /// Jumlah total interrupt yang telah diproses.
    /// Apakah ada source pending + enabled dengan prioritas di atas threshold
    /// hart ini (untuk memicu garis interrupt eksternal).
    pub fn any_pending(&self, hart_id: u64) -> bool {
        let threshold = self.threshold.get(&hart_id).copied().unwrap_or(0);
        let Some(enable) = self.enable.get(&hart_id) else {
            return false;
        };
        (1..self.max_sources as usize)
            .any(|s| self.pending[s] && enable[s] && self.priorities[s] > threshold)
    }

    pub fn total_interrupts(&self) -> u64 {
        self.total_interrupts
    }

    /// Base address PLIC.
    pub fn base_addr(&self) -> u64 {
        self.base_addr
    }

    /// Serialisasi state PLIC (prioritas, pending, enable/threshold per hart,
    /// total interrupt).
    pub fn snapshot_state(&self) -> Vec<u8> {
        let mut w = crate::snapshot::Writer::new();
        w.u8(PLIC_SNAPSHOT_VER);
        w.u64(self.max_sources);
        w.u64(self.max_harts);
        for &p in &self.priorities {
            w.u32(p);
        }
        for &p in &self.pending {
            w.u8(u8::from(p));
        }
        for hart in 0..self.max_harts {
            let enable = self.enable.get(&hart);
            for s in 0..self.max_sources as usize {
                let on = enable.and_then(|e| e.get(s).copied()).unwrap_or(false);
                w.u8(u8::from(on));
            }
            w.u32(self.threshold.get(&hart).copied().unwrap_or(0));
        }
        w.u64(self.total_interrupts);
        w.buf
    }

    /// Restore state hasil [`Plic::snapshot_state`]; dimensi harus cocok.
    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        use crate::snapshot::Reader;
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != PLIC_SNAPSHOT_VER {
            return Err(format!(
                "plic snapshot: versi {} (didukung {})",
                ver, PLIC_SNAPSHOT_VER
            ));
        }
        let max_sources = r.u64()?;
        let max_harts = r.u64()?;
        if max_sources != self.max_sources || max_harts != self.max_harts {
            return Err(format!(
                "plic snapshot: dimensi {} source × {} hart ≠ {} × {}",
                max_sources, max_harts, self.max_sources, self.max_harts
            ));
        }
        let mut priorities = Vec::with_capacity(max_sources as usize);
        for _ in 0..max_sources {
            priorities.push(r.u32()?);
        }
        let mut pending = Vec::with_capacity(max_sources as usize);
        for _ in 0..max_sources {
            pending.push(r.u8()? != 0);
        }
        let mut enable = HashMap::new();
        let mut threshold = HashMap::new();
        for hart in 0..max_harts {
            let mut bits = Vec::with_capacity(max_sources as usize);
            for _ in 0..max_sources {
                bits.push(r.u8()? != 0);
            }
            let thr = r.u32()?;
            enable.insert(hart, bits);
            threshold.insert(hart, thr);
        }
        let total_interrupts = r.u64()?;
        if !r.done() {
            return Err("plic snapshot: byte sisa setelah state".into());
        }
        self.priorities = priorities;
        self.pending = pending;
        self.enable = enable;
        self.threshold = threshold;
        self.total_interrupts = total_interrupts;
        Ok(())
    }
}

impl Default for Plic {
    fn default() -> Self {
        Self::new(0x0C00_0000, 0x1000_0000, 1024, 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plic_priority_and_claim() {
        let mut plic = Plic::new(0x0C00_0000, 0x1000_0000, 64, 1);

        // Set priority source 1 = 7, source 2 = 3.
        plic.set_priority(1, 7).unwrap();
        plic.set_priority(2, 3).unwrap();

        // Enable source 1 dan 2 untuk hart 0.
        plic.set_enable(0, 1, true).unwrap();
        plic.set_enable(0, 2, true).unwrap();

        // Set threshold = 0 (terima semua).
        plic.set_threshold(0, 0).unwrap();

        // Set pending source 1 dan 2.
        plic.set_pending(1, true).unwrap();
        plic.set_pending(2, true).unwrap();

        // Claim harus mengembalikan source 1 (prioritas tertinggi).
        let src = plic.claim(0).unwrap();
        assert_eq!(src, 1);

        // Complete source 1.
        plic.complete(0, 1).unwrap();

        // Sekarang claim harus mengembalikan source 2.
        let src = plic.claim(0).unwrap();
        assert_eq!(src, 2);
    }

    #[test]
    fn plic_threshold_filter() {
        let mut plic = Plic::new(0x0C00_0000, 0x1000_0000, 64, 1);

        plic.set_priority(1, 7).unwrap();
        plic.set_enable(0, 1, true).unwrap();
        plic.set_pending(1, true).unwrap();

        // Threshold 8: prioritas 7 tidak cukup, claim mengembalikan 0.
        plic.set_threshold(0, 8).unwrap();
        let src = plic.claim(0).unwrap();
        assert_eq!(src, 0);

        // Threshold 6: prioritas 7 cukup, claim mengembalikan 1.
        plic.set_threshold(0, 6).unwrap();
        let src = plic.claim(0).unwrap();
        assert_eq!(src, 1);
    }

    #[test]
    fn plic_read_write_priority() {
        let mut plic = Plic::new(0x0C00_0000, 0x1000_0000, 64, 1);

        // Write priority source 5 = 3.
        plic.write(0x0C00_0100 + 4 * 4, 4, 3).unwrap();
        // Read priority source 5.
        let val = plic.read(0x0C00_0100 + 4 * 4, 4).unwrap();
        assert_eq!(val, 3);
    }

    #[test]
    fn plic_enable_and_pending_registers_bit_indexed() {
        let mut plic = Plic::new(0x0C00_0000, 0x1000_0000, 64, 1);
        plic.write(0x0C20_1000, 4, 1 << 10).unwrap();
        assert!(plic.enable.get(&0).unwrap()[10]);
        assert!(!plic.enable.get(&0).unwrap()[0]);
        assert_eq!(plic.read(0x0C20_1000, 4).unwrap(), 1 << 10);
        plic.set_pending(10, true).unwrap();
        assert_eq!(plic.read(0x0C20_4000, 4).unwrap(), 1 << 10);
    }

    #[test]
    fn plic_snapshot_roundtrip() {
        let mut plic = Plic::new(0x0C00_0000, 0x1000_0000, 64, 1);
        plic.set_priority(10, 4).unwrap();
        plic.set_enable(0, 10, true).unwrap();
        plic.set_threshold(0, 1).unwrap();
        plic.set_pending(10, true).unwrap();
        assert!(plic.any_pending(0));
        assert_eq!(plic.claim(0).unwrap(), 10);
        let blob = plic.snapshot_state();

        let mut back = Plic::new(0x0C00_0000, 0x1000_0000, 64, 1);
        back.restore_state(&blob).unwrap();
        assert!(back.any_pending(0));
        assert_eq!(back.total_interrupts(), 1);
        assert_eq!(back.priorities[10], 4);
        assert_eq!(back.threshold.get(&0).copied(), Some(1));
        assert!(back.enable.get(&0).map(|e| e[10]).unwrap_or(false));
        assert!(back.pending[10]);

        let mut other = Plic::new(0x0C00_0000, 0x1000_0000, 32, 1);
        assert!(other.restore_state(&blob).unwrap_err().contains("dimensi"));
    }
}
