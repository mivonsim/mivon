//! Mivon Hardware Investigation Workbench — native GUI (gpui).
//!
//! Dipanggil via `mivon gui`. Tidak lagi ratatui TUI.
//! Semua operasi berat (compile/sim) dijalankan di worker thread;
//! hasil dikirim melalui channel dan dirender di gpui main thread.
//!
//! Tombol simulasi adalah visual placeholder. Aksi sebenarnya
//! dipicu melalui key binding (F7/F5/F8/F9/F10) yang akan di-handle
//! oleh gpui Action system dalam iterasi berikutnya.

pub mod app;
pub mod app_cmds;
pub mod backend;
pub mod diagnostics;
pub mod lsp_client;
pub mod navigation;
pub mod panels;
pub mod state;
pub mod syntax;
pub mod theme;
pub mod workspace;

pub use app::MivonApp;

use gpui::AppContext;

/// Jalankan aplikasi GUI native (blocking sampai keluar).
///
/// `targets`: file/direktori yang dibuka saat startup (opsional).
/// `max_time`: batas waktu simulasi default (ns).
/// `top`: top module name (opsional).
pub fn run_with_args(
    targets: Vec<std::path::PathBuf>,
    max_time: Option<u64>,
    top: Option<String>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    crate::diagnostics::install_panic_hook();
    crate::diagnostics::log("mivon-gui (gpui) start");

    // Rayon global pool dengan stack BESAR (16MB/worker) — cermin CLI.
    rayon::ThreadPoolBuilder::new()
        .stack_size(16 * 1024 * 1024)
        .thread_name(|i| format!("rayon-parse-{}", i))
        .build_global()
        .ok();
    crate::diagnostics::log("rayon pool 16MB siap");

    gpui::Application::new().run(move |cx: &mut gpui::App| {
        let bounds = gpui::Bounds::centered(
            None,
            gpui::size(px(1200.0), px(800.0)),
            cx,
        );

        cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_window, cx| {
                let targets = targets.clone();
                cx.new(|_cx| MivonApp::new_with_args(targets, max_time, top))
            },
        )
        .ok();

        cx.activate(true);
    });

    Ok(())
}

/// Jalankan GUI dengan argumen default (kosong — workspace kosong).
pub fn run() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_with_args(Vec::new(), None, None)
}

fn px(v: f32) -> gpui::Pixels {
    gpui::Pixels::from(v)
}
