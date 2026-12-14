//! Design tokens Mivon — satu sumber kebenaran untuk warna, spacing, radius,
//! dan ukuran font. Semua panel memakai token ini agar tampilan konsisten.
//!
//! Palet: graphite/dark-navy, aksen electric blue, teks high-contrast rendah.

use gpui::Rgba;

/// Konversi literal hex `0xRRGGBB` → `Rgba`.
pub fn c(hex: u32) -> Rgba {
    gpui::rgb(hex)
}

// ── Warna latar ──
/// Latar aplikasi (paling gelap).
pub fn bg() -> Rgba {
    c(0x0f1117)
}
/// Latar surface (header, sidebar, statusbar).
pub fn surface() -> Rgba {
    c(0x151922)
}
/// Latar kartu/panel.
pub fn card() -> Rgba {
    c(0x1a1f2b)
}
/// Latar kartu alternatif (baris tabel, inset).
pub fn card_alt() -> Rgba {
    c(0x11151f)
}
/// Latar baris tabel saat kursor hover.
pub fn row_hover() -> Rgba {
    c(0x1f2634)
}

// ── Border ──
/// Border utama kartu.
pub fn border() -> Rgba {
    c(0x2a3040)
}
/// Border halus (pemisah header kartu).
pub fn border_soft() -> Rgba {
    c(0x1f2532)
}

// ── Teks ──
/// Teks utama.
pub fn text() -> Rgba {
    c(0xe6e9ef)
}
/// Teks sekunder.
pub fn text_muted() -> Rgba {
    c(0x94a3b8)
}
/// Teks dimensi/label.
pub fn text_dim() -> Rgba {
    c(0x64748b)
}

// ── Aksen & status ──
/// Aksen utama (electric blue).
pub fn accent() -> Rgba {
    c(0x0ea5e9)
}
/// Latar aksen lembut (item aktif).
pub fn accent_soft() -> Rgba {
    c(0x0b3b57)
}
/// Status sukses (muted green).
pub fn success() -> Rgba {
    c(0x22c55e)
}
/// Status peringatan (amber).
pub fn warn() -> Rgba {
    c(0xf59e0b)
}
/// Status gagal (restrained red).
pub fn danger() -> Rgba {
    c(0xef4444)
}
/// Latar status gagal gelap (badge kondisi kritis).
pub fn danger_soft() -> Rgba {
    c(0x7f1d1d)
}
/// Status kategorikal tambahan (violet) — mis. job flaky / laporan regresi.
pub fn violet() -> Rgba {
    c(0x8b5cf6)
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
