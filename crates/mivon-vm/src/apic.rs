//! Local APIC (xAPIC mode) untuk x86-64.
//!
//! Model minimal tetapi cukup untuk boot loader/kernel awal:
//! - IDR (API ID), LVT (Timer/LINT0/LINT1), TPR, EOI, ICR
//! - Timer oneshot/periodic dengan TICR/TDCR
//! - Register diakses via MMIO pada base 0xFEE00000 (offset 4-byte)
//! - Snapshot/restore untuk deterministik
//!
//! APIC mengurangi interrupt ke CPU lewat jalur yang sama dengan PIC
//! (melalui `X86Cpu.raise_interrupt` / `try_deliver_irq`), sehingga integrasi
//! dengan IDT tetap sederhana dan deterministik.

use crate::snapshot::{Reader, Writer};

pub const APIC_BASE: u64 = 0xFEE00000;
pub const APIC_REG_SIZE: u64 = 0x1000;

const APIC_SNAPSHOT_VER: u8 = 1;

// Register offset (dalam byte, alignment 16-byte, tapi kami gunakan 4-byte).
pub const IDR: u64 = 0x20;
pub const TPR: u64 = 0x80;
pub const EOI: u64 = 0xB0;
pub const LVT_TIMER: u64 = 0x320;
pub const LVT_LINT0: u64 = 0x350;
pub const LVT_LINT1: u64 = 0x360;
pub const TICR: u64 = 0x380;
pub const TDCR: u64 = 0x3E0;
pub const ICR_LOW: u64 = 0x300;
pub const ICR_HIGH: u64 = 0x310;

// LVT mode bits.
pub const LVT_MASKED: u32 = 0x0001_0000;
pub const LVT_MODE_TMMI: u32 = 0x0002_0000; // Timer mode: 0=oneshot, 1=periodic.
pub const LVT_DELIVERY_FIXED: u32 = 0x0000_0000;
pub const LVT_DELIVERY_NMI: u32 = 0x0000_0400;
pub const LVT_DELIVERY_EXTINT: u32 = 0x0000_0700;

// ICR delivery status.
const ICR_DELIV_IDLE: u32 = 0x0000_0000;
const ICR_DELIV_PEND: u32 = 0x0000_1000;

#[derive(Clone, Copy)]
struct ApicRegs {
    id: u32,
    tpr: u32,
    lvt_timer: u32,
    lvt_lint0: u32,
    lvt_lint1: u32,
    ticr: u32,
    tdcr: u32,
    icr_low: u32,
    icr_high: u32,
}

impl ApicRegs {
    fn new(apic_id: u8) -> Self {
        Self {
            id: apic_id as u32,
            tpr: 0,
            lvt_timer: LVT_MASKED,
            lvt_lint0: LVT_MASKED | LVT_DELIVERY_EXTINT,
            lvt_lint1: LVT_MASKED | LVT_DELIVERY_NMI,
            ticr: 0,
            tdcr: 0,
            icr_low: 0,
            icr_high: 0,
        }
    }

    fn index(offset: u64) -> Option<usize> {
        match offset {
            IDR => Some(0),
            TPR => Some(1),
            EOI => Some(2),
            LVT_TIMER => Some(3),
            LVT_LINT0 => Some(4),
            LVT_LINT1 => Some(5),
            TICR => Some(6),
            TDCR => Some(7),
            ICR_LOW => Some(8),
            ICR_HIGH => Some(9),
            _ => None,
        }
    }
}

/// Local APIC — satu instance per core (model saat ini satu core).
#[derive(Clone)]
pub struct Apic {
    regs: ApicRegs,
    /// Counter timer menunggu wrap; setiap wrap menghasilkan interrupt timer.
    pub timer_counter: u32,
    timer_reload: u32,
    /// Interrupt pending dari timer (menunggu delivery ke IDT).
    pub timer_pending: bool,
    /// Interrupt pending dari LINT0 (ExtINT).
    lint0_pending: bool,
    /// Vektor pending dari ICR (menunggu delivery ke IDT).
    pending_vector: Option<u8>,
}

impl Apic {
    pub fn new(apic_id: u8) -> Self {
        Self {
            regs: ApicRegs::new(apic_id),
            timer_counter: 0,
            timer_reload: 0,
            timer_pending: false,
            lint0_pending: false,
            pending_vector: None,
        }
    }

    pub fn id(&self) -> u32 {
        self.regs.id
    }

    /// Tulis register via MMIO. `offset` harus 4-byte aligned.
    pub fn write(&mut self, offset: u64, val: u32) {
        let Some(idx) = ApicRegs::index(offset) else {
            return;
        };
        match idx {
            0 => {} // IDR read-only.
            1 => self.regs.tpr = val,
            2 => {} // EOI write: clear ISR prioritas tertinggi (diperlakukan sebagai no-op stateful).
            3 => self.regs.lvt_timer = val,
            4 => self.regs.lvt_lint0 = val,
            5 => self.regs.lvt_lint1 = val,
            6 => {
                self.regs.ticr = val;
                self.timer_counter = val;
                self.timer_reload = val;
            }
            7 => self.regs.tdcr = val,
            8 => {
                self.regs.icr_low = val;
                self.handle_icr(val);
            }
            9 => self.regs.icr_high = val,
            _ => {}
        }
    }

    /// Baca register via MMIO.
    pub fn read(&self, offset: u64) -> u32 {
        let Some(idx) = ApicRegs::index(offset) else {
            return 0;
        };
        match idx {
            0 => self.regs.id,
            1 => self.regs.tpr,
            2 => 0, // EOI read returns 0.
            3 => self.regs.lvt_timer,
            4 => self.regs.lvt_lint0,
            5 => self.regs.lvt_lint1,
            6 => self.regs.ticr,
            7 => self.regs.tdcr,
            8 => self.regs.icr_low,
            9 => self.regs.icr_high,
            _ => 0,
        }
    }

    fn handle_icr(&mut self, val: u32) {
        let delivery_mode = (val >> 8) & 7;
        let level = (val >> 14) & 1;
        let dest_mode = (val >> 11) & 1;
        let delivery_status = (val >> 12) & 1;

        // Hanya support fixed delivery, edge/level trigger, physical dest.
        if delivery_mode == 0 && level == 1 {
            // Fixed, level-triggered, assert: generate interrupt ke vektor.
            let vector = (val & 0xFF) as u8;
            self.regs.icr_low |= ICR_DELIV_PEND;
            self.pending_vector = Some(vector);
            self.regs.icr_low &= !ICR_DELIV_PEND;
        } else if delivery_mode == 0 && level == 0 {
            // Fixed, edge-triggered: generate interrupt segera.
            let vector = (val & 0xFF) as u8;
            self.pending_vector = Some(vector);
        }
        // Init, NMI, startup, dst_mode logical tidak dipakai boot awal.
    }

    /// Majukan timer `n` cycle (1 cycle = 1 instruksi guest).
    pub fn tick(&mut self, n: u32) -> bool {
        if self.timer_counter == 0 {
            return false;
        }
        let mode_periodic = self.regs.lvt_timer & LVT_MODE_TMMI != 0;
        let masked = self.regs.lvt_timer & LVT_MASKED != 0;
        let mut pulses = 0;
        let mut left = n;
        while left > 0 {
            if self.timer_counter == 0 {
                self.timer_counter = self.timer_reload;
                if !mode_periodic {
                    self.timer_counter = 0;
                    break;
                }
                pulses += 1;
            }
            let step = left.min(self.timer_counter);
            self.timer_counter -= step;
            left -= step;
            if self.timer_counter == 0 {
                pulses += 1;
                if !mode_periodic {
                    break;
                }
                self.timer_counter = self.timer_reload;
            }
        }
        if pulses > 0 && !masked {
            self.timer_pending = true;
        }
        pulses > 0 && !masked
    }

    /// Ambil (dan bersihkan) vektor interrupt pending dari timer/LINT0/ICR.
    pub fn take_vector(&mut self) -> Option<u8> {
        if self.timer_pending {
            self.timer_pending = false;
            let vector = (self.regs.lvt_timer & 0xFF) as u8;
            return Some(vector);
        }
        if self.lint0_pending {
            self.lint0_pending = false;
            let vector = (self.regs.lvt_lint0 & 0xFF) as u8;
            return Some(vector);
        }
        if let Some(v) = self.pending_vector {
            self.pending_vector = None;
            return Some(v);
        }
        None
    }

    /// Naikkan interrupt timer (dipanggil oleh caller bila ingin memicu timer
    /// secara manual; biasanya timer berjalan via tick).
    pub fn raise_timer(&mut self) {
        if self.regs.lvt_timer & LVT_MASKED == 0 {
            self.timer_pending = true;
        }
    }

    /// Naikkan LINT0 (ExtINT).
    pub fn raise_lint0(&mut self) {
        if self.regs.lvt_lint0 & LVT_MASKED == 0 {
            self.lint0_pending = true;
        }
    }

    pub fn snapshot_state(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(1); // APIC_SNAPSHOT_VER
        w.u32(self.regs.id);
        w.u32(self.regs.tpr);
        w.u32(self.regs.lvt_timer);
        w.u32(self.regs.lvt_lint0);
        w.u32(self.regs.lvt_lint1);
        w.u32(self.regs.ticr);
        w.u32(self.regs.tdcr);
        w.u32(self.regs.icr_low);
        w.u32(self.regs.icr_high);
        w.u32(self.timer_counter);
        w.u32(self.timer_reload);
        w.u8(self.timer_pending as u8);
        w.u8(self.lint0_pending as u8);
        w.u8(self.pending_vector.map(|v| 1).unwrap_or(0));
        if let Some(v) = self.pending_vector {
            w.u8(v);
        }
        w.buf
    }

    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != 1 {
            return Err(format!("apic snapshot: versi {} (didukung 1)", ver));
        }
        self.regs.id = r.u32()?;
        self.regs.tpr = r.u32()?;
        self.regs.lvt_timer = r.u32()?;
        self.regs.lvt_lint0 = r.u32()?;
        self.regs.lvt_lint1 = r.u32()?;
        self.regs.ticr = r.u32()?;
        self.regs.tdcr = r.u32()?;
        self.regs.icr_low = r.u32()?;
        self.regs.icr_high = r.u32()?;
        self.timer_counter = r.u32()?;
        self.timer_reload = r.u32()?;
        self.timer_pending = r.u8()? != 0;
        self.lint0_pending = r.u8()? != 0;
        let has_pending = r.u8()? != 0;
        if has_pending {
            self.pending_vector = Some(r.u8()?);
        } else {
            self.pending_vector = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apic_id_and_tpr() {
        let mut apic = Apic::new(3);
        assert_eq!(apic.id(), 3);
        assert_eq!(apic.read(IDR), 3);
        apic.write(TPR, 0x10);
        assert_eq!(apic.read(TPR), 0x10);
    }

    #[test]
    fn apic_eoi_is_noop_read_zero() {
        let mut apic = Apic::new(0);
        apic.write(EOI, 0);
        assert_eq!(apic.read(EOI), 0);
    }

    #[test]
    fn apic_timer_pending_after_tick() {
        let mut apic = Apic::new(0);
        // LVT timer: unmasked, oneshot, vektor 0x20.
        apic.write(LVT_TIMER, 0x20);
        apic.write(TICR, 4);
        assert!(!apic.timer_pending);
        assert!(apic.tick(4));
        assert!(apic.timer_pending);
        assert_eq!(apic.take_vector(), Some(0x20));
        assert!(!apic.timer_pending);
        assert_eq!(apic.take_vector(), None);
    }

    #[test]
    fn apic_timer_periodic() {
        let mut apic = Apic::new(0);
        apic.write(LVT_TIMER, 0x20 | LVT_MODE_TMMI); // periodic, unmasked, vec 0x20
        apic.write(TICR, 2);
        assert!(apic.tick(2));
        assert_eq!(apic.take_vector(), Some(0x20));
        // Reload otomatis.
        assert!(apic.tick(2));
        assert_eq!(apic.take_vector(), Some(0x20));
    }

    #[test]
    fn apic_timer_masked() {
        let mut apic = Apic::new(0);
        apic.write(LVT_TIMER, LVT_MASKED | 0x20); // masked
        apic.write(TICR, 2);
        assert!(!apic.tick(2));
        assert!(!apic.timer_pending);
        assert_eq!(apic.take_vector(), None);
    }

    #[test]
    fn apic_lint0_pending() {
        let mut apic = Apic::new(0);
        apic.write(LVT_LINT0, 0x20 | LVT_DELIVERY_EXTINT); // unmasked, ExtINT, vec 0x20
        apic.raise_lint0();
        assert_eq!(apic.take_vector(), Some(0x20));
    }

    #[test]
    fn apic_snapshot_roundtrip() {
        let mut apic = Apic::new(5);
        apic.write(TPR, 0x5);
        apic.write(LVT_TIMER, 0x21);
        apic.write(TICR, 10);
        apic.timer_counter = 3;
        apic.timer_pending = true;
        let blob = apic.snapshot_state();
        let mut restored = Apic::new(0);
        restored.restore_state(&blob).unwrap();
        assert_eq!(restored.read(TPR), 0x5);
        assert_eq!(restored.read(LVT_TIMER), 0x21);
        assert_eq!(restored.read(TICR), 10);
        assert!(restored.timer_pending);
        assert_eq!(restored.take_vector(), Some(0x21));
    }
}
