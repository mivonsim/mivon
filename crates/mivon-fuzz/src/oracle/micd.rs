use super::*;

pub(crate) fn evaluate_micd(source: &str, timeout_ms: u64) -> CaseResult {
    let mk_m = |c: Category, o: Oracle, d: &str| mk(Target::Micd, o, c, d, source);

    let dir = std::env::temp_dir();
    let stem = format!("mivonfzm_{}_{}", std::process::id(), crate::next_crash_seq());
    let sv = dir.join(format!("{stem}.sv"));
    if std::fs::write(&sv, source).is_err() {
        return mk_m(Category::CleanError, Oracle::O1NoCrash, "gagal tulis temp sv");
    }

    // 1. Base: cold cache.
    let base_args = vec![
        "--fast".to_string(),
        sv.to_string_lossy().to_string(),
        "-T".to_string(),
        "200".to_string(),
    ];
    let base = with_micd_isolated(|| crate::runner::run_args(&base_args, timeout_ms));
    let _ = std::fs::remove_file(&sv);

    if base.kind != crate::runner::Kind::Ok {
        return mk_m(
            Category::CleanError,
            Oracle::O1NoCrash,
            &format!(
                "micd base gagal: {}",
                base.stderr.lines().next().unwrap_or("")
            ),
        );
    }

    // 2. Incremental: cache hit.
    let inc_args = vec![
        "--fast".to_string(),
        source.to_string(),
        "-T".to_string(),
        "200".to_string(),
    ];
    let inc = with_micd_isolated(|| crate::runner::run_args(&inc_args, timeout_ms));

    // 3. Fresh: --recompile.
    let fresh_args = vec![
        "--fast".to_string(),
        "--recompile".to_string(),
        source.to_string(),
        "-T".to_string(),
        "200".to_string(),
    ];
    let fresh = with_micd_isolated(|| crate::runner::run_args(&fresh_args, timeout_ms));

    // O1: crash/panic/hang.
    for (name, o) in [("incremental", &inc), ("fresh", &fresh)] {
        match o.kind {
            crate::runner::Kind::Ok => {}
            crate::runner::Kind::CleanError => {
                return mk_m(
                    Category::CleanError,
                    Oracle::O1NoCrash,
                    &format!("micd {} clean error: {}", name, o.stderr),
                );
            }
            crate::runner::Kind::Panic => {
                return mk_m(
                    Category::Panic,
                    Oracle::O1NoCrash,
                    &format!("micd {} panic: {}", name, o.stderr),
                );
            }
            crate::runner::Kind::Abort => {
                return mk_m(
                    Category::Abort,
                    Oracle::O1NoCrash,
                    &format!("micd {} abort: {}", name, o.stderr),
                );
            }
            crate::runner::Kind::Crash(code) => {
                return mk_m(
                    Category::Panic,
                    Oracle::O1NoCrash,
                    &format!("micd {} crash code {code}: {}", name, o.stderr),
                );
            }
            crate::runner::Kind::Hang => {
                return mk_m(
                    Category::Hang,
                    Oracle::O1NoCrash,
                    &format!("micd {} hang > {} ms", name, timeout_ms),
                );
            }
        }
    }

    // O4: incremental vs fresh output identik (setelah strip timing).
    let strip = |s: &str| -> String {
        s.lines()
            .filter(|l| !l.contains("time") && !l.contains("µs") && !l.contains("ms)"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    if strip(&inc.stdout) != strip(&fresh.stdout) {
        return mk_m(
            Category::RoundtripMismatch,
            Oracle::O4Determinism,
            "micd incremental vs fresh output beda (cache drift)",
        );
    }

    mk_m(
        Category::Ok,
        Oracle::O1NoCrash,
        "micd incremental == fresh: cache konsisten",
    )
}
