//! Mivon Hardware Investigation Workbench — native GUI (gpui).
//!
//! Mivon GUI 2.0: 4 workspace (EDITOR, SIMULATION, SYNTHESIS, VM) dengan
//! 50 halaman navigasi. Desain: `doc/design_gui/`.
//! Semua operasi berat (compile/sim/synth/formal) dijalankan di worker thread;
//! hasil dikirim melalui channel dan dirender di gpui main thread.

pub mod app;
pub mod app_cmds;
pub mod backend;
pub mod derive;
pub mod diagnostics;
pub mod lsp_client;
pub mod shell;
pub mod state;
pub mod syntax;
pub mod theme;
pub mod ui;
pub mod workspaces;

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
        let bounds = gpui::Bounds::centered(None, gpui::size(px(1280.0), px(820.0)), cx);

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

        cx.bind_keys([
            KeyBinding::new("f7", app::CompileAction, None),
            KeyBinding::new("f6", app::SynthAction, None),
            KeyBinding::new("f5", app::RunAction, None),
            KeyBinding::new("f8", app::PauseAction, None),
            KeyBinding::new("f9", app::StopAction, None),
            KeyBinding::new("f10", app::RestartAction, None),
            KeyBinding::new("ctrl-shift-p", app::TogglePaletteAction, None),
            KeyBinding::new("ctrl-shift-f", app::FormatAction, None),
            KeyBinding::new("ctrl-shift-g", app::GenerateAction, None),
            KeyBinding::new("ctrl-s", app::SaveAction, None),
            KeyBinding::new("ctrl-t", app::ThemeAction, None),
            KeyBinding::new("ctrl-shift-v", app::FormalAction, None),
        ]);

        use crate::state::GuiEvent;
        cx.on_action::<app::CompileAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::CompileRequested);
            }
        });
        cx.on_action::<app::SynthAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::SynthRequested);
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
        cx.on_action::<app::TogglePaletteAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::TogglePaletteRequested);
            }
        });
        cx.on_action::<app::FormatAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::FormatRequested);
            }
        });
        cx.on_action::<app::GenerateAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::GenerateRequested);
            }
        });
        cx.on_action::<app::SaveAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::SaveRequested);
            }
        });
        cx.on_action::<app::ThemeAction>(|_, _cx| {
            let next = match crate::theme::mode() {
                crate::theme::Mode::Dark => crate::theme::Mode::Light,
                crate::theme::Mode::Light => crate::theme::Mode::HighContrast,
                crate::theme::Mode::HighContrast => crate::theme::Mode::Dark,
            };
            crate::theme::set_mode(next);
        });
        cx.on_action::<app::FormalAction>(|_, _cx| {
            if let Some(tx) = GUI_EVENT_TX.lock().unwrap().as_ref() {
                let _ = tx.send(GuiEvent::FormalRequested);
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
