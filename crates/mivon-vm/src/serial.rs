//! UART 16550-compatible serial port — EMULATOR.md §9.1 (host terminal
//! stdio) dan dukungan `mivon emu --serial`.
//!
//! Register yang diemulasikan (COM1, I/O port `0x3F8..=0x3FF`):
//!
//! | Offset | Read            | Write           |
//! |--------|-----------------|-----------------|
//! | 0      | RBR             | THR / DLL       |
//! | 1      | IER             | IER / DLM       |
//! | 2      | IIR             | FCR             |
//! | 3      | LCR             | LCR             |
//! | 4      | MCR             | MCR             |
//! | 5      | LSR             | —               |
//! | 6      | MSR             | —               |
//! | 7      | SCR             | SCR             |
//!
//! Byte yang ditulis ke THR masuk ke `out` (selalu) dan, bila `stdio`
//! aktif, langsung ditulis ke stdout lalu di-flush — sehingga console
//! guest tampil live di terminal seperti `qemu -serial stdio`.

use std::collections::VecDeque;
use std::io::{self, Write};

/// Base I/O port COM1.
pub const COM1_BASE: u16 = 0x3F8;
/// Jumlah register UART yang diemulasikan.
pub const UART_REGS: u16 = 8;
/// Versi blob state UART (bump bila layout berubah).
const UART_SNAPSHOT_VER: u8 = 1;

/// State UART 16550 minimal (cukup untuk console TX + RX sederhana).
#[derive(Debug, Clone, Default)]
pub struct Serial16550 {
    /// Semua byte yang ditulis guest ke THR (riwayat, bukan konsumsi).
    pub out: Vec<u8>,
    /// Antrean byte input host → RBR.
    rx: VecDeque<u8>,
    /// Tulis byte THR langsung ke stdout (mode `--serial stdio`).
    stdio: bool,
    ier: u8,
    lcr: u8,
    mcr: u8,
    scr: u8,
    dll: u8,
    dlm: u8,
    /// Sudah pernah gagal menulis stdout (hindari spam error).
    write_failed: bool,
}

impl Serial16550 {
    pub fn new() -> Self {
        Self::default()
    }

    /// Aktifkan/matikan output live ke stdout.
    pub fn set_stdio(&mut self, on: bool) {
        self.stdio = on;
    }

    pub fn stdio(&self) -> bool {
        self.stdio
    }

    /// Tambahkan byte ke antrean RX (host → guest).
    pub fn push_rx(&mut self, byte: u8) {
        self.rx.push_back(byte);
    }

    /// Apakah ada byte RX yang belum dibaca.
    pub fn rx_pending(&self) -> bool {
        !self.rx.is_empty()
    }

    /// Divisor Latch Access Bit (LCR bit 7).
    fn dlab(&self) -> bool {
        self.lcr & 0x80 != 0
    }

    /// Baca register UART pada `offset` (0..=7). UART 8-bit: akses word/
    /// dword mengembalikan byte register di bit rendah (0 di bit atas).
    pub fn read(&mut self, offset: u16, _width: u8) -> u64 {
        if offset >= UART_REGS {
            return 0;
        }
        let value = match offset {
            0 => {
                if self.dlab() {
                    self.dll
                } else {
                    self.rx.pop_front().unwrap_or(0)
                }
            }
            1 => {
                if self.dlab() {
                    self.dlm
                } else {
                    self.ier
                }
            }
            // IIR: received-data-available (0x04) bila RX + IER ERBFI aktif,
            // selain itu tidak ada interrupt pending (bit 0 = 1).
            2 => {
                if self.irq_pending() {
                    0x04
                } else {
                    0x01
                }
            }
            3 => self.lcr,
            4 => self.mcr,
            // LSR: THRE (bit 5) + TEMT (bit 6) selalu siap; DR (bit 0) bila RX.
            5 => 0x60 | u8::from(self.rx_pending()),
            // MSR: CTS + DSR asserted (tanpa modem nyata).
            6 => 0x30,
            7 => self.scr,
            _ => 0,
        };
        value as u64
    }

    /// Tulis register UART pada `offset` (0..=7). `width > 1` menulis byte
    /// rendah saja (register UART 8-bit).
    pub fn write(&mut self, offset: u16, _width: u8, value: u64) {
        if offset >= UART_REGS {
            return;
        }
        let byte = value as u8;
        match offset {
            0 => {
                if self.dlab() {
                    self.dll = byte;
                } else {
                    self.emit(byte);
                }
            }
            1 => {
                if self.dlab() {
                    self.dlm = byte;
                } else {
                    self.ier = byte;
                }
            }
            // FCR ditulis, IIR dibaca — FCR tidak mempengaruhi emulasi ini.
            2 => {}
            3 => self.lcr = byte,
            4 => self.mcr = byte,
            5 => {}
            6 => {}
            7 => self.scr = byte,
            _ => {}
        }
    }

    /// Serialisasi state UART guest (tanpa `stdio` — itu konfigurasi host).
    /// Dipakai `X86Cpu::snapshot` agar restore tidak mengubah DLAB/LSR/RX.
    pub fn snapshot_state(&self) -> Vec<u8> {
        let mut w = crate::snapshot::Writer::new();
        w.u8(UART_SNAPSHOT_VER);
        w.u8(self.ier);
        w.u8(self.lcr);
        w.u8(self.mcr);
        w.u8(self.scr);
        w.u8(self.dll);
        w.u8(self.dlm);
        w.u32(self.rx.len() as u32);
        for byte in &self.rx {
            w.u8(*byte);
        }
        w.blob(&self.out);
        w.buf
    }

    /// Restore state hasil [`Serial16550::snapshot_state`]. `stdio` (host)
    /// dipertahankan; seluruh state guest diganti hanya bila blob valid.
    pub fn restore_state(&mut self, blob: &[u8]) -> Result<(), String> {
        use crate::snapshot::Reader;
        let mut r = Reader::new(blob);
        let ver = r.u8()?;
        if ver != UART_SNAPSHOT_VER {
            return Err(format!(
                "uart snapshot: versi {} (didukung {})",
                ver, UART_SNAPSHOT_VER
            ));
        }
        let ier = r.u8()?;
        let lcr = r.u8()?;
        let mcr = r.u8()?;
        let scr = r.u8()?;
        let dll = r.u8()?;
        let dlm = r.u8()?;
        let rx_len = r.u32()? as usize;
        // `r.bytes` memvalidasi panjang terhadap sisa blob SEBELUM alokasi —
        // snapshot rusak (rx_len raksasa) menghasilkan Err, bukan OOM.
        let rx_bytes = r.bytes(rx_len)?;
        let rx: VecDeque<u8> = rx_bytes.iter().copied().collect();
        let out = r.blob()?.to_vec();
        if !r.done() {
            return Err("uart snapshot: byte sisa setelah state".into());
        }
        self.ier = ier;
        self.lcr = lcr;
        self.mcr = mcr;
        self.scr = scr;
        self.dll = dll;
        self.dlm = dlm;
        self.rx = rx;
        self.out = out;
        Ok(())
    }

    /// Cek apakah IRQ pending: ada data RX DAN interrupt receive di-enable
    /// (IER bit 0 / ERBFI).
    pub fn irq_pending(&self) -> bool {
        self.rx_pending() && (self.ier & 0x01 != 0)
    }

    /// Nilai register IER (interrupt enable).
    pub fn ier(&self) -> u8 {
        self.ier
    }

    /// Dapatkan semua byte output console UART.
    pub fn console_output(&self) -> Vec<u8> {
        self.out.clone()
    }

    /// Reset output console.
    pub fn clear_output(&mut self) {
        self.out.clear();
    }

    fn emit(&mut self, byte: u8) {
        self.out.push(byte);
        if self.stdio {
            let mut stdout = io::stdout().lock();
            if let Err(e) = stdout.write_all(&[byte]).and_then(|()| stdout.flush()) {
                if !self.write_failed {
                    self.write_failed = true;
                    eprintln!("[serial] gagal menulis stdout: {}", e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_thr_captured_and_lsr_ready() {
        let mut uart = Serial16550::new();
        uart.write(0, 1, b'H' as u64);
        uart.write(0, 1, b'i' as u64);
        assert_eq!(uart.out, b"Hi");
        // THRE (bit 5) + TEMT (bit 6) selalu set, DR (bit 0) clear.
        assert_eq!(uart.read(5, 1), 0x60);
    }

    #[test]
    fn test_dlab_divisor_roundtrip() {
        let mut uart = Serial16550::new();
        // LCR bit 7 = DLAB → offset 0/1 menjadi DLL/DLM.
        uart.write(3, 1, 0x80);
        uart.write(0, 1, 0x01);
        uart.write(1, 1, 0x00);
        assert_eq!(uart.read(0, 1), 0x01);
        assert_eq!(uart.read(1, 1), 0x00);
        // Keluar dari DLAB → offset 0 kembali RBR (kosong).
        uart.write(3, 1, 0x03);
        assert_eq!(uart.read(0, 1), 0);
        assert_eq!(uart.read(3, 1), 0x03);
    }

    #[test]
    fn test_rx_byte_sets_data_ready() {
        let mut uart = Serial16550::new();
        uart.push_rx(b'Z');
        assert_eq!(uart.read(5, 1), 0x61, "DR + THRE + TEMT");
        assert_eq!(uart.read(0, 1), b'Z' as u64);
        assert_eq!(uart.read(5, 1), 0x60, "RX kosong → DR clear");
    }

    #[test]
    fn test_iir_no_pending_interrupt() {
        let mut uart = Serial16550::new();
        assert_eq!(uart.read(2, 1), 0x01);
    }

    #[test]
    fn test_irq_pending_requires_ier_receive_enable() {
        let mut uart = Serial16550::new();
        uart.push_rx(b'R');
        // IER bit 0 belum aktif → IRQ belum asserted, IIR = 0x01.
        assert!(!uart.irq_pending());
        assert_eq!(uart.read(2, 1), 0x01);
        // Aktifkan ERBFI (IER bit 0) → IRQ asserted, IIR = received-data (0x04).
        uart.write(1, 1, 0x01);
        assert_eq!(uart.ier(), 0x01);
        assert!(uart.irq_pending());
        assert_eq!(uart.read(2, 1), 0x04);
        // Baca RBR menghabiskan RX → IRQ hilang.
        assert_eq!(uart.read(0, 1), b'R' as u64);
        assert!(!uart.irq_pending());
        assert_eq!(uart.read(2, 1), 0x01);
    }

    #[test]
    fn test_word_read_returns_register_low_byte() {
        let mut uart = Serial16550::new();
        // `in ax, dx` dari LSR harus tetap melihat THRE/TEMT di bit rendah.
        assert_eq!(uart.read(5, 2), 0x60);
        assert_eq!(uart.read(5, 4), 0x60);
    }

    #[test]
    fn test_snapshot_state_roundtrip() {
        let mut uart = Serial16550::new();
        uart.write(3, 1, 0x80); // DLAB
        uart.write(0, 1, 0x01); // DLL
        uart.write(1, 1, 0x00); // DLM
        uart.write(3, 1, 0x03); // 8N1
        uart.write(0, 1, b'A' as u64);
        uart.push_rx(b'R');

        let blob = uart.snapshot_state();
        let mut restored = Serial16550::new();
        restored.restore_state(&blob).expect("restore UART");
        assert_eq!(restored.out, b"A");
        assert_eq!(restored.read(3, 1), 0x03, "LCR kembali");
        assert_eq!(restored.read(5, 1), 0x61, "DR + THRE + TEMT");
        assert_eq!(restored.read(0, 1), b'R' as u64, "RX kembali");
    }

    #[test]
    fn test_restore_rejects_huge_rx_len() {
        // Blob valid sampai rx_len, lalu rx_len raksasa tanpa byte → Err
        // (bukan alokasi OOM).
        let mut w = crate::snapshot::Writer::new();
        w.u8(UART_SNAPSHOT_VER);
        for _ in 0..6 {
            w.u8(0); // ier/lcr/mcr/scr/dll/dlm
        }
        w.u32(u32::MAX);
        let mut uart = Serial16550::new();
        let err = uart.restore_state(&w.buf).unwrap_err();
        assert!(err.contains("terpotong"), "pesan: {err}");
    }
}
