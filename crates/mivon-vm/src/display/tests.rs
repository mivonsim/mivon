//! Uji unit `VgaDisplay` + `DisplayConfig`.

#[cfg(test)]
mod tests {
    use super::super::config::{DisplayConfig, VGA_BUFFER_SIZE, VGA_COLS, VGA_ROWS};
    use super::super::vga::VgaDisplay;

    #[test]
    fn test_vga_display_new_has_blank_screen() {
        let disp = VgaDisplay::new(DisplayConfig::default());
        assert_eq!(disp.vga_buffer().len(), VGA_BUFFER_SIZE);
        // Semua cell = spasi (0x20) + attr default 0x07
        for i in (0..VGA_BUFFER_SIZE).step_by(2) {
            assert_eq!(disp.vga_buffer()[i], b' ');
            assert_eq!(disp.vga_buffer()[i + 1], 0x07);
        }
    }

    #[test]
    fn test_vga_write_char() {
        let mut disp = VgaDisplay::new(DisplayConfig::default());
        disp.write_char(0, 0, b'H', 0x07);
        assert_eq!(disp.vga_buffer()[0], b'H');
        assert_eq!(disp.vga_buffer()[1], 0x07);
    }

    #[test]
    fn test_vga_write_str() {
        let mut disp = VgaDisplay::new(DisplayConfig::default());
        disp.write_str(0, 0, "Hello, Mivon!", 0x0A);
        let s: String = disp
            .vga_buffer()
            .chunks(2)
            .take(13)
            .map(|c| c[0] as char)
            .collect();
        assert_eq!(s, "Hello, Mivon!");
    }

    #[test]
    fn test_vga_render_framebuffer() {
        let mut disp = VgaDisplay::new(DisplayConfig::default());
        disp.write_char(0, 0, b'H', 0x07);
        disp.render();
        assert!(!disp.framebuffer().is_empty());
    }

    #[test]
    fn test_vga_palette_colors() {
        let mut disp = VgaDisplay::new(DisplayConfig::default());
        disp.write_char(0, 0, b'A', 0x0A); // green on black
        disp.render();
        let bg = disp.framebuffer()[0];
        assert_eq!(bg, 0x000000);
    }

    #[test]
    fn test_vga_scroll_up() {
        let mut disp = VgaDisplay::new(DisplayConfig::default());
        disp.write_str(0, VGA_ROWS - 1, "bottom", 0x07);
        disp.scroll_up();
        // 'b' geser dari baris terakhir ke baris VGA_ROWS-2
        assert_eq!(disp.vga_buffer()[(VGA_ROWS - 2) * VGA_COLS * 2], b'b');
        // baris terakhir kembali kosong
        assert_eq!(disp.vga_buffer()[(VGA_ROWS - 1) * VGA_COLS * 2], b' ');
    }

    #[test]
    fn test_vga_clear() {
        let mut disp = VgaDisplay::new(DisplayConfig::default());
        disp.write_char(0, 0, b'X', 0x07);
        disp.clear();
        assert_eq!(disp.vga_buffer()[0], b' ');
    }

    #[test]
    fn test_display_config_default() {
        let cfg = DisplayConfig::default();
        assert_eq!(cfg.title, "Mivon Emulator");
        assert_eq!(cfg.scale, 2);
        assert_eq!(cfg.bg_color, 0x000000);
    }
}
