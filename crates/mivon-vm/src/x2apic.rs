//! Local APIC x2APIC mode untuk x86-64.
//!
//! x2APIC diakses via MSR (0x800–0x8FF) alih-alih MMIO. Diaktifkan melalui
//! bit 10 (x2APIC enable) pada IA32_APIC_BASE MSR (0x1B). Saat x2APIC
//! aktif, register APIC diakses lewat wrmsr/rdmsr alih-alih MMIO ke
//! 0xFEE00000.
//!
//! Model minimal untuk boot awal:
//! - x2APIC ID, Version, TPR, EOI, Self IPI
//! - LVT Timer (oneshot/periodic), LVT LINT0 (ExtINT), LVT LINT1 (NMI)
//! - TICR / TDCR timer
//! - ICR Low / High (fixed delivery, edge/level, physical dest)
//! - Register diakses via MSR 0x802–0x841
//! - Snapshot/restore untuk deterministik

use crate::snapshot::{Reader, Writer};

const X2APIC_SNAPSHOT_VER: u8 = 1;

// IA32_APIC_BASE MSR.
pub const MSR_IA32_APIC_BASE: u32 = 0x1B;
pub const APIC_BASE_X2APIC_ENABLE: u64 = 1 << 10;

// x2APIC register MSR addresses.
pub const MSR_X2APIC_ID: u32 = 0x802;
pub const MSR_X2APIC_VERSION: u32 = 0x803;
pub const MSR_X2APIC_TPR: u32 = 0x808;
pub const MSR_X2APIC_EOI: u32 = 0x80B;
pub const MSR_X2APIC_SELF_IPI: u32 = 0x80F;
pub const MSR_X2APIC_LVT_TIMER: u32 = 0x820;
pub const MSR_X2APIC_LVT_THERMAL: u32 = 0x821;
pub const MSR_X2APIC_LVT_PERF: u32 = 0x822;
pub const MSR_X2APIC_LVT_LINT0: u32 = 0x830;
pub const MSR_X2APIC_LVT_LINT1: u32 = 0x832;
pub const MSR_X2APIC_LVT_ERROR: u32 = 0x834;
pub const MSR_X2APIC_TICR: u32 = 0x838;
pub const MSR_X2APIC_TDCR: u32 = 0x83E;
pub const MSR_X2APIC_ICR_LOW: u32 = 0x840;
pub const MSR_X2APIC_ICR_HIGH: u32 = 0x841;

// LVT mode bits (sama dengan xAPIC).
pub const LVT_MASKED: u32 = 0x0001_0000;
pub const LVT_MODE_TMMI: u32 = 0x0002_0000; // Timer mode: 0=oneshot, 1=periodic.
pub const LVT_DELIVERY_FIXED: u32 = 0x0000_0000;
pub const LVT_DELIVERY_NMI: u32 = 0x0000_0400;
pub const LVT_DELIVERY_EXTINT: u32 = 0x0000_0700;

// ICR delivery status.
const ICR_DELIV_IDLE: u32 = 0x0000_0000;
const ICR_DELIV_PEND: u32 = 0x0000_1000;

#[derive(Clone, Copy)]
struct X2ApicRegs {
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

impl X2ApicRegs {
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
}

/// Local APIC x2APIC mode — satu instance per core (model saat ini satu core).
#[derive(Clone)]
pub struct X2Apic {
    regs: X2ApicRegs,
    /// x2APIC enabled (bit 10 IA32_APIC_BASE).
    pub enabled: bool,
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

impl X2Apic {
    pub fn new(apic_id: u8) -> Self {
        Self {
            regs: X2ApicRegs::new(apic_id),
            enabled: false,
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

    /// Baca ICR low register (via MSR 0x840).
    pub fn icr_low(&self) -> u32 {
        self.regs.icr_low
    }

    /// Tulis ICR low + high register (simulasi write via MSR 0x840/0x841).
    pub fn set_icr(&mut self, low: u32, high: u32) {
        self.regs.icr_low = low;
        self.regs.icr_high = high;
        self.handle_icr(low);
    }

    /// Cek apakah x2APIC aktif (lewat bit 10 IA32_APIC_BASE).
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, val: bool) {
        self.enabled = val;
    }

    /// Tulis register x2APIC via MSR. `msr` adalah alamat MSR (0x800–0x8FF).
    pub fn write_msr(&mut self, msr: u32, val: u32) {
        match msr {
            MSR_X2APIC_ID => {}      // read-only.
            MSR_X2APIC_VERSION => {} // read-only.
            MSR_X2APIC_TPR => self.regs.tpr = val,
            MSR_X2APIC_EOI => {} // EOI write: no-op stateful.
            MSR_X2APIC_SELF_IPI => {
                // Self IPI: generate interrupt ke vektor di bits 0-7.
                let vector = (val & 0xFF) as u8;
                self.pending_vector = Some(vector);
            }
            MSR_X2APIC_LVT_TIMER => self.regs.lvt_timer = val,
            MSR_X2APIC_LVT_THERMAL => {}
            MSR_X2APIC_LVT_PERF => {}
            MSR_X2APIC_LVT_LINT0 => self.regs.lvt_lint0 = val,
            MSR_X2APIC_LVT_LINT1 => self.regs.lvt_lint1 = val,
            MSR_X2APIC_LVT_ERROR => {}
            MSR_X2APIC_TICR => {
                self.regs.ticr = val;
                self.timer_counter = val;
                self.timer_reload = val;
            }
            MSR_X2APIC_TDCR => self.regs.tdcr = val,
            MSR_X2APIC_ICR_LOW => {
                self.regs.icr_low = val;
                self.handle_icr(val);
            }
            MSR_X2APIC_ICR_HIGH => self.regs.icr_high = val,
            _ => {}
        }
    }

    /// Baca register x2APIC via MSR.
    pub fn read_msr(&self, msr: u32) -> u32 {
        match msr {
            MSR_X2APIC_ID => self.regs.id,
            MSR_X2APIC_VERSION => 0x11 | (23 << 16), // version 0x11, max LVT = 23
            MSR_X2APIC_TPR => self.regs.tpr,
            MSR_X2APIC_EOI => 0,
            MSR_X2APIC_SELF_IPI => 0,
            MSR_X2APIC_LVT_TIMER => self.regs.lvt_timer,
            MSR_X2APIC_LVT_THERMAL => 0,
            MSR_X2APIC_LVT_PERF => 0,
            MSR_X2APIC_LVT_LINT0 => self.regs.lvt_lint0,
            MSR_X2APIC_LVT_LINT1 => self.regs.lvt_lint1,
            MSR_X2APIC_LVT_ERROR => 0,
            MSR_X2APIC_TICR => self.regs.ticr,
            MSR_X2APIC_TDCR => self.regs.tdcr,
            MSR_X2APIC_ICR_LOW => self.regs.icr_low,
            MSR_X2APIC_ICR_HIGH => self.regs.icr_high,
            _ => 0,
        }
    }

    fn handle_icr(&mut self, val: u32) {
        let delivery_mode = (val >> 8) & 7;
        let level = (val >> 14) & 1;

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
        w.u8(X2APIC_SNAPSHOT_VER);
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
        w.u8(self.enabled as u8);
        w.buf
    }

    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != X2APIC_SNAPSHOT_VER {
            return Err(format!("x2apic snapshot: versi {} (didukung 1)", ver));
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
        self.enabled = r.u8()? != 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x2apic_id_and_version() {
        let mut x2 = X2Apic::new(3);
        assert_eq!(x2.id(), 3);
        assert_eq!(x2.read_msr(MSR_X2APIC_ID), 3);
        assert_eq!(x2.read_msr(MSR_X2APIC_VERSION) & 0xFF, 0x11);
    }

    #[test]
    fn x2apic_eoi_read_zero() {
        let mut x2 = X2Apic::new(0);
        x2.write_msr(MSR_X2APIC_EOI, 0);
        assert_eq!(x2.read_msr(MSR_X2APIC_EOI), 0);
    }

    #[test]
    fn x2apic_timer_pending_after_tick() {
        let mut x2 = X2Apic::new(0);
        // LVT timer: unmasked, oneshot, vektor 0x20.
        x2.write_msr(MSR_X2APIC_LVT_TIMER, 0x20);
        x2.write_msr(MSR_X2APIC_TICR, 4);
        assert!(!x2.timer_pending);
        assert!(x2.tick(4));
        assert!(x2.timer_pending);
        assert_eq!(x2.take_vector(), Some(0x20));
        assert!(!x2.timer_pending);
        assert_eq!(x2.take_vector(), None);
    }

    #[test]
    fn x2apic_timer_periodic() {
        let mut x2 = X2Apic::new(0);
        x2.write_msr(MSR_X2APIC_LVT_TIMER, 0x20 | LVT_MODE_TMMI); // periodic, unmasked, vec 0x20
        x2.write_msr(MSR_X2APIC_TICR, 2);
        assert!(x2.tick(2));
        assert_eq!(x2.take_vector(), Some(0x20));
        // Reload otomatis.
        assert!(x2.tick(2));
        assert_eq!(x2.take_vector(), Some(0x20));
    }

    #[test]
    fn x2apic_timer_masked() {
        let mut x2 = X2Apic::new(0);
        x2.write_msr(MSR_X2APIC_LVT_TIMER, LVT_MASKED | 0x20); // masked
        x2.write_msr(MSR_X2APIC_TICR, 2);
        assert!(!x2.tick(2));
        assert!(!x2.timer_pending);
        assert_eq!(x2.take_vector(), None);
    }

    #[test]
    fn x2apic_lint0_pending() {
        let mut x2 = X2Apic::new(0);
        x2.write_msr(MSR_X2APIC_LVT_LINT0, 0x20 | LVT_DELIVERY_EXTINT); // unmasked, ExtINT, vec 0x20
        x2.raise_lint0();
        assert_eq!(x2.take_vector(), Some(0x20));
    }

    #[test]
    fn x2apic_self_ipi() {
        let mut x2 = X2Apic::new(0);
        x2.write_msr(MSR_X2APIC_SELF_IPI, 0x30);
        assert_eq!(x2.take_vector(), Some(0x30));
    }

    #[test]
    fn x2apic_icr_fixed_edge() {
        let mut x2 = X2Apic::new(0);
        // Fixed, edge-triggered, vektor 0x40.
        x2.write_msr(MSR_X2APIC_ICR_LOW, 0x40 | (0 << 8));
        assert_eq!(x2.take_vector(), Some(0x40));
    }

    #[test]
    fn x2apic_enable() {
        let mut x2 = X2Apic::new(0);
        assert!(!x2.is_enabled());
        x2.set_enabled(true);
        assert!(x2.is_enabled());
    }

    #[test]
    fn x2apic_snapshot_roundtrip() {
        let mut x2 = X2Apic::new(5);
        x2.write_msr(MSR_X2APIC_TPR, 0x5);
        x2.write_msr(MSR_X2APIC_LVT_TIMER, 0x21);
        x2.write_msr(MSR_X2APIC_TICR, 10);
        x2.timer_counter = 3;
        x2.timer_pending = true;
        x2.set_enabled(true);
        let blob = x2.snapshot_state();
        let mut restored = X2Apic::new(0);
        restored.restore_state(&blob).unwrap();
        assert_eq!(restored.read_msr(MSR_X2APIC_TPR), 0x5);
        assert_eq!(restored.read_msr(MSR_X2APIC_LVT_TIMER), 0x21);
        assert_eq!(restored.read_msr(MSR_X2APIC_TICR), 10);
        assert!(restored.timer_pending);
        assert!(restored.is_enabled());
        assert_eq!(restored.take_vector(), Some(0x21));
    }
}
