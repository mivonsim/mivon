//! Fungsi trigger aksi GUI (dipindah dari app.rs agar app.rs ringkas).
//! Semua memutar state GuiState dan memanggil backend via channel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::backend::{
    spawn_compile, spawn_formal, spawn_sim, spawn_synth, spawn_term, DebugConfig,
};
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

/// Format file aktif (mfmt) — tulis balik ke disk lalu muat ulang.
pub fn trigger_format(state: &mut GuiState, shell: &mut crate::app::workspace::WorkspaceShell) {
    let Some(path) = shell.active_source.clone() else {
        state.log("⚠ Format: tidak ada file aktif");
        return;
    };
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            state.log(format!("❌ Format: gagal baca {}: {}", path.display(), e));
            return;
        }
    };
    let formatted = mivon_tools::fmt::format_source(&src, 4);
    if formatted == src {
        state.log(format!("✓ {} — sudah rapi", path.display()));
        return;
    }
    if let Err(e) = std::fs::write(&path, &formatted) {
        state.log(format!("❌ Format: gagal tulis {}: {}", path.display(), e));
        return;
    }
    match shell.open_source(path.clone()) {
        Ok(()) => state.log(format!("✓ formatted {}", path.display())),
        Err(e) => state.log(e),
    }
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

/// Jalankan perintah terminal (input bar) via backend spawn_term.
pub fn trigger_terminal(state: &mut GuiState, cmd: String) {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return;
    }
    // Catat riwayat perintah (hindari duplikat berturut-turut).
    if state.term_history.last().map(|s| s.as_str()) != Some(trimmed) {
        state.term_history.push(trimmed.to_string());
    }
    state.term_hist_idx = state.term_history.len();
    // Perintah debugger diawali `debug` / `dbg`.
    if let Some(rest) = trimmed
        .strip_prefix("debug")
        .or_else(|| trimmed.strip_prefix("dbg"))
    {
        let rest = rest.trim();
        if rest.is_empty() {
            state.log("$ debug (ketik `debug breakpoints` untuk daftar)");
            let _ = trigger_debug_cmd(state, "breakpoints".to_string());
            return;
        }
        state.log(format!("$ {}", trimmed));
        let _ = trigger_debug_cmd(state, rest.to_string());
        return;
    }
    // Filter baris editor.
    if let Some(rest) = trimmed.strip_prefix("filter") {
        let rest = rest.trim();
        if rest.is_empty() || rest == "clear" || rest == "off" {
            state.editor_filter.clear();
            state.log("🔍 filter editor dibersihkan");
        } else {
            state.editor_filter = rest.to_string();
            state.log(format!("🔍 filter editor: {}", rest));
        }
        return;
    }
    // Bersihkan output terminal.
    if trimmed == "clear" {
        state.term_lines.clear();
        state.log("🧹 terminal dibersihkan");
        return;
    }
    if trimmed == "history" {
        if state.term_history.is_empty() {
            state.log("(riwayat kosong)");
        } else {
            let hist: Vec<String> = state.term_history.clone();
            for (i, c) in hist.iter().enumerate() {
                state.log(format!("  {}  {}", i + 1, c));
            }
        }
        return;
    }
    state.log(format!("$ {}", trimmed));
    state.term_running = true;
    let tx = state.tx.clone();
    let cwd = state.project_root.clone();
    spawn_term(tx, trimmed.to_string(), cwd);
}

/// Jalankan perintah debugger dari input panel debugger atau terminal.
/// Mengembalikan true bila perintah dikenali dan ditangani.
pub fn trigger_debug_cmd(state: &mut GuiState, cmd: String) -> bool {
    let cmd = cmd.trim();
    if cmd.is_empty() {
        return false;
    }
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    match parts.as_slice() {
        ["break", "cycle", n] => {
            if let Ok(num) = n.parse::<u64>() {
                let entry = format!("break cycle {}", num);
                if !state.breakpoints.contains(&entry) {
                    state.breakpoints.push(entry.clone());
                }
                state.log(format!("⬛ breakpoint ditambah: {}", entry));
                true
            } else {
                state.log(format!("⚠ debug: angka cycle tidak valid: {}", n));
                true
            }
        }
        ["break", "change", sig] => {
            let entry = format!("break change {}", sig);
            if !state.breakpoints.contains(&entry) {
                state.breakpoints.push(entry.clone());
            }
            state.log(format!("⬛ breakpoint ditambah: {}", entry));
            true
        }
        ["break", "eq", expr] => {
            let entry = format!("break eq {}", expr);
            if !state.breakpoints.contains(&entry) {
                state.breakpoints.push(entry.clone());
            }
            state.log(format!("⬛ breakpoint ditambah: {}", entry));
            true
        }
        ["watch", sig] => {
            if !state.watchpoints.contains(&sig.to_string()) {
                state.watchpoints.push(sig.to_string());
            }
            state.log(format!("👁 watchpoint ditambah: {}", sig));
            true
        }
        ["unbreak", sig] => {
            let before = state.breakpoints.len();
            state.breakpoints.retain(|b| !b.contains(sig));
            state.log(format!(
                "⬛ breakpoint dihapus: {} ({} removed)",
                sig,
                before - state.breakpoints.len()
            ));
            true
        }
        ["unwatch", sig] => {
            let before = state.watchpoints.len();
            state.watchpoints.retain(|w| w != sig);
            state.log(format!(
                "👁 watchpoint dihapus: {} ({} removed)",
                sig,
                before - state.watchpoints.len()
            ));
            true
        }
        ["print", sig] => {
            if let Some(row) = state.signals.iter().find(|r| r.name == *sig) {
                state.log(format!("🖨 {} = {}", sig, row.value));
            } else {
                state.log(format!("⚠ sinyal tidak ditemukan: {}", sig));
            }
            true
        }
        ["breakpoints"] => {
            if state.breakpoints.is_empty() {
                state.log("⬛ (tidak ada breakpoint)");
            } else {
                let bps: Vec<String> = state.breakpoints.clone();
                for b in &bps {
                    state.log(format!("⬛ {}", b));
                }
            }
            true
        }
        ["watchpoints"] => {
            if state.watchpoints.is_empty() {
                state.log("👁 (tidak ada watchpoint)");
            } else {
                let wps: Vec<String> = state.watchpoints.clone();
                for w in &wps {
                    state.log(format!("👁 {}", w));
                }
            }
            true
        }
        ["goto", n] => {
            if let Ok(num) = n.parse::<usize>() {
                if num == 0 {
                    state.log("⚠ goto: nomor baris mulai dari 1");
                } else {
                    state.editor_cursor_line = num - 1;
                    state.editor_cursor_col = 0;
                    state.log(format!("↳ cursor → Ln {}", num));
                }
            } else {
                state.log(format!("⚠ goto: angka tidak valid: {}", n));
            }
            true
        }
        _ => {
            state.log(format!("⚠ debug: perintah tidak dikenal: {}", cmd));
            false
        }
    }
}

/// Ekspor waveform ke CSV (waveform.csv di project root).
pub fn trigger_export_waveform(state: &mut GuiState) {
    if state.waveform.is_empty() {
        state.log("⚠ Export waveform: belum ada waveform");
        return;
    }
    let root = state
        .project_root
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let path = root.join("waveform.csv");
    // Kumpulkan semua titik waktu transisi dari semua sinyal.
    let mut times: Vec<u64> = Vec::new();
    for w in &state.waveform {
        for (t, _) in &w.trace {
            times.push(*t);
        }
    }
    times.sort_unstable();
    times.dedup();
    // Batasi agar file tidak raksasa.
    let max_rows = 10_000usize;
    if times.len() > max_rows {
        times.truncate(max_rows);
    }
    let mut out = String::new();
    // Header
    out.push_str("time");
    for w in &state.waveform {
        out.push(',');
        out.push_str(&w.name);
    }
    out.push('\n');
    for t in &times {
        out.push_str(&t.to_string());
        for w in &state.waveform {
            out.push(',');
            out.push_str(&common_value_at(&w.trace, *t));
        }
        out.push('\n');
    }
    match std::fs::write(&path, &out) {
        Ok(()) => state.log(format!(
            "📊 waveform diekspor: {} ({} baris)",
            path.display(),
            times.len()
        )),
        Err(e) => state.log(format!("❌ Export waveform: {}", e)),
    }
}

// Helper lokal untuk lookup nilai waveform.
fn common_value_at(trace: &[(u64, String)], t: u64) -> String {
    // trace terurut menaik; cari entri terakhir dengan waktu <= t.
    let mut val = String::new();
    for (tt, v) in trace {
        if *tt <= t {
            val = v.clone();
        } else {
            break;
        }
    }
    val
}

/// Simpan file aktif ke disk (tulis `source_text` bila ada).
pub fn trigger_save(state: &mut GuiState, shell: &mut crate::app::workspace::WorkspaceShell) {
    let Some(path) = shell.active_source.clone() else {
        state.log("⚠ Save: tidak ada file aktif");
        return;
    };
    let Some(text) = shell.source_text.clone() else {
        state.log("⚠ Save: tidak ada teks sumber");
        return;
    };
    if let Err(e) = std::fs::write(&path, &text) {
        state.log(format!("❌ Save: gagal tulis {}: {}", path.display(), e));
        return;
    }
    state.log(format!("💾 disimpan {}", path.display()));
}

/// Generate .sv/.svh dari file .mv/.mvh aktif (mgen).
pub fn trigger_generate(state: &mut GuiState, shell: &mut crate::app::workspace::WorkspaceShell) {
    let Some(path) = shell.active_source.clone() else {
        state.log("⚠ Generate: tidak ada file aktif");
        return;
    };
    if !mivon_tools::gen::is_mv_source(&path) {
        state.log("⚠ Generate: file aktif bukan .mv/.mvh");
        return;
    }
    let target = path.display().to_string();
    let targets = vec![target];
    let args = mivon_tools::gen::GenArgs {
        targets: &targets,
        output: None,
        stdout: false,
        check: false,
        svh_only: false,
        sv_only: false,
        no_check: true,
        package: None,
        verbose: false,
    };
    match mivon_tools::gen::run(&args) {
        Ok(()) => {
            state.log(format!("✓ Generate selesai: {}", path.display()));
            let sv = path.with_extension("sv");
            let svh = path.with_extension("svh");
            if sv.exists() {
                let _ = shell.open_source(sv);
            } else if svh.exists() {
                let _ = shell.open_source(svh);
            }
        }
        Err(e) => state.log(format!("❌ Generate: {}", e)),
    }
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
