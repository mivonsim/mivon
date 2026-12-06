//! Mivon Hardware Investigation Workbench — native GUI (gpui).
//!
//! Dipanggil via `mivon gui`. Tidak lagi ratatui TUI.
//! Semua operasi berat (compile/sim) dijalankan di worker thread;
//! hasil dikirim melalui channel dan dirender di gpui main thread.
//!
//! Key binding F7/F5/F8/F9/F10 dikirim sebagai GuiEvent melalui channel
//! global (static Mutex), lalu diproses oleh MivonApp::poll_events() → app_cmds.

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

use gpui::{AppContext, KeyBinding};
use std::sync::Mutex;

static GUI_EVENT_TX: Mutex<Option<std::sync::mpsc::Sender<crate::state::GuiEvent>>> =
    Mutex::new(None);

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
                let app = MivonApp::new_with_args(targets.clone(), max_time, top.clone());
                let tx = app.tx();
                *GUI_EVENT_TX.lock().unwrap() = Some(tx);
                cx.new(move |_cx| app)
            },
        )
        .ok();

        // Key binding untuk kontrol simulasi — mengirim GuiEvent melalui channel global.
        cx.bind_keys([
            KeyBinding::new("f7", app::CompileAction, None),
            KeyBinding::new("f5", app::RunAction, None),
            KeyBinding::new("f8", app::PauseAction, None),
            KeyBinding::new("f9", app::StopAction, None),
            KeyBinding::new("f10", app::RestartAction, None),
        ]);

        // Action handler — kirim GuiEvent via global tx, diproses di poll_events().
        use crate::state::GuiEvent;
        cx.on_action::<app::CompileAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::CompileRequested);
            }
        });
        cx.on_action::<app::RunAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::RunRequested);
            }
        });
        cx.on_action::<app::PauseAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::PauseRequested);
            }
        });
        cx.on_action::<app::StopAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::StopRequested);
            }
        });
        cx.on_action::<app::RestartAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::RestartRequested);
            }
        });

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
