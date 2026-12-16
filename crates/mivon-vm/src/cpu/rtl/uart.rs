//! Input host → device RTL (UART RX): push_uart_input, deliver_rx_byte,
//! uart_rx_idle.

use super::RtlLinkedCpu;

impl RtlLinkedCpu {
    /// Input host → device RTL (UART RX): antre byte; di-deliver ke `rx_wr`/
    /// `rx_din` saat UART RTL kosong (`rx_pending` = 0) — satu byte per
    /// read-clear. Menjadikan device bidirectional (console input).
    pub fn push_uart_input(&mut self, bytes: &[u8]) {
        self.pending_rx.extend(bytes.iter().copied());
    }

    /// Deliver byte input berikutnya ke port RX RTL: naikkan `rx_wr` (level,
    /// `rx_wr_high` ditandai — step() menurunkannya 1 posedge setelah latch
    /// UART agar byte berikutnya membuat edge baru).
    pub(crate) fn engine_deliver_rx_byte(&mut self) {
        let (Some(din), Some(wr)) = (self.ports.uart_rx_din, self.ports.uart_rx_wr) else {
            return;
        };
        if let Some(b) = self.pending_rx.pop_front() {
            self.engine_poke_val(din, b as u64);
            self.engine_poke(wr, 1);
            self.rx_wr_high = true;
        }
    }

    /// UART RTL siap menerima byte berikutnya (pending kosong).
    pub(crate) fn engine_uart_rx_idle(&self) -> bool {
        self.ports
            .uart_rx_pending
            .map(|id| !self.engine_bit(id))
            .unwrap_or(false)
    }
}
