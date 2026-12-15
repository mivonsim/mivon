//! OpenSBI Interface
//! OpenSBI Interface — Firmware untuk boot Linux pada RISC-V.
//!
//! OpenSBI menyediakan layanan SBI (Supervisor Binary Interface) yang dibutuhkan
//! kernel Linux untuk berjalan pada hardware RISC-V:
//!   - Timer: set_timer, time
//!   - Console: console_putchar, console_getchar
//!   - IPI: sender_ipi
//!   - Reset: system_reset
//!   - RFENCE: rfence_i, rfence_g, hfence_gv, hfence_vv
//!
//! OpenSBI dieksekusi di mode M (Machine), dan mengekspos layanan lewat
//! ECALL (Environment Call) dengan argumen di register a7 (function ID)
//! dan a0-a6 (argument).

/// SBI function IDs.
pub const SBI_SET_TIMER: usize = 0;
pub const SBI_CONSOLE_PUTCHAR: usize = 1;
pub const SBI_CONSOLE_GETCHAR: usize = 2;
pub const SBI_CLEAR_IPI: usize = 3;
pub const SBI_SEND_IPI: usize = 4;
pub const SBI_SYSTEM_RESET: usize = 8;

/// SBI return values.
pub const SBI_ERR_INVALID_ADDR: i64 = -1;
pub const SBI_ERR_INVALID_VAL: i64 = -2;
pub const SBI_ERR_NOT_SUPPORTED: i64 = -3;
pub const SBI_ERR_INVALID_STATE: i64 = -4;
pub const SBI_ERR_FAILED: i64 = -5;
pub const SBI_ERR_NOT_READY: i64 = -6;
pub const SBI_ERR_BAD_ADDRESS: i64 = -7;
pub const SBI_ERR_ALREADY_AVAILABLE: i64 = -8;
pub const SBI_ERR_ALREADY_STARTED: i64 = -9;
pub const SBI_ERR_ALREADY_STOPPED: i64 = -10;
pub const SBI_ERR_NO_SYNC: i64 = -11;
pub const SBI_ERR_UNKNOWN_IPI: i64 = -12;
pub const SBI_ERR_UNSUPPORTED_EXT: i64 = -63;
pub const SBI_ERR_UNSUPPORTED_VER: i64 = -64;

/// OpenSBI state.
pub struct OpenSBI {
    /// Timer compare value (for set_timer).
    timer_cmp: u64,
    /// Current time (from CLINT MTIME).
    current_time: u64,
    /// Console output buffer.
    console_out: Vec<u8>,
    /// Whether stdio is enabled.
    stdio: bool,
}

impl OpenSBI {
    pub fn new() -> Self {
        Self {
            timer_cmp: u64::MAX,
            current_time: 0,
            console_out: Vec::new(),
            stdio: false,
        }
    }

    /// Set timer compare value.
    pub fn set_timer(&mut self, stime_value: u64) -> Result<(), String> {
        self.timer_cmp = stime_value;
        Ok(())
    }

    /// Console putchar — tulis satu karakter ke console.
    pub fn console_putchar(&mut self, ch: u8) -> Result<(), String> {
        self.console_out.push(ch);
        if self.stdio {
            use std::io::Write;
            let _ = std::io::stdout().write_all(&[ch]);
            let _ = std::io::stdout().flush();
        }
        Ok(())
    }

    /// Console getchar — baca satu karakter dari input (tidak diimplementasikan penuh).
    pub fn console_getchar(&mut self) -> Result<u8, String> {
        // Tidak ada input untuk saat ini.
        Err(SBI_ERR_NOT_SUPPORTED.to_string())
    }

    /// Clear IPI for a hart.
    pub fn clear_ipi(&mut self, _hart_id: usize) -> Result<(), String> {
        Ok(())
    }

    /// Send IPI to a hart.
    pub fn send_ipi(&mut self, _hart_mask: u64) -> Result<(), String> {
        Ok(())
    }

    /// System reset.
    pub fn system_reset(&mut self, _reset_type: u32, _reset_reason: u32) -> Result<(), String> {
        Ok(())
    }

    /// Handle ECALL (Environment Call) dari guest OS.
    /// a7 = function ID, a0-a6 = arguments.
    pub fn ecall(
        &mut self,
        func_id: usize,
        arg0: usize,
        arg1: usize,
        _arg2: usize,
        _arg3: usize,
        _arg4: usize,
        _arg5: usize,
        _arg6: usize,
    ) -> Result<i64, String> {
        match func_id {
            SBI_SET_TIMER => {
                self.set_timer(arg0 as u64)?;
                Ok(0)
            }
            SBI_CONSOLE_PUTCHAR => {
                self.console_putchar(arg0 as u8)?;
                Ok(0)
            }
            SBI_CONSOLE_GETCHAR => {
                self.console_getchar()?;
                Ok(0)
            }
            SBI_CLEAR_IPI => {
                self.clear_ipi(arg0)?;
                Ok(0)
            }
            SBI_SEND_IPI => {
                self.send_ipi(arg0 as u64)?;
                Ok(0)
            }
            SBI_SYSTEM_RESET => {
                self.system_reset(arg0 as u32, arg1 as u32)?;
                Ok(0)
            }
            _ => Err(format!("SBI: unknown function ID {}", func_id)),
        }
    }

    /// Update current time (dipanggil dari CLINT MTIME).
    pub fn update_time(&mut self, time: u64) {
        self.current_time = time;
    }

    /// Check if timer should fire (time >= timer_cmp).
    pub fn timer_should_fire(&self) -> bool {
        self.current_time >= self.timer_cmp
    }

    /// Dapatkan output console.
    pub fn console_output(&self) -> Vec<u8> {
        self.console_out.clone()
    }

    /// Aktifkan stdio output.
    pub fn set_stdio(&mut self, on: bool) {
        self.stdio = on;
    }
}

impl Default for OpenSBI {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opensbi_set_timer() {
        let mut opensbi = OpenSBI::new();
        opensbi.set_timer(1000).unwrap();
        assert!(!opensbi.timer_should_fire());
        opensbi.update_time(2000);
        assert!(opensbi.timer_should_fire());
    }

    #[test]
    fn opensbi_console_putchar() {
        let mut opensbi = OpenSBI::new();
        opensbi.console_putchar(b'A').unwrap();
        opensbi.console_putchar(b'B').unwrap();
        let output = opensbi.console_output();
        assert_eq!(output, vec![b'A', b'B']);
    }

    #[test]
    fn opensbi_ecall_set_timer() {
        let mut opensbi = OpenSBI::new();
        let result = opensbi.ecall(SBI_SET_TIMER, 5000, 0, 0, 0, 0, 0, 0);
        assert!(result.is_ok());
        assert!(!opensbi.timer_should_fire());
        opensbi.update_time(6000);
        assert!(opensbi.timer_should_fire());
    }
}
