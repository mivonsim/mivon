//! Design system Mivon — graphite / dark navy, accent electric blue,
//! minimal animation, high-information density.

/// Warna aksen utama (electric blue).
pub const ACCENT_BLUE: &str = "#0ea5e9";
/// Warna background utama (graphite).
pub const BG_GRAPHITE: &str = "#171717";
/// Warna surface (dark neutral panels).
pub const SURFACE_DARK: &str = "#262626";
/// Warna border (thin, low contrast).
pub const BORDER_LOW: &str = "#404040";
/// Warna success (muted green).
pub const SUCCESS_GREEN: &str = "#4ade80";
/// Warna warning (amber).
pub const WARNING_AMBER: &str = "#f59e0b";
/// Warna failure (restrained red).
pub const FAILURE_RED: &str = "#ef4444";

/// Tema tampilan (digunakan oleh state::ThemeVariant).
pub struct Theme {
    pub variant: super::state::ThemeVariant,
}

impl Theme {
    pub fn default() -> Self {
        Self {
            variant: super::state::ThemeVariant::Dark,
        }
    }

    pub fn next(&mut self) {
        self.variant = self.variant.next();
    }

    pub fn label(&self) -> &'static str {
        self.variant.label()
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::default()
    }
}
