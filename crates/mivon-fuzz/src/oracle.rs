//! Oracle bug detection (O1-O5 style, diadaptasi untuk mivon).
#![allow(clippy::result_large_err)] // SimError besar (diagnostik) — fuzz sengaja.

use crate::{CaseResult, Category, Oracle, Target};

use mivon_api::{
    simulate_signals_with_flags_quiet, simulate_signals_with_trace_quiet, EngineFlags,
};

use crate::feedback::ir_cov_keys;

mod lexer;
mod vcd;
mod sdf;
mod micd;
mod synth;
mod astdiff;
mod preproc;
mod mv;
mod judge;
mod cli;
mod fmt;
mod compile;

/// Evaluasi satu source terhadap target.
///
/// Pendekatan: in-process melalui mivon-api (bukan subprocess), karena API
/// sudah menyediakan jalur quiet + differential. Panic/hang tetap ditangkap
/// via runner subprocess untuk target yang butuh izin eksekusi penuh.
pub fn evaluate(target: Target, source: &str, timeout_ms: u64) -> CaseResult {
    match target {
        Target::Lexer => lexer::evaluate_lexer(source, timeout_ms),
        Target::Vcd => vcd::evaluate_vcd(source, timeout_ms),
        Target::Parser | Target::Elaborator => compile::evaluate_compile(target, source, timeout_ms),
        Target::Simulator => evaluate_sim(source, timeout_ms),
        Target::Fmt => fmt::evaluate_fmt(source, timeout_ms),
        Target::Cli => cli::evaluate_cli(source, timeout_ms),
        Target::Preproc => preproc::evaluate_preproc(source, timeout_ms),
        Target::Mv => mv::evaluate_mv(source, timeout_ms),
        Target::Sdf => sdf::evaluate_sdf(source, timeout_ms),
        Target::Micd => micd::evaluate_micd(source, timeout_ms),
        Target::Synth => synth::evaluate_synth(source, timeout_ms),
        Target::Astdiff => astdiff::evaluate_astdiff(source, timeout_ms),
        Target::Judge => judge::evaluate_judge(source, timeout_ms),
        Target::All => unreachable!("Target::All dipecah di run()"),
    }
}

fn mk(
    target: Target,
    oracle: Oracle,
    category: Category,
    detail: &str,
    source: &str,
) -> CaseResult {
    CaseResult {
        target,
        category,
        oracle: oracle.as_str(),
        detail: detail.to_string(),
        source: source.to_string(),
        cov_keys: Vec::new(),
    }
}

/// Isolasi MICD DB per-case: `MIVON_NODE_CACHE_DIR` → temp unik. Subprocess mivon
/// (sim/sdf/cli/vcd/micd) TIDAK menyentuh `.mivon/database` project →
/// bebas lock contention + stale-lock cascade dari subprocess yang di-kill
/// (terukur: 39 lock basi + hang palsu beruntun di kampanye SDF).
///
/// Lewat thread-local + `Command::env` (runner::set_micd_override), BUKAN
/// `std::env::set_var` process-global — worker watchdog yang dibiarkan hidup
/// setelah timeout masih menjalankan subprocess dgn env case lamanya saat
/// case berikut ganti env = data race antar thread (review sesi ini).
/// Dipakai juga oleh `judge::judge_single` (subprocess runner di sana).
pub(crate) fn with_micd_isolated<T>(f: impl FnOnce() -> T) -> T {
    let dir = std::env::temp_dir().join(format!(
        "mivonfz_iso_{}_{}",
        std::process::id(),
        crate::next_crash_seq()
    ));
    let _ = std::fs::create_dir_all(&dir);
    crate::runner::set_micd_override(Some(&dir));
    let r = f();
    crate::runner::set_micd_override(None);
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// Error GLOBAL tanpa lokasi tunggal (by design) — bukan diag_missing.
fn is_global_error(msg: &str) -> bool {
    let pats = [
        "Unable to determine top-level design",
        "Top resolution failed",
        "no modules found",
        "No modules found",
        "no valid top",
        "Recovery mode enabled",
    ];
    pats.iter().any(|p| msg.contains(p))
}

/// Watchdog seragam untuk jalur evaluasi IN-PROCESS (lexer/preproc/mv/fmt/
/// sim): kerja dijalankan di thread stack besar 256MB (parser/evaluator
/// rekursif bisa overflow stack 8MB pada hasil mutasi — temuan fuzzer),
/// dibatasi `timeout_ms` lewat `recv_timeout`.
///
/// Lewat batas → `Category::Hang` dan kampanye LANJUT; worker dibiarkan
/// selesai di background (thread Rust tidak bisa di-kill). Tanpa watchdog,
/// satu loop tak-berujung di lexer/preproc/transpile menghentikan kampanye
/// selamanya tanpa baris progres — progres kampanye sempat hilang total dan
/// hanya ketahuan dari CPU 100% satu thread.
///
/// Guard OOM: tiap worker hang-yang-dibiarkan hidup menahan stack 256MB.
/// Hitung; `run_single` break kampanye lewat WATCHDOG_LEAK_CAP.
static WATCHDOG_LEAKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Cap kasus hang asli per proses kampanye: inertnya, kampanye break —
/// tanpa guard, kampanye banyak-hang = OOM linear (N × 256MB stack bocor).
pub const WATCHDOG_LEAK_CAP: u32 = 24;

pub fn leaked_watchdogs() -> u32 {
    WATCHDOG_LEAKED.load(std::sync::atomic::Ordering::Relaxed)
}

fn run_with_watchdog<F>(
    target: Target,
    source: &str,
    timeout_ms: u64,
    name: &'static str,
    f: F,
) -> CaseResult
where
    F: FnOnce(&str) -> CaseResult + Send + 'static,
{
    use std::time::Duration;
    let source_owned = source.to_string();
    let (tx, rx) = std::sync::mpsc::channel::<CaseResult>();
    let spawned = std::thread::Builder::new()
        .stack_size(256 * 1024 * 1024)
        .name(name.into())
        .spawn(move || {
            let r = f(&source_owned);
            let _ = tx.send(r);
        });
    if spawned.is_err() {
        return mk(
            target,
            Oracle::O1NoCrash,
            Category::Panic,
            "thread watchdog gagal spawn",
            source,
        );
    }
    match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok(r) => r,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            // Grace 2×: kasus LAMBAT (seed besar + beban mesin) dulu langsung
            // → Hang → dihitung is_bug() → noise (terbukti: semua kasus
            // "hang" replay-ok saat mesin sepi). Worker yang selesai dalam
            // grace = Slow (bukan bug); tetap tak selesai = hang sungguhan.
            match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
                Ok(r) if r.category == Category::Ok => mk(
                    target,
                    Oracle::O1NoCrash,
                    Category::Slow,
                    &format!(
                        "lewat budget {} ms tapi selesai saat grace 2× — lambat, bukan hang",
                        timeout_ms
                    ),
                    source,
                ),
                Ok(r) => r,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    // Hang asli: worker masih hidup setelah grace 2× — tak bisa
                    // di-kill (stack 256MB tetap bocor). Hitung HANYA di sini
                    // (Timeout = thread bocor); run_single break kampanye
                    // lewat cap.
                    WATCHDOG_LEAKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    mk(
                        target,
                        Oracle::O1NoCrash,
                        Category::Hang,
                        &format!(
                            "hang > {} ms (grace 2× habis; worker dilanjutkan di background)",
                            timeout_ms.saturating_mul(2)
                        ),
                        source,
                    )
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    // Worker MATI saat grace (panic di luar catch_unwind — tx
                    // terlepas tanpa hasil): thread sudah usai, TIDAK bocor
                    // → bukan hang asli, TIDAK dihitung. Label Hang tetap
                    // (perilaku lama disengaja tak diubah).
                    mk(
                        target,
                        Oracle::O1NoCrash,
                        Category::Hang,
                        &format!(
                            "hang > {} ms (grace 2× habis; worker dilanjutkan di background)",
                            timeout_ms.saturating_mul(2)
                        ),
                        source,
                    )
                }
            }
        }
        Err(_) => mk(
            target,
            Oracle::O1NoCrash,
            Category::Panic,
            "thread watchdog disconnected",
            source,
        ),
    }
}

/// O1 + O2 untuk compile pipeline (lexer/parser/elaborator) + deteksi HANG.
///
/// Dijalankan dalam thread stack BESAR (256MB) — parser rekursif pada
/// expression dalam hasil mutasi (contoh: `x0|x1|...` rantai panjang) bisa
/// overflow stack default 8MB (ditemukan fuzzer seed 7: stack overflow di
/// parser). Konsisten dgn simulate_in_thread.
///
/// FILEZERO (fuzzer gap): sebelumnya TANPA watchdog — input blowup
