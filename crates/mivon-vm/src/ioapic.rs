//! I/O APIC (xAPIC mode) untuk x86-64.
//!
//! Menerima interrupt dari device melalui IRQ 0-23 dan menyampaikannya ke
//! Local APIC via bus bus message. I/O APIC menyediakan 24 entri
//! Redirection Table yang masing-masing memetakan IRQ ke vektor dan tujuan.
//!
//! Model minimal untuk boot awal:
//! - 24 Redirection Table entries (IRQ 0-23)
//! - Setiap entri: vektor, mode delivery, tujuan fisik/logis, polaritas,
//!   trigger mode, mask, destination
//! - Register diakses via MMIO pada base 0xFEC00000 (index register di
//!   offset 0x00, data register di 0x10)
//! - Snapshot/restore untuk deterministik

use crate::snapshot::{Reader, Writer};

pub const IOAPIC_BASE: u64 = 0xFEC00000;
pub const IOAPIC_REG_SIZE: u64 = 0x10000;

const IOAPIC_SNAPSHOT_VER: u8 = 2;

// Register offset (index register).
const IOAPIC_ID: u32 = 0x00;
const IOAPIC_VERSION: u32 = 0x01;
const IOAPIC_ARB: u32 = 0x02;
// Redirection Table entries: 0x10 + 2*irq (low), 0x11 + 2*irq (high).
const IOAPIC_REDTBL_BASE: u32 = 0x10;
const IOAPIC_REDTBL_ENTRY_BYTES: u32 = 2;

// LVT Timer register offsets (index register values).
const LVT_TIMER: u32 = 0x32;
const TICR: u32 = 0x34;
const TDCR: u32 = 0x3E;

// LVT timer mask bit.
const LVT_TIMER_MASK: u32 = 1 << 16;
// LVT timer mode bit (0=oneshot, 1=periodic).
const LVT_TIMER_PERIODIC: u32 = 1;

// Delivery mode.
const DESTMODE_PHYSICAL: u64 = 0;
const DESTMODE_LOGICAL: u64 = 1 << 11;

// Delivery status.
const DELIV_IDLE: u64 = 0;
const DELIV_PEND: u64 = 1 << 13;

// Pin polarity.
const POLARITY_HIGH: u64 = 0;
const POLARITY_LOW: u64 = 1 << 14;

// Trigger mode.
const TRIGGER_EDGE: u64 = 0;
const TRIGGER_LEVEL: u64 = 1 << 16;

// Mask bit (bit 17).
const MASK_SET: u64 = 1 << 17;

// Destination shift.
const DEST_SHIFT: u64 = 56;

// Redirection Table entry (64-bit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RedirEntry {
    vector: u8,
    delivery_mode: u64,
    dest_mode: u64,
    delivery_status: u64,
    polarity: u64,
    remote_irr: bool,
    trigger_mode: u64,
    mask: bool,
    dest: u8,
}

impl RedirEntry {
    fn new() -> Self {
        Self {
            vector: 0,
            delivery_mode: 0,
            dest_mode: DESTMODE_PHYSICAL,
            delivery_status: DELIV_IDLE,
            polarity: POLARITY_HIGH,
            remote_irr: false,
            trigger_mode: TRIGGER_EDGE,
            mask: true, // default masked
            dest: 0,
        }
    }

    fn pack(&self) -> u64 {
        let mut v: u64 = 0;
        v |= (self.vector as u64) & 0xFF;
        v |= self.delivery_mode << 8;
        v |= self.dest_mode;
        v |= self.delivery_status << 13;
        v |= self.polarity << 14;
        if self.remote_irr {
            v |= 1 << 15;
        }
        v |= self.trigger_mode << 16;
        if self.mask {
            v |= MASK_SET;
        }
        v |= (self.dest as u64) << DEST_SHIFT;
        v
    }

    fn unpack(&mut self, val: u64) {
        self.vector = (val & 0xFF) as u8;
        self.delivery_mode = (val >> 8) & 7;
        self.dest_mode = (val >> 11) & 1;
        self.delivery_status = (val >> 13) & 1;
        self.polarity = (val >> 14) & 1;
        self.remote_irr = (val >> 15) & 1 != 0;
        self.trigger_mode = (val >> 16) & 1;
        self.mask = (val >> 17) & 1 != 0;
        self.dest = (val >> DEST_SHIFT) as u8;
    }
}

/// I/O APIC — satu instance per sistem.
#[derive(Clone)]
pub struct IoApic {
    id: u8,
    version: u8,
    arb: u32,
    redir: [RedirEntry; 24],
    /// Index register saat ini (untuk simulated MMIO index/data access).
    index_reg: u32,
    /// LVT Timer register: bit 0 = periodic mode, bit 16 = mask, bits 0-7 = vector.
    lvt_timer: u32,
    /// Timer Initial Count / current count.
    ticr: u32,
    /// Timer Divide Configuration.
    tdcr: u32,
    /// Saved initial count untuk reload saat periodic.
    timer_initial: u32,
    /// Timer pending flag (diset saat TICR mencapai 0).
    timer_pending: bool,
}

impl IoApic {
    pub fn new() -> Self {
        Self {
            id: 0,
            version: 0x11, // version 0x11, max redir entries = 23
            arb: 0,
            redir: [RedirEntry::new(); 24],
            index_reg: 0,
            lvt_timer: 0,
            ticr: 0,
            tdcr: 0,
            timer_initial: 0,
            timer_pending: false,
        }
    }

    pub fn id(&self) -> u32 {
        self.id as u32
    }

    /// Tulis register index.
    pub fn write_index(&mut self, val: u32) {
        self.index_reg = val;
    }

    /// Baca register index.
    pub fn read_index(&self) -> u32 {
        self.index_reg
    }

    /// Tulis register data (berdasarkan index_register saat ini).
    pub fn write_data(&mut self, val: u32) {
        match self.index_reg {
            IOAPIC_ID => {
                self.id = val as u8;
            }
            IOAPIC_VERSION => {
                // read-only, diabaikan
            }
            IOAPIC_ARB => {
                self.arb = val;
            }
            LVT_TIMER => {
                self.lvt_timer = val;
            }
            TICR => {
                self.ticr = val;
                self.timer_initial = val;
            }
            TDCR => {
                self.tdcr = val;
            }
            idx if idx >= IOAPIC_REDTBL_BASE && idx < IOAPIC_REDTBL_BASE + 48 => {
                let entry_idx = (idx - IOAPIC_REDTBL_BASE) as usize / 2;
                let is_low = (idx - IOAPIC_REDTBL_BASE) % 2 == 0;
                if entry_idx < 24 {
                    let mut e = self.redir[entry_idx];
                    if is_low {
                        let low = val as u64;
                        e.vector = (low & 0xFF) as u8;
                        e.delivery_mode = (low >> 8) & 7;
                        e.dest_mode = (low >> 11) & 1;
                        e.delivery_status = (low >> 13) & 1;
                        e.polarity = (low >> 14) & 1;
                        e.remote_irr = (low >> 15) & 1 != 0;
                        e.trigger_mode = (low >> 16) & 1;
                        e.mask = (low >> 17) & 1 != 0;
                        self.redir[entry_idx] = e;
                    } else {
                        let mut e = self.redir[entry_idx];
                        e.dest = (val >> 24) as u8; // destination bits are top byte of high dword
                        self.redir[entry_idx] = e;
                    }
                }
            }
            _ => {}
        }
    }

    /// Baca register data (menggunakan index_register saat ini).
    pub fn read_data(&self) -> u32 {
        self.read_direct(self.index_reg as u64)
    }

    /// Baca register data berdasarkan offset langsung (untuk pengujian).
    pub fn read_direct(&self, offset: u64) -> u32 {
        let idx = offset as usize;
        let base = IOAPIC_REDTBL_BASE as usize;
        if idx >= base && idx < base + 48 {
            let e = &self.redir[(idx - base) / 2];
            if (idx - base) % 2 == 0 {
                e.pack() as u32
            } else {
                (e.dest as u32) << 24
            }
        } else {
            match idx {
                idx if idx == IOAPIC_ID as usize => self.id as u32,
                idx if idx == IOAPIC_VERSION as usize => 0x11 | (23 << 16),
                idx if idx == IOAPIC_ARB as usize => self.arb,
                idx if idx == LVT_TIMER as usize => self.lvt_timer,
                idx if idx == TICR as usize => self.ticr,
                idx if idx == TDCR as usize => self.tdcr,
                _ => 0,
            }
        }
    }

    /// Naikkan IRQ. Dipanggil saat device menaikkan line IRQ.
    /// Hanya mengeset delivery_status; trigger_mode tetap sesuai konfigurasi entri.
    pub fn raise_irq(&mut self, irq: u8) {
        if irq >= 24 {
            return;
        }
        let e = &mut self.redir[irq as usize];
        if e.mask {
            return;
        }
        e.delivery_status = 1; // DELIV_PEND bit value (disimpan sebagai 0/1, tidak di-shift)
    }

    /// Turunkan IRQ (level-triggered). Dipanggil saat device menurunkan line IRQ.
    pub fn lower_irq(&mut self, irq: u8) {
        if irq >= 24 {
            return;
        }
        let e = &mut self.redir[irq as usize];
        if e.mask {
            return;
        }
        if e.trigger_mode == 1 {
            // TRIGGER_LEVEL bit value (disimpan sebagai 0/1)
            // Level-triggered: clear delivery status.
            e.delivery_status = DELIV_IDLE;
        }
    }

    /// Ambil vektor interrupt tertinggi yang pending (untuk dispatch ke Local APIC).
    /// Mengembalikan (vector, destination) atau None.
    pub fn take_vector(&mut self) -> Option<(u8, u8)> {
        // Cek timer pending terlebih dahulu.
        if self.timer_pending {
            self.timer_pending = false;
            let vector = (self.lvt_timer & 0xFF) as u8;
            let masked = (self.lvt_timer & LVT_TIMER_MASK) != 0;
            if !masked {
                return Some((vector, 0));
            }
        }
        let mut best: Option<(usize, u8)> = None;
        for (i, e) in self.redir.iter().enumerate() {
            if e.mask || e.delivery_status == DELIV_IDLE {
                continue;
            }
            // Pilih prioritas tertinggi (IRQ terendah = prioritas tertinggi).
            match best {
                None => best = Some((i, e.vector)),
                Some((bi, _)) if i < bi => best = Some((i, e.vector)),
                _ => {}
            }
        }
        if let Some((idx, vector)) = best {
            let e = &mut self.redir[idx];
            if e.trigger_mode == TRIGGER_EDGE {
                // Edge-triggered: clear pending setelah diambil.
                e.delivery_status = DELIV_IDLE;
            }
            // Level-triggered: biarkan pending sampai device menurunkan line.
            Some((vector, e.dest))
        } else {
            None
        }
    }

    /// Lihat vektor interrupt tertinggi yang pending TANPA membersihkannya
    /// (non-destruktif). Digunakan sebelum cek IDT gate agar vektor tidak hilang
    /// bila gate belum tersedia.
    pub fn peek_vector(&self) -> Option<(u8, u8)> {
        let mut best: Option<(usize, u8)> = None;
        for (i, e) in self.redir.iter().enumerate() {
            if e.mask || e.delivery_status == DELIV_IDLE {
                continue;
            }
            match best {
                None => best = Some((i, e.vector)),
                Some((bi, _)) if i < bi => best = Some((i, e.vector)),
                _ => {}
            }
        }
        best.map(|(i, _v)| {
            let e = &self.redir[i];
            (e.vector, e.dest)
        })
    }

    /// Tick timer: dipanggil setiap instruksi guest (1 cycle = 1 instruksi).
    /// Decrement TICR; saat mencapai 0, set timer_pending dan reload jika periodic.
    pub fn tick(&mut self, cycles: u64) -> bool {
        if self.ticr == 0 {
            return false;
        }
        let masked = (self.lvt_timer & LVT_TIMER_MASK) != 0;
        let periodic = (self.lvt_timer & LVT_TIMER_PERIODIC) != 0;
        let new_ticr = self.ticr.saturating_sub(cycles as u32);
        let expired = new_ticr == 0;
        self.ticr = new_ticr;
        if expired {
            if !masked {
                self.timer_pending = true;
            }
            if periodic {
                self.ticr = self.timer_initial;
            }
            true
        } else {
            false
        }
    }

    pub fn snapshot_state(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(IOAPIC_SNAPSHOT_VER);
        w.u8(self.id);
        w.u8(self.version);
        w.u32(self.arb);
        w.u32(self.index_reg);
        w.u32(self.lvt_timer);
        w.u32(self.ticr);
        w.u32(self.tdcr);
        w.u32(self.timer_initial);
        w.u8(if self.timer_pending { 1 } else { 0 });
        for e in &self.redir {
            w.u64(e.pack());
        }
        w.buf
    }

    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != IOAPIC_SNAPSHOT_VER {
            return Err(format!(
                "ioapic snapshot: versi {} (didukung {})",
                ver, IOAPIC_SNAPSHOT_VER
            ));
        }
        self.id = r.u8()?;
        self.version = r.u8()?;
        self.arb = r.u32()?;
        self.index_reg = r.u32()?;
        self.lvt_timer = r.u32()?;
        self.ticr = r.u32()?;
        self.tdcr = r.u32()?;
        self.timer_initial = r.u32()?;
        self.timer_pending = r.u8()? != 0;
        for e in &mut self.redir {
            let val = r.u64()?;
            e.unpack(val);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioapic_id_and_version() {
        let mut io = IoApic::new();
        assert_eq!(io.id(), 0);
        io.write_index(IOAPIC_ID);
        assert_eq!(io.read_data(), 0);
        io.write_index(IOAPIC_VERSION);
        assert_eq!(io.read_data() & 0xFF, 0x11);
    }

    #[test]
    fn ioapic_set_and_get_redir_entry() {
        let mut io = IoApic::new();
        // Tulis entris entri IRQ 0: index 0x10 (low), 0x11 (high).
        // Vector 0x20, fixed, physical, unmasked, dest 0.
        let low: u64 =
            0x20 | (0 << 8) | (0 << 11) | (0 << 13) | (0 << 14) | (0 << 15) | (0 << 16) | (0 << 17); // unmasked
        io.write_index(IOAPIC_REDTBL_BASE);
        io.write_data(low as u32);
        io.write_index(IOAPIC_REDTBL_BASE + 1);
        io.write_data(0); // dest 0

        io.write_index(IOAPIC_REDTBL_BASE);
        assert_eq!(io.read_data(), low as u32);
        io.write_index(IOAPIC_REDTBL_BASE + 1);
        assert_eq!(io.read_data(), 0);
    }

    #[test]
    fn ioapic_raise_and_take_vector() {
        let mut io = IoApic::new();
        // Setup IRQ 0: vector 0x20, unmasked, edge-triggered.
        let low: u64 = 0x20;
        io.write_index(IOAPIC_REDTBL_BASE);
        io.write_data(low as u32);
        io.write_index(IOAPIC_REDTBL_BASE + 1);
        io.write_data(0); // dest 0

        io.raise_irq(0);
        let (vec, dest) = io.take_vector().expect("harus ada vektor");
        assert_eq!(vec, 0x20);
        assert_eq!(dest, 0);

        // Setelah diambil, tidak ada pending lagi (edge-triggered).
        assert_eq!(io.take_vector(), None);
    }

    #[test]
    fn ioapic_masked_irq_not_delivered() {
        let mut io = IoApic::new();
        // Masked entri.
        let low: u64 = 0x20 | MASK_SET;
        io.write_index(IOAPIC_REDTBL_BASE);
        io.write_data(low as u32);
        io.write_index(IOAPIC_REDTBL_BASE + 1);
        io.write_data(0);

        io.raise_irq(0);
        assert_eq!(io.take_vector(), None, "masked IRQ tidak boleh delivered");
    }

    #[test]
    fn ioapic_priority_lower_irq_first() {
        let mut io = IoApic::new();
        // Setup IRQ 0 dan IRQ 5, kedua-duanya unmasked, vector berbeda.
        let low0: u64 = 0x20; // IRQ 0 -> vector 0x20
        let low5: u64 = 0x25; // IRQ 5 -> vector 0x25
        io.write_index(IOAPIC_REDTBL_BASE);
        io.write_data(low0 as u32);
        io.write_index(IOAPIC_REDTBL_BASE + 1);
        io.write_data(0);
        io.write_index(IOAPIC_REDTBL_BASE + 2 * 5);
        io.write_data(low5 as u32);
        io.write_index(IOAPIC_REDTBL_BASE + 2 * 5 + 1);
        io.write_data(0);

        io.raise_irq(0);
        io.raise_irq(5);
        // IRQ 0 (prioritas lebih tinggi) harus diambil dulu.
        let (vec, _) = io.take_vector().expect("harus ada vektor");
        assert_eq!(vec, 0x20);
        let (vec2, _) = io.take_vector().expect("harus ada vektor kedua");
        assert_eq!(vec2, 0x25);
    }

    #[test]
    fn ioapic_level_trigger_remains_pending() {
        let mut io = IoApic::new();
        // IRQ 0: level-triggered, unmasked.
        let low: u64 = 0x20 | TRIGGER_LEVEL;
        io.write_index(IOAPIC_REDTBL_BASE);
        io.write_data(low as u32);
        io.write_index(IOAPIC_REDTBL_BASE + 1);
        io.write_data(0);

        io.raise_irq(0);
        let (vec, _) = io.take_vector().expect("harus ada vektor");
        assert_eq!(vec, 0x20);
        // Level-triggered: pending tetap setelah diambil.
        assert_eq!(
            io.take_vector(),
            Some((0x20, 0)),
            "level-triggered masih pending setelah diambil"
        );
        io.lower_irq(0);
        assert_eq!(
            io.take_vector(),
            None,
            "setelah diturunkan, tidak ada pending"
        );
    }

    #[test]
    fn ioapic_snapshot_roundtrip() {
        let mut io = IoApic::new();
        io.id = 2;
        io.write_index(IOAPIC_REDTBL_BASE + 2 * 3);
        io.write_data(0x30 | TRIGGER_LEVEL as u32);
        io.write_index(IOAPIC_REDTBL_BASE + 2 * 3 + 1);
        io.write_data(5 << 24); // dest 5
        io.raise_irq(3);

        let blob = io.snapshot_state();
        let mut restored = IoApic::new();
        restored.restore_state(&blob).unwrap();
        assert_eq!(restored.id(), 2);
        // Keduanya baca index yang sama (low dword IRQ 3).
        io.write_index(IOAPIC_REDTBL_BASE + 2 * 3);
        restored.write_index(IOAPIC_REDTBL_BASE + 2 * 3);
        assert_eq!(restored.read_data(), io.read_data());
        io.write_index(IOAPIC_REDTBL_BASE + 2 * 3 + 1);
        restored.write_index(IOAPIC_REDTBL_BASE + 2 * 3 + 1);
        assert_eq!(restored.read_data(), io.read_data());
        assert!(restored.take_vector().is_some());
    }
}
