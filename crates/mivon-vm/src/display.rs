//! Display emulator — VGA text mode 80x25 framebuffer (EMULATOR.md §18).
//!
//! Menyediakan rendering teks VGA klasik ke framebuffer pixel, lalu menampilkan
//! di jendela grafis via `minifb`. Dipakai oleh CLI `mivon emu --window`.
//!
//! VGA text mode: buffer di `0xB8000` — setiap sel = 2 byte (char + attr).
//! Font monospace 8x16 bitmap di-embed sebagai const array (standard VGA ROM).
//!
//! Contoh:
//! ```text
//! use mivon_vm::display::{VgaDisplay, DisplayConfig};
//! let mut disp = VgaDisplay::new(DisplayConfig::default());
//! disp.write_char(0, 0, b'H', 0x07);  // 'H', white on black
//! disp.write_str(0, 0, "Hello, Mivon!", 0x0A);  // green
//! // disp.update() → render ke framebuffer + update window
//! ```

pub mod config;
pub mod vga;

#[cfg(test)]
pub mod tests;

pub use config::{
    DisplayConfig, VGA_BUFFER_ADDR, VGA_BUFFER_SIZE, VGA_CELL_SIZE, VGA_COLS, VGA_ROWS,
};
pub use config::{FB_H, FB_W, FONT_H, FONT_W, PIXEL_SCALE};
pub use vga::VgaDisplay;
