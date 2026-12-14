//! Komponen UI reusable untuk Mivon GUI.
//!
//! Semua panel dibangun dari komponen ini agar spacing, border, dan warna
//! konsisten. Komponen bersifat murni (tidak menyentuh state global).

pub mod card;
pub mod controls;
pub mod table;

pub use card::{panel, section};
pub use controls::{divider, kv_row, pill, stat_row, status_dot, tab_label};
pub use table::{body_row, header_row, selected_row};
