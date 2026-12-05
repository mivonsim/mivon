//! PIT 8254 — programmable interval timer (3 channel).
//!
//! Model minimal yang deterministik: satu "cycle" PIT = satu instruksi guest
//! (bukan waktu dinding), sehingga replay/snapshot tetap deterministik.
//! Channel 0 dipakai IRQ0; channel 1/2 hanya menyimpan state (refresh/speaker
//! tidak menghasilkan interrupt di PC).
//!
//! Port: data `0x40..=0x42`, command `0x43`.

pub const PIT_CH0: u16 = 0x40;
pub const PIT_CH1: u16 = 0x41;
pub const PIT_CH2: u16 = 0x42;
pub const PIT_CMD: u16 = 0x43;

const PIT_SNAPSHOT_VER: u8 = 1;

#[derive(Clone, Copy)]
struct PitChannel {
    reload: u16,
    counter: u32,
    mode: u8,
    /// 0 = latch, 1 = lo saja, 2 = hi saja, 3 = lo lalu hi.
    access: u8,
    /// 0 = menunggu byte lo, 1 = menunggu byte hi (access = 3).
    write_state: u8,
    /// 0 = menunggu byte lo, 1 = menunggu byte hi saat dibaca.
    read_state: u8,
    lo_latch: u8,
    latched: Option<u16>,
    running: bool,
}

impl PitChannel {
    fn reset() -> Self {
        Self {
            reload: 0,
            counter: 0,
            mode: 0,
            access: 3,
            write_state: 0,
            read_state: 0,
            lo_latch: 0,
            latched: None,
            running: false,
        }
    }

    fn write_cmd(&mut self, val: u8) {
        let access = (val >> 4) & 3;
        if access == 0 {
            // Latch counter; reset posisi baca lo/hi agar byte pertama = lo.
            self.latched = Some(self.counter as u16);
            self.read_state = 0;
            return;
        }
        self.access = access;
        self.mode = (val >> 1) & 7;
        self.write_state = 0;
    }

    fn write_data(&mut self, val: u8) {
        match self.access {
            1 => {
                self.reload = val as u16;
                self.start();
            }
            2 => {
                self.reload = (val as u16) << 8;
                self.start();
            }
            3 => {
                if self.write_state == 0 {
                    self.lo_latch = val;
                    self.write_state = 1;
                } else {
                    self.reload = (self.lo_latch as u16) | ((val as u16) << 8);
                    self.write_state = 0;
                    self.start();
                }
            }
            _ => {}
        }
    }

    fn start(&mut self) {
        // Count 0 = 65536 pada 8254 (bukan disable).
        self.counter = self.period();
        self.running = true;
    }

    fn period(&self) -> u32 {
        if self.reload == 0 {
            0x1_0000
        } else {
            self.reload as u32
        }
    }

    fn read_data(&mut self) -> u8 {
        // Latch harus melayani kedua byte (lo lalu hi); jangan `take()` di
        // byte pertama. Tanpa latch, baca counter langsung.
        let value = self.latched.unwrap_or(self.counter as u16);
        match self.access {
            1 => {
                self.latched = None;
                (value & 0xFF) as u8
            }
            2 => {
                self.latched = None;
                (value >> 8) as u8
            }
            3 => {
                if self.read_state == 0 {
                    self.read_state = 1;
                    (value & 0xFF) as u8
                } else {
                    self.read_state = 0;
                    self.latched = None;
                    (value >> 8) as u8
                }
            }
            _ => (value & 0xFF) as u8,
        }
    }

    /// Majukan `n` cycle; kembalikan jumlah wrap (pulse).
    fn tick(&mut self, n: u32) -> u32 {
        if !self.running {
            return 0;
        }
        let period = self.period();
        let mut pulses = 0;
        let mut left = n;
        while left > 0 {
            if self.counter == 0 {
                self.counter = period;
                pulses += 1;
                if !matches!(self.mode, 2 | 3) {
                    self.running = false;
                    break;
                }
            }
            let step = left.min(self.counter);
            self.counter -= step;
            left -= step;
            if self.counter == 0 {
                pulses += 1;
                if matches!(self.mode, 2 | 3) {
                    self.counter = period;
                } else {
                    // Mode one-shot (0/1/4/5): berhenti setelah satu pulse.
                    self.running = false;
                    break;
                }
            }
        }
        pulses
    }

    fn snapshot(&self, w: &mut crate::snapshot::Writer) {
        w.u16(self.reload);
        w.u32(self.counter);
        w.u8(self.mode);
        w.u8(self.access);
        w.u8(self.write_state);
        w.u8(self.read_state);
        w.u8(self.lo_latch);
        match self.latched {
            Some(v) => {
                w.u8(1);
                w.u16(v);
            }
            None => w.u8(0),
        }
        w.u8(self.running as u8);
    }

    fn restore(&mut self, r: &mut crate::snapshot::Reader) -> Result<(), String> {
        self.reload = r.u16()?;
        self.counter = r.u32()?;
        self.mode = r.u8()?;
        self.access = r.u8()?;
        self.write_state = r.u8()?;
        self.read_state = r.u8()?;
        self.lo_latch = r.u8()?;
        self.latched = if r.u8()? != 0 { Some(r.u16()?) } else { None };
        self.running = r.u8()? != 0;
        Ok(())
    }
}

/// Tiga channel PIT 8254.
#[derive(Clone)]
pub struct Pit8254 {
    channels: [PitChannel; 3],
    /// IRQ0 menunggu dikirim ke PIC.
    irq0_pending: bool,
}

impl Default for Pit8254 {
    fn default() -> Self {
        Self::new()
    }
}

impl Pit8254 {
    pub fn new() -> Self {
        Self {
            channels: [PitChannel::reset(); 3],
            irq0_pending: false,
        }
    }

    /// Tulis register command (port `0x43`).
    pub fn write_cmd(&mut self, val: u8) {
        let channel = (val >> 6) & 3;
        if channel == 3 {
            // Read-back command tidak dipakai boot awal.
            return;
        }
        self.channels[channel as usize].write_cmd(val);
    }

    /// Tulis data channel (port `0x40..=0x42`).
    pub fn write_data(&mut self, channel: u8, val: u8) {
        if let Some(ch) = self.channels.get_mut(channel as usize) {
            ch.write_data(val);
        }
    }

    /// Baca data channel (port `0x40..=0x42`).
    pub fn read_data(&mut self, channel: u8) -> u8 {
        self.channels
            .get_mut(channel as usize)
            .map(|ch| ch.read_data())
            .unwrap_or(0)
    }

    /// Majukan timer `n` cycle (1 cycle = 1 instruksi guest).
    pub fn tick(&mut self, n: u32) {
        if self.channels[0].tick(n) > 0 {
            self.irq0_pending = true;
        }
        let _ = self.channels[1].tick(n);
        let _ = self.channels[2].tick(n);
    }

    /// Ambil (dan bersihkan) status IRQ0.
    pub fn take_irq0(&mut self) -> bool {
        let p = self.irq0_pending;
        self.irq0_pending = false;
        p
    }

    pub fn snapshot_state(&self) -> Vec<u8> {
        let mut w = crate::snapshot::Writer::new();
        w.u8(PIT_SNAPSHOT_VER);
        for ch in &self.channels {
            ch.snapshot(&mut w);
        }
        w.u8(self.irq0_pending as u8);
        w.buf
    }

    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        let mut r = crate::snapshot::Reader::new(blob);
        let ver = r.u8()?;
        if ver != PIT_SNAPSHOT_VER {
            return Err(format!(
                "pit snapshot: versi {} (didukung {})",
                ver, PIT_SNAPSHOT_VER
            ));
        }
        let mut channels = self.channels;
        for ch in channels.iter_mut() {
            ch.restore(&mut r)?;
        }
        let irq0 = r.u8()? != 0;
        self.channels = channels;
        self.irq0_pending = irq0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_has_no_irq() {
        let mut pit = Pit8254::new();
        pit.tick(100_000);
        assert!(!pit.take_irq0());
    }

    #[test]
    fn mode2_pulses_on_reload() {
        let mut pit = Pit8254::new();
        pit.write_cmd(0x34); // ch0, lo/hi, mode 2
        pit.write_data(0, 0x04);
        pit.write_data(0, 0x00); // reload = 4
        assert!(!pit.take_irq0());
        pit.tick(3);
        assert!(!pit.take_irq0(), "belum wrap");
        pit.tick(1);
        assert!(pit.take_irq0(), "wrap di cycle ke-4");
    }

    #[test]
    fn latch_returns_stable_counter() {
        let mut pit = Pit8254::new();
        pit.write_cmd(0x34);
        pit.write_data(0, 0x10);
        pit.write_data(0, 0x00); // reload 16
        pit.tick(4);
        pit.write_cmd(0x00); // latch ch0
        let lo = pit.read_data(0);
        let hi = pit.read_data(0);
        assert_eq!(u16::from_le_bytes([lo, hi]), 12);
        pit.tick(1);
        assert_eq!(u16::from_le_bytes([pit.read_data(0), 0]), 0x0B);
    }

    #[test]
    fn snapshot_roundtrip_preserves_counter() {
        let mut pit = Pit8254::new();
        pit.write_cmd(0x34);
        pit.write_data(0, 0x20);
        pit.write_data(0, 0x00);
        pit.tick(5);
        let blob = pit.snapshot_state();
        let mut restored = Pit8254::new();
        restored.restore_state(&blob).unwrap();
        // Latch lalu bandingkan counter aktual (bukan sekadar status IRQ).
        pit.write_cmd(0x00);
        restored.write_cmd(0x00);
        let a = [pit.read_data(0), pit.read_data(0)];
        let b = [restored.read_data(0), restored.read_data(0)];
        assert_eq!(a, b, "counter PIT sama setelah restore");
        assert_eq!(u16::from_le_bytes(a), 0x1B, "0x20 - 5");
    }

    #[test]
    fn restore_rejects_bad_version() {
        let mut pit = Pit8254::new();
        assert!(pit.restore_state(&[42]).unwrap_err().contains("versi"));
    }

    #[test]
    fn zero_reload_means_65536() {
        let mut pit = Pit8254::new();
        pit.write_cmd(0x34);
        pit.write_data(0, 0x00);
        pit.write_data(0, 0x00); // reload 0 = 65536
        pit.tick(65_535);
        assert!(!pit.take_irq0(), "belum wrap");
        pit.tick(1);
        assert!(pit.take_irq0(), "wrap pada cycle 65536");
    }

    #[test]
    fn mode0_is_one_shot() {
        let mut pit = Pit8254::new();
        pit.write_cmd(0x30); // ch0, lo/hi, mode 0
        pit.write_data(0, 0x04);
        pit.write_data(0, 0x00);
        pit.tick(4);
        assert!(pit.take_irq0(), "pulse pertama");
        pit.tick(100);
        assert!(!pit.take_irq0(), "one-shot berhenti setelah pulse");
    }

    #[test]
    fn restore_truncated_keeps_state() {
        let mut pit = Pit8254::new();
        pit.write_cmd(0x34);
        pit.write_data(0, 0x10);
        pit.write_data(0, 0x00);
        pit.tick(3);
        let blob = pit.snapshot_state();
        assert!(pit.restore_state(&blob[..blob.len() - 2]).is_err());
        pit.write_cmd(0x00);
        let lo = pit.read_data(0);
        let hi = pit.read_data(0);
        assert_eq!(u16::from_le_bytes([lo, hi]), 13, "counter utuh");
    }
}
