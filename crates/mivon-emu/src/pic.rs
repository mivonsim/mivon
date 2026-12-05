//! PIC 8259A — programmable interrupt controller (master + slave cascade).
//!
//! Minimal tetapi cukup untuk boot loader/kernel awal:
//! - ICW1..ICW4 (init, vector base, cascade, mode 8086)
//! - OCW1 (IMR), OCW2 (EOI), OCW3 (baca IRR/ISR, poll)
//! - Prioritas fixed: IRQ0 tertinggi, IRQ7 terendah
//!
//! Master di port `0x20/0x21`, slave di `0xA0/0xA1`. IRQ 8..15 masuk lewat
//! cascade IRQ2 master. Setelah reset IMR = `0xFF` (semua tertutup) supaya
//! firmware yang belum memprogram PIC tidak menerima interrupt tak terduga.

pub const PIC1_CMD: u16 = 0x20;
pub const PIC1_DATA: u16 = 0x21;
pub const PIC2_CMD: u16 = 0xA0;
pub const PIC2_DATA: u16 = 0xA1;

const PIC_SNAPSHOT_VER: u8 = 1;

#[derive(Clone, Copy)]
struct PicChip {
    vector_base: u8,
    imr: u8,
    irr: u8,
    isr: u8,
    /// 0 = siap; 1 = menunggu ICW2; 2 = menunggu ICW3; 3 = menunggu ICW4.
    init_step: u8,
    need_icw4: bool,
    /// OCW3: false = baca IRR, true = baca ISR.
    read_isr: bool,
    /// OCW3 poll command.
    poll: bool,
    /// Master: slave terpasang di IRQ2 (ICW3 bit2).
    cascade: bool,
}

impl PicChip {
    fn reset() -> Self {
        Self {
            vector_base: 0,
            imr: 0xFF,
            irr: 0,
            isr: 0,
            init_step: 0,
            need_icw4: false,
            read_isr: false,
            poll: false,
            cascade: false,
        }
    }

    fn write_cmd(&mut self, val: u8) {
        if val & 0x10 != 0 {
            // ICW1: mulai inisialisasi.
            self.init_step = 1;
            self.need_icw4 = val & 0x01 != 0;
            self.cascade = val & 0x02 == 0; // bit1=0 → cascade (bukan single)
            self.read_isr = false;
            self.poll = false;
            self.irr = 0;
            self.isr = 0;
        } else if val & 0x08 != 0 {
            // OCW3: RR (bit1) mengaktifkan baca register; RIS (bit0) pilih
            // ISR (1) / IRR (0). Tanpa RR pembacaan tetap IRR.
            self.read_isr = val & 0x02 != 0 && val & 0x01 != 0;
            self.poll = val & 0x04 != 0;
        } else {
            // OCW2: EOI.
            let eoi = val & 0xE0;
            if eoi == 0x20 {
                // Non-specific EOI: clear ISR bit prioritas tertinggi.
                if self.isr != 0 {
                    let bit = self.isr.trailing_zeros();
                    self.isr &= !(1u8 << bit);
                }
            } else if eoi == 0x60 {
                // Specific EOI: clear bit yang ditunjuk L0-L2.
                self.isr &= !(1u8 << (val & 7));
            }
            // 0x40 (rotate) / 0xA0 (rotate+EOI) tidak dipakai boot awal.
        }
    }

    fn write_data(&mut self, val: u8) {
        match self.init_step {
            1 => {
                // ICW2: vector base (5 bit atas).
                self.vector_base = val & 0xF8;
                // Single mode (ICW1.SNGL=1) melewati ICW3.
                self.init_step = if self.cascade {
                    2
                } else if self.need_icw4 {
                    3
                } else {
                    0
                };
            }
            2 => {
                // ICW3: master = bitmask slave; slave = nomor cascade.
                self.cascade = val & 0x04 != 0;
                self.init_step = if self.need_icw4 { 3 } else { 0 };
            }
            3 => {
                // ICW4: mode 8086 diharapkan (bit0=1); nilai lain diabaikan.
                self.init_step = 0;
            }
            _ => {
                // OCW1: interrupt mask.
                self.imr = val;
            }
        }
    }

    fn read_cmd(&mut self) -> u8 {
        if self.poll {
            // Poll read = interrupt acknowledge: pindah IRR→ISR, kembalikan
            // level tertinggi (bit7=1 bila ada interrupt).
            if let Some(level) = self.highest_pending() {
                self.irr &= !(1u8 << level);
                self.isr |= 1u8 << level;
                return 0x80 | level;
            }
            return 0x00;
        }
        if self.read_isr {
            self.isr
        } else {
            self.irr
        }
    }

    fn raise(&mut self, irq: u8) {
        self.irr |= 1u8 << (irq & 7);
    }

    fn highest_pending(&self) -> Option<u8> {
        let mut pending = self.irr & !self.imr;
        // Prioritas fixed: IRQ yang sedang in-service memblokir IRQ dengan
        // prioritas sama/lebih rendah sampai EOI.
        if self.isr != 0 {
            let in_service = self.isr.trailing_zeros();
            pending &= (1u8 << in_service) - 1;
        }
        if pending == 0 {
            None
        } else {
            Some(pending.trailing_zeros() as u8)
        }
    }

    fn snapshot(&self, w: &mut crate::snapshot::Writer) {
        w.u8(self.vector_base);
        w.u8(self.imr);
        w.u8(self.irr);
        w.u8(self.isr);
        w.u8(self.init_step);
        w.u8(self.need_icw4 as u8);
        w.u8(self.read_isr as u8);
        w.u8(self.poll as u8);
        w.u8(self.cascade as u8);
    }

    fn restore(&mut self, r: &mut crate::snapshot::Reader) -> Result<(), String> {
        self.vector_base = r.u8()?;
        self.imr = r.u8()?;
        self.irr = r.u8()?;
        self.isr = r.u8()?;
        self.init_step = r.u8()?;
        self.need_icw4 = r.u8()? != 0;
        self.read_isr = r.u8()? != 0;
        self.poll = r.u8()? != 0;
        self.cascade = r.u8()? != 0;
        Ok(())
    }
}

/// Pasangan PIC master + slave.
#[derive(Clone)]
pub struct Pic8259 {
    master: PicChip,
    slave: PicChip,
}

impl Default for Pic8259 {
    fn default() -> Self {
        Self::new()
    }
}

impl Pic8259 {
    pub fn new() -> Self {
        Self {
            master: PicChip::reset(),
            slave: PicChip::reset(),
        }
    }

    /// Tulis register command (port `0x20` / `0xA0`).
    pub fn write_cmd(&mut self, master: bool, val: u8) {
        if master {
            self.master.write_cmd(val);
        } else {
            self.slave.write_cmd(val);
        }
    }

    /// Tulis register data (port `0x21` / `0xA1`) — ICW2..ICW4 atau IMR.
    pub fn write_data(&mut self, master: bool, val: u8) {
        if master {
            self.master.write_data(val);
        } else {
            self.slave.write_data(val);
        }
    }

    /// Baca register command (IRR/ISR/poll). Poll melakukan acknowledge.
    pub fn read_cmd(&mut self, master: bool) -> u8 {
        if master {
            self.master.read_cmd()
        } else {
            self.slave.read_cmd()
        }
    }

    /// Baca IMR.
    pub fn read_data(&self, master: bool) -> u8 {
        if master {
            self.master.imr
        } else {
            self.slave.imr
        }
    }

    /// Naikkan level IRQ (0..15). IRQ slave juga memicu cascade master IRQ2.
    pub fn raise(&mut self, irq: u8) {
        if irq < 8 {
            self.master.raise(irq);
        } else {
            self.slave.raise(irq);
            self.master.raise(2);
        }
    }

    /// Vektor interrupt tertinggi yang siap dikirim, bila ada.
    pub fn pending_vector(&self) -> Option<u8> {
        let m = self.master.highest_pending()?;
        if m == 2 && self.master.cascade {
            if let Some(s) = self.slave.highest_pending() {
                return Some(self.slave.vector_base | s);
            }
            // Cascade tertutup di slave → jatuh ke IRQ master lain.
            let others = self.master.irr & !self.master.imr & !0x04;
            if others == 0 {
                return None;
            }
            return Some(self.master.vector_base | others.trailing_zeros() as u8);
        }
        Some(self.master.vector_base | m)
    }

    /// Acknowledge interrupt tertinggi: pindah IRR → ISR dan kembalikan vektor.
    /// `None` bila tidak ada interrupt pending.
    pub fn acknowledge(&mut self) -> Option<u8> {
        let m = self.master.highest_pending()?;
        if m == 2 && self.master.cascade {
            if let Some(s) = self.slave.highest_pending() {
                self.slave.irr &= !(1u8 << s);
                self.slave.isr |= 1u8 << s;
                self.master.irr &= !0x04;
                self.master.isr |= 0x04;
                return Some(self.slave.vector_base | s);
            }
            let others = self.master.irr & !self.master.imr & !0x04;
            if others == 0 {
                return None;
            }
            let bit = others.trailing_zeros() as u8;
            self.master.irr &= !(1u8 << bit);
            self.master.isr |= 1u8 << bit;
            return Some(self.master.vector_base | bit);
        }
        self.master.irr &= !(1u8 << m);
        self.master.isr |= 1u8 << m;
        Some(self.master.vector_base | m)
    }

    /// Turunkan level IRQ (level-triggered): hapus dari IRR bila belum
    /// di-acknowledge. Untuk edge-triggered pemanggil tidak perlu ini.
    pub fn lower(&mut self, irq: u8) {
        if irq < 8 {
            self.master.irr &= !(1u8 << irq);
        } else {
            self.slave.irr &= !(1u8 << (irq & 7));
            if self.slave.irr == 0 {
                self.master.irr &= !0x04;
            }
        }
    }

    pub fn snapshot_state(&self) -> Vec<u8> {
        let mut w = crate::snapshot::Writer::new();
        w.u8(PIC_SNAPSHOT_VER);
        self.master.snapshot(&mut w);
        self.slave.snapshot(&mut w);
        w.buf
    }

    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let mut r = crate::snapshot::Reader::new(blob);
        let ver = r.u8()?;
        if ver != PIC_SNAPSHOT_VER {
            return Err(format!(
                "pic snapshot: versi {} (didukung {})",
                ver, PIC_SNAPSHOT_VER
            ));
        }
        let mut master = self.master;
        let mut slave = self.slave;
        master.restore(&mut r)?;
        slave.restore(&mut r)?;
        self.master = master;
        self.slave = slave;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Program ICW standar (master 0x20, slave 0x28, 8086 mode).
    fn init(pic: &mut Pic8259) {
        pic.write_cmd(true, 0x11);
        pic.write_data(true, 0x20);
        pic.write_data(true, 0x04);
        pic.write_data(true, 0x01);
        pic.write_cmd(false, 0x11);
        pic.write_data(false, 0x28);
        pic.write_data(false, 0x02);
        pic.write_data(false, 0x01);
    }

    #[test]
    fn reset_masks_all() {
        let pic = Pic8259::new();
        assert_eq!(pic.read_data(true), 0xFF);
        assert_eq!(pic.read_data(false), 0xFF);
        assert_eq!(pic.pending_vector(), None);
    }

    #[test]
    fn icw_sets_vector_base_and_unmasks() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        assert_eq!(pic.read_data(true), 0xFF, "IMR tidak berubah oleh ICW");
        pic.write_data(true, 0x00);
        pic.raise(0);
        assert_eq!(pic.pending_vector(), Some(0x20));
        assert_eq!(pic.acknowledge(), Some(0x20));
        assert_eq!(pic.pending_vector(), None);
    }

    #[test]
    fn masked_irq_is_not_delivered() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        pic.write_data(true, 0x01); // mask IRQ0
        pic.raise(0);
        assert_eq!(pic.pending_vector(), None);
        pic.raise(1);
        assert_eq!(pic.pending_vector(), Some(0x21));
    }

    #[test]
    fn cascade_irq_reports_slave_vector() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        pic.write_data(true, 0x00);
        pic.write_data(false, 0x00);
        pic.raise(9); // IRQ9 → slave IRQ1
        assert_eq!(pic.pending_vector(), Some(0x29));
        assert_eq!(pic.acknowledge(), Some(0x29));
        assert_eq!(pic.pending_vector(), None);
    }

    #[test]
    fn ocw3_reads_isr_then_irr() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        pic.write_data(true, 0x00);
        pic.raise(3);
        pic.write_cmd(true, 0x0B); // baca ISR
        assert_eq!(pic.read_cmd(true), 0x00);
        pic.write_cmd(true, 0x0A); // baca IRR
        assert_eq!(pic.read_cmd(true), 0x08);
    }

    #[test]
    fn eoi_clears_in_service() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        pic.write_data(true, 0x00);
        pic.raise(5);
        pic.acknowledge();
        pic.write_cmd(true, 0x0B); // baca ISR
        assert_eq!(pic.read_cmd(true), 0x20);
        pic.write_cmd(true, 0x20); // EOI
        assert_eq!(pic.read_cmd(true), 0x00);
    }

    #[test]
    fn snapshot_roundtrip() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        pic.write_data(true, 0x00);
        pic.raise(1);
        let blob = pic.snapshot_state();
        let mut restored = Pic8259::new();
        restored.restore_state(&blob).unwrap();
        assert_eq!(restored.pending_vector(), Some(0x21));
        assert_eq!(restored.read_data(false), 0xFF);
    }

    #[test]
    fn restore_rejects_bad_version() {
        let mut pic = Pic8259::new();
        let err = pic.restore_state(&[99]).unwrap_err();
        assert!(err.contains("versi"));
    }

    #[test]
    fn single_mode_skips_icw3() {
        let mut pic = Pic8259::new();
        pic.write_cmd(true, 0x13); // ICW1: SNGL=1, ICW4 dibutuhkan
        pic.write_data(true, 0x20); // ICW2
        pic.write_data(true, 0x01); // ICW4 (bukan ICW3)
        pic.write_data(true, 0x00); // IMR
        assert_eq!(pic.read_data(true), 0x00, "IMR ditulis, bukan ICW3");
        pic.raise(0);
        assert_eq!(pic.pending_vector(), Some(0x20));
    }

    #[test]
    fn poll_read_acknowledges() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        pic.write_data(true, 0x00);
        pic.raise(1);
        pic.write_cmd(true, 0x0C); // OCW3: poll
        assert_eq!(pic.read_cmd(true), 0x81, "level 1 + bit7");
        pic.write_cmd(true, 0x0A); // IRR
        assert_eq!(pic.read_cmd(true), 0x00, "IRR dikosongkan oleh poll");
        pic.write_cmd(true, 0x0B); // ISR
        assert_eq!(pic.read_cmd(true), 0x02, "pindah ke ISR");
    }

    #[test]
    fn in_service_blocks_lower_priority() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        pic.write_data(true, 0x00);
        pic.raise(3);
        assert_eq!(pic.acknowledge(), Some(0x23));
        pic.raise(5);
        assert_eq!(
            pic.pending_vector(),
            None,
            "prioritas lebih rendah diblokir"
        );
        pic.raise(1);
        assert_eq!(
            pic.pending_vector(),
            Some(0x21),
            "prioritas lebih tinggi lolos"
        );
    }

    #[test]
    fn restore_truncated_keeps_state() {
        let mut pic = Pic8259::new();
        init(&mut pic);
        pic.write_data(true, 0x00);
        pic.raise(4);
        let before = pic.pending_vector();
        let blob = pic.snapshot_state();
        assert!(pic.restore_state(&blob[..blob.len() - 3]).is_err());
        assert_eq!(pic.pending_vector(), before, "state utuh setelah gagal");
    }
}
