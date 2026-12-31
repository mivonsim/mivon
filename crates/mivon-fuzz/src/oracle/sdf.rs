use super::*;

/// SDF base valid minimal — seed transisi utk mutasi teks SDF. SDF parser
/// (`crates/mivon-simulator/src/simulator/sdf.rs`) TIDAK pernah di-fuzz.
const SDF_BASE: &str = "(DELAYFILE
  (SDFVERSION \"3.0\")
  (DESIGN \"top\")
  (VENDOR \"mivon\")
  (PROGRAM \"mivon-fuzz\")
  (VERSION \"1.0\")
  (DIVIDER .)
  (TIMESCALE 1ns)
  (CELL (CELLTYPE \"top\") (INSTANCE u1)
    (DELAY (ABSOLUTE (IOPATH clk q (0.1:0.2:0.3) (0.4:0.5:0.6))))
  )
)";

pub(crate) fn evaluate_sdf(source: &str, timeout_ms: u64) -> CaseResult {
    use std::path::PathBuf;
    let mk_s = |c: Category, o: Oracle, d: &str| mk(Target::Sdf, o, c, d, source);

    // RNG deterministik per-case (hash source) → mutasi reproducible.
    let mut h: u64 = 0x9E3779B97F4A7C15;
    for b in source.bytes() {
        h = h.rotate_left(5) ^ u64::from(b).wrapping_mul(0x100000001B3);
        h = h.wrapping_mul(0x9E3779B97F4A7C15);
    }
    let mut rng = crate::Rng::new(h);
    let empty_corpus = crate::corpus::Corpus::load(Some(&PathBuf::from("/nonexistent-fz-sdf")));

    // 1. SDF text mutasi 0-2x.
    let mut sdf_text = SDF_BASE.to_string();
    let n_sdf = rng.below(3);
    if n_sdf > 0 {
        let mut mutator = crate::mutator::Mutator::new(&mut rng);
        for _ in 0..n_sdf {
            sdf_text = mutator.mutate(&sdf_text, &empty_corpus);
        }
    }

    // SV: seed fuzz as-is (sudah di-mutasi oleh run_single).
    let sv = source;

    // 2. Simulasi dengan SDF annotasi.
    let dir = std::env::temp_dir();
    let stem = format!("mivonfzs_{}_{}", std::process::id(), crate::next_crash_seq());
    let sdf_file = dir.join(format!("{stem}.sdf"));
    let sv_file = dir.join(format!("{stem}.sv"));
    let out_file = dir.join(format!("{stem}.vcd"));
    if std::fs::write(&sdf_file, &sdf_text).is_err()
        || std::fs::write(&sv_file, sv).is_err()
    {
        return mk_s(
            Category::CleanError,
            Oracle::O1NoCrash,
            "gagal tulis temp sdf/sv",
        );
    }
    let args = vec![
        "msim".to_string(),
        sv_file.to_string_lossy().to_string(),
        "--sdf".to_string(),
        sdf_file.to_string_lossy().to_string(),
        "-T".to_string(),
        "200".to_string(),
        "-o".to_string(),
        out_file.to_string_lossy().to_string(),
    ];
    let outcome = crate::runner::run_args(&args, timeout_ms);
    let _ = std::fs::remove_file(&sdf_file);
    let _ = std::fs::remove_file(&sv_file);
    let _ = std::fs::remove_file(&out_file);
    match outcome.kind {
        crate::runner::Kind::Ok => {}
        crate::runner::Kind::CleanError => {
            return mk_s(Category::CleanError, Oracle::O1NoCrash, "sim SDF clean error");
        }
        crate::runner::Kind::Panic => {
            return mk_s(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("sim SDF panic: {}", outcome.stderr),
            );
        }
        crate::runner::Kind::Abort => {
            return mk_s(
                Category::Abort,
                Oracle::O1NoCrash,
                &format!("sim SDF abort: {}", outcome.stderr),
            );
        }
        crate::runner::Kind::Crash(code) => {
            return mk_s(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("sim SDF crash code {code}: {}", outcome.stderr),
            );
        }
        crate::runner::Kind::Hang => {
            return mk_s(
                Category::Hang,
                Oracle::O1NoCrash,
                &format!("sim SDF hang > {} ms", timeout_ms),
            );
        }
    }

    // O4: deterministik - sim 2× hasil harus sama.
    let outcome2 = crate::runner::run_args(&args, timeout_ms);
    if outcome.kind == crate::runner::Kind::Ok
        && outcome2.kind == crate::runner::Kind::Ok
        && outcome.stdout != outcome2.stdout
    {
        return mk_s(
            Category::NonDeterministic,
            Oracle::O4Determinism,
            "sim SDF non-deterministik: dua run hasil beda",
        );
    }

    mk_s(
        Category::Ok,
        Oracle::O1NoCrash,
        "sim SDF ok: deterministik + tanpa crash",
    )
}
