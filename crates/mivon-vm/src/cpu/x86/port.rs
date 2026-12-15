//! I/O port (UART COM1, PIC 8259, PIT 8254) untuk X86Cpu.

use super::{COM1_BASE, PIC1_CMD, PIC1_DATA, PIC2_CMD, PIC2_DATA, PIT_CH0, PIT_CH1, PIT_CH2, PIT_CMD, UART_REGS, X86Cpu};
use crate::pic::Pic8259;
use crate::pit::Pit8254;

impl X86Cpu {
    /// Baca I/O port: UART COM1, PIC 8259, PIT 8254; port lain → 0.
    pub(crate) fn port_in(&mut self, port: u16, width: u8) -> u64 {
        let _ = width;
        if (COM1_BASE..COM1_BASE + UART_REGS).contains(&port) {
            return self.uart.read(port - COM1_BASE, width);
        }
        match port {
            PIC1_CMD => self.pic.read_cmd(true) as u64,
            PIC1_DATA => self.pic.read_data(true) as u64,
            PIC2_CMD => self.pic.read_cmd(false) as u64,
            PIC2_DATA => self.pic.read_data(false) as u64,
            PIT_CH0 => self.pit.read_data(0) as u64,
            PIT_CH1 => self.pit.read_data(1) as u64,
            PIT_CH2 => self.pit.read_data(2) as u64,
            _ => 0,
        }
    }

    /// Tulis I/O port: UART COM1, PIC 8259, PIT 8254; port lain diabaikan.
    pub(crate) fn port_out(&mut self, port: u16, width: u8, value: u64) {
        if (COM1_BASE..COM1_BASE + UART_REGS).contains(&port) {
            self.uart.write(port - COM1_BASE, width, value);
            return;
        }
        let b = value as u8;
        match port {
            PIC1_CMD => self.pic.write_cmd(true, b),
            PIC1_DATA => self.pic.write_data(true, b),
            PIC2_CMD => self.pic.write_cmd(false, b),
            PIC2_DATA => self.pic.write_data(false, b),
            PIT_CH0..=PIT_CH2 => self.pit.write_data((port - PIT_CH0) as u8, b),
            PIT_CMD => self.pit.write_cmd(b),
            _ => {}
        }
    }
}
