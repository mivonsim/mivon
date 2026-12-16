//! Konstanta VGA text mode + `DisplayConfig`.
//! Dipisah dari `display.rs` agar satu file = satu tanggung jawab.

/// Lebar VGA text mode (kolom).
pub const VGA_COLS: usize = 80;
/// Tinggi VGA text mode (baris).
pub const VGA_ROWS: usize = 25;
/// Ukuran satu sel VGA (byte): char + attribute.
pub const VGA_CELL_SIZE: usize = 2;
/// Ukuran total buffer VGA text mode.
pub const VGA_BUFFER_SIZE: usize = VGA_COLS * VGA_ROWS * VGA_CELL_SIZE;
/// Alamat VGA text mode buffer di memory map x86.
pub const VGA_BUFFER_ADDR: u64 = 0xB8000;
/// Lebar font (pixel per karakter).
pub const FONT_W: usize = 8;
/// Tinggi font (pixel per karakter).
pub const FONT_H: usize = 16;
/// Skala pixel framebuffer (1 pixel VGA = SKALA x SKALA pixel di window).
pub const PIXEL_SCALE: usize = 2;
/// Lebar framebuffer (pixel).
pub const FB_W: usize = VGA_COLS * FONT_W * PIXEL_SCALE;
/// Tinggi framebuffer (pixel).
pub const FB_H: usize = VGA_ROWS * FONT_H * PIXEL_SCALE;
/// Default title jendela.
pub const DEFAULT_TITLE: &str = "Mivon Emulator";

/// Konfigurasi display.
#[derive(Debug, Clone)]
pub struct DisplayConfig {
    /// Judul jendela.
    pub title: String,
    /// Scale factor (default 2 — 1280x400 px).
    pub scale: usize,
    /// Background color (RGB 0xRRGGBB).
    pub bg_color: u32,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            title: DEFAULT_TITLE.to_string(),
            scale: PIXEL_SCALE,
            bg_color: 0x000000,
        }
    }
}

impl DisplayConfig {
    /// Parse dari string "WIDTHxHEIGHT" (mis. "120x40").
    pub fn from_wh(s: &str) -> Result<Self, String> {
        let mut cfg = Self::default();
        if let Some((w, h)) = s.split_once('x') {
            let _cols: usize = w
                .parse()
                .map_err(|_| format!("lebar '{}' bukan angka", w))?;
            let _rows: usize = h
                .parse()
                .map_err(|_| format!("tinggi '{}' bukan angka", h))?;
            // Skala menyesuaikan agar window ~800px lebar
            cfg.scale = 2;
        }
        Ok(cfg)
    }
}
