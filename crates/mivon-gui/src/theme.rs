//! Design tokens Mivon — satu sumber kebenaran untuk warna, spacing, radius,
//! dan ukuran font.
//!
//! Palet monokrom (hitam/putih/abu-abu). Mode gelap (hitam) adalah default;
//! mode terang (putih) dapat dipilih lewat `set_mode`. Semua panel memakai
//! token ini — tidak ada hex langsung di komponen.

use gpui::Rgba;
use std::sync::atomic::{AtomicU8, Ordering};

/// Varian tema tampilan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Mode malam (default): latar hitam, teks putih.
    #[default]
    Dark,
    /// Mode terang: latar putih, teks hitam.
    Light,
    /// Kontras tinggi: hitam/putih penuh, border putih.
    HighContrast,
}

static MODE: AtomicU8 = AtomicU8::new(0);

/// Ubah mode tema global. Semua pemanggilan token berikutnya mengikuti mode.
pub fn set_mode(mode: Mode) {
    MODE.store(
        match mode {
            Mode::Dark => 0,
            Mode::Light => 1,
            Mode::HighContrast => 2,
        },
        Ordering::Relaxed,
    );
}

/// Mode tema aktif.
pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::Light,
        2 => Mode::HighContrast,
        _ => Mode::Dark,
    }
}

/// Konversi literal hex `0xRRGGBB` → `Rgba`.
pub fn c(hex: u32) -> Rgba {
    gpui::rgb(hex)
}

fn pick(dark: u32, light: u32, hc: u32) -> Rgba {
    match mode() {
        Mode::Dark => c(dark),
        Mode::Light => c(light),
        Mode::HighContrast => c(hc),
    }
}

// ── Warna latar ──
/// Latar aplikasi (paling gelap di mode gelap, putih di mode terang).
pub fn bg() -> Rgba {
    pick(0x000000, 0xffffff, 0x000000)
}
/// Latar surface (header, sidebar, statusbar).
pub fn surface() -> Rgba {
    pick(0x0a0a0a, 0xf7f7f7, 0x000000)
}
/// Latar kartu/panel.
pub fn card() -> Rgba {
    pick(0x121212, 0xffffff, 0x000000)
}
/// Latar kartu alternatif (baris tabel, inset).
pub fn card_alt() -> Rgba {
    pick(0x0d0d0d, 0xf2f2f2, 0x0a0a0a)
}
/// Latar baris tabel saat kursor hover.
pub fn row_hover() -> Rgba {
    pick(0x1f1f1f, 0xe8e8e8, 0x262626)
}

// ── Border ──
/// Border utama kartu.
pub fn border() -> Rgba {
    pick(0x2a2a2a, 0xd4d4d4, 0xffffff)
}
/// Border halus (pemisah header kartu).
pub fn border_soft() -> Rgba {
    pick(0x1c1c1c, 0xe5e5e5, 0x808080)
}

// ── Teks ──
/// Teks utama.
pub fn text() -> Rgba {
    pick(0xffffff, 0x000000, 0xffffff)
}
/// Teks sekunder.
pub fn text_muted() -> Rgba {
    pick(0xb3b3b3, 0x4d4d4d, 0xffffff)
}
/// Teks dimensi/label.
pub fn text_dim() -> Rgba {
    pick(0x737373, 0x808080, 0xb3b3b3)
}

// ── Aksen & status (monokrom) ──
/// Aksen utama (putih di mode gelap, hitam di mode terang).
pub fn accent() -> Rgba {
    pick(0xffffff, 0x000000, 0xffffff)
}
/// Latar aksen lembut (item aktif).
pub fn accent_soft() -> Rgba {
    pick(0x1a1a1a, 0xe6e6e6, 0x262626)
}
/// Status sukses — monokrom; dibedakan lewat ikon/label, bukan hue.
pub fn success() -> Rgba {
    pick(0xffffff, 0x000000, 0xffffff)
}
/// Status peringatan — monokrom.
pub fn warn() -> Rgba {
    pick(0xd9d9d9, 0x333333, 0xffffff)
}
/// Status gagal — monokrom (kontras tinggi + label ERR).
pub fn danger() -> Rgba {
    pick(0xffffff, 0x000000, 0xffffff)
}
/// Latar status gagal gelap (badge kondisi kritis).
pub fn danger_soft() -> Rgba {
    pick(0x1f1f1f, 0xe0e0e0, 0x262626)
}
/// Status kategorikal tambahan — monokrom (violet dihapus).
pub fn violet() -> Rgba {
    pick(0xb3b3b3, 0x4d4d4d, 0xd9d9d9)
}

// ── Spacing (piksel) ──
pub const SP1: f32 = 4.0;
pub const SP2: f32 = 8.0;
pub const SP3: f32 = 12.0;
pub const SP4: f32 = 16.0;
pub const SP6: f32 = 24.0;

// ── Radius ──
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 12.0;

// ── Ukuran font ──
pub const FONT_XS: f32 = 11.0;
pub const FONT_SM: f32 = 12.0;
pub const FONT_MD: f32 = 13.0;
pub const FONT_LG: f32 = 15.0;
pub const FONT_XL: f32 = 20.0;
