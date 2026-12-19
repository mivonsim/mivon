//! Fungsi trigger aksi GUI (dipindah dari app.rs agar app.rs ringkas).
//! Semua memutar state GuiState dan memanggil backend via channel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::backend::{spawn_compile, spawn_formal, spawn_sim, spawn_synth, DebugConfig};
use super::state::GuiState;

/// Buka folder project (paksa direktori kerja saat ini sebagai project).
pub fn trigger_open_project(state: &mut GuiState) {
    let dir = std::env::current_dir().unwrap_or_default();
    let name = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Project".to_string());
    let name_clone = name.clone();
    let dir_clone = dir.clone();
    let files = super::backend::scan_tree(&dir);
    state.project_name = name;
    state.project_root = Some(dir_clone.clone());
    state.files = files;
    state.compile_info = None;
    state.signals.clear();
    state.diagnostics.clear();
    state.log(format!("📂 Project dibuka: {}", name_clone));
    crate::state::save_workspace(state);
}

/// Compile + elaborate semua file .sv/.svh di pohon project.
pub fn trigger_compile(state: &mut GuiState) {
    if state.project_root.is_none() {
        state.log("⚠ Buka project dulu (Ctrl+O)");
        return;
    }
    let paths = state.collect_sv_files();
    if paths.is_empty() {
        state.log("⚠ Tidak ada file .sv/.svh");
        return;
    }
    state.log(format!("🔨 Compile {} file...", paths.len()));
    state.diagnostics.clear();
    let tx = state.tx.clone();
    let project_root = state.project_root.clone();
    spawn_compile(tx, paths, project_root);
}

/// Jalankan simulasi pada design ter-compile.
pub fn trigger_run(state: &mut GuiState) {
    if state.is_paused {
        state.pause_flag.store(false, Ordering::Relaxed);
        state.is_running = true;
        state.is_paused = false;
        state.log("▶ Resume simulasi...");
        return;
    }
    if state.is_running {
        return;
    }
    state.pause_flag.store(false, Ordering::Relaxed);
    state.cancel_flag.store(false, Ordering::Relaxed);

    let Some(_design) = state.design.clone() else {
        state.log("⚠ Compile dulu sebelum run");
        return;
    };
    state.prev_waveform = state.waveform.clone();
    state.log(format!("▶ Simulasi (T={}, top=design)...", state.max_time));
    state.is_running = true;
    state.is_paused = false;
    let max_time = state.max_time;
    let tx = state.tx.clone();
    let cancel = state.cancel_flag.clone();
    let pause = state.pause_flag.clone();
    let debug = DebugConfig {
        breakpoints: state.breakpoints.clone(),
        watchpoints: state.watchpoints.clone(),
        enabled: state.debug_mode,
    };
    spawn_sim(tx, _design, max_time, cancel, pause, debug);
}

/// Jeda simulasi yang berjalan (Pause).
pub fn trigger_pause(state: &mut GuiState) {
    if !state.is_running || state.is_paused {
        return;
    }
    state.pause_flag.store(true, Ordering::Relaxed);
    state.is_paused = true;
    state.log("⏸ Simulasi dijeda (Pause).");
}

/// Hentikan simulasi yang berjalan.
pub fn trigger_stop(state: &mut GuiState) {
    if !state.is_running {
        return;
    }
    state.cancel_flag.store(true, Ordering::Relaxed);
    state.pause_flag.store(false, Ordering::Relaxed);
    state.is_running = false;
    state.is_paused = false;
}

/// Reset simulasi.
pub fn trigger_reset(state: &mut GuiState) {
    if state.is_running || state.is_paused {
        state.cancel_flag.store(true, Ordering::Relaxed);
        state.pause_flag.store(false, Ordering::Relaxed);
        state.is_running = false;
        state.is_paused = false;
    }
    state.cancel_flag = Arc::new(AtomicBool::new(false));
    state.pause_flag = Arc::new(AtomicBool::new(false));
    state.log("⟲ Reset simulasi (siap untuk run baru).");
}

/// Restart simulasi.
pub fn trigger_restart(state: &mut GuiState) {
    state.cancel_flag.store(true, Ordering::Relaxed);
    state.pause_flag.store(false, Ordering::Relaxed);
    state.is_running = false;
    state.is_paused = false;
    state.cancel_flag = Arc::new(AtomicBool::new(false));
    state.pause_flag = Arc::new(AtomicBool::new(false));

    let Some(_design) = state.design.clone() else {
        state.log("⚠ Tidak ada design ter-elaborasi (F7 Compile dulu)");
        return;
    };
    state.prev_waveform = state.waveform.clone();
    state.log(format!("⟲ Restart simulasi (T={})...", state.max_time));
    state.is_running = true;
    state.is_paused = false;
    let max_time = state.max_time;
    let tx = state.tx.clone();
    let cancel = state.cancel_flag.clone();
    let pause = state.pause_flag.clone();
    let debug = DebugConfig {
        breakpoints: state.breakpoints.clone(),
        watchpoints: state.watchpoints.clone(),
        enabled: state.debug_mode,
    };
    spawn_sim(tx, _design, max_time, cancel, pause, debug);
}

/// Format file aktif.
pub fn trigger_format(_state: &mut GuiState) {
    // TODO: implementasi format untuk gpui
}

/// Jalankan sintesis pada design ter-elaborasi.
pub fn trigger_synth(state: &mut GuiState) {
    let Some(_design) = state.design.clone() else {
        state.log("⚠ Sintesis: belum ada design ter-elaborasi (F7 Compile dulu)");
        return;
    };
    state.log("⚙️ Sintesis design...");
    let tx = state.tx.clone();
    let project_root = state.project_root.clone();
    spawn_synth(tx, _design, project_root);
}

/// Jalankan formal verification (BMC) pada design ter-elaborasi.
pub fn trigger_formal(state: &mut GuiState) {
    let Some(_design) = state.design.clone() else {
        state.log("⚠ Formal: belum ada design ter-elaborasi (F7 Compile dulu)");
        return;
    };
    state.log("🔍 Formal verification (BMC)...");
    let tx = state.tx.clone();
    spawn_formal(tx, _design);
}

/// Jalankan perintah terminal (input bar).
pub fn trigger_terminal(_state: &mut GuiState, _cmd: String) {
    // TODO: implementasi terminal untuk gpui
}

/// Jalankan perintah debugger dari input panel debugger atau terminal.
pub fn trigger_debug_cmd(_state: &mut GuiState, _cmd: String) -> bool {
    false
}

/// Generate .sv/.svh dari file .mv/.mvh aktif.
pub fn trigger_generate(_state: &mut GuiState) {
    // TODO: implementasi generate untuk gpui
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> GuiState {
        GuiState::new()
    }

    #[test]
    fn trigger_reset_clears_running_and_paused() {
        let mut s = test_state();
        s.is_running = true;
        s.is_paused = true;
        s.cancel_flag.store(true, Ordering::Relaxed);
        s.pause_flag.store(true, Ordering::Relaxed);
        trigger_reset(&mut s);
        assert!(!s.is_running, "is_running harus false setelah reset");
        assert!(!s.is_paused, "is_paused harus false setelah reset");
        assert!(
            !s.cancel_flag.load(Ordering::Relaxed),
            "cancel_flag harus false setelah reset"
        );
        assert!(
            !s.pause_flag.load(Ordering::Relaxed),
            "pause_flag harus false setelah reset"
        );
    }

    #[test]
    fn trigger_reset_idle_state_stays_idle() {
        let mut s = test_state();
        trigger_reset(&mut s);
        assert!(!s.is_running);
        assert!(!s.is_paused);
    }

    #[test]
    fn trigger_restart_without_design_stops_and_logs() {
        let mut s = test_state();
        s.is_running = true;
        s.is_paused = true;
        trigger_restart(&mut s);
        assert!(!s.is_running, "restart tanpa design harus berhenti");
        assert!(!s.is_paused, "restart tanpa design harus tidak paused");
        assert!(
            s.debug_events
                .iter()
                .any(|c| c.contains("Tidak ada design ter-elaborasi")),
            "harus log pesan tanpa design"
        );
    }
}
