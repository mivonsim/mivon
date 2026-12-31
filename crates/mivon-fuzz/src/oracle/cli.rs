use super::*;

pub(crate) fn evaluate_cli(source: &str, timeout_ms: u64) -> CaseResult {
    let mk_c = |c: Category, o: Oracle, d: &str| mk(Target::Cli, o, c, d, source);

    let dir = std::env::temp_dir();
    let stem = format!("mivonfzc_{}_{}", std::process::id(), crate::next_crash_seq());
    let sv = dir.join(format!("{stem}.sv"));
    if std::fs::write(&sv, source).is_err() {
        return mk_c(
            Category::CleanError,
            Oracle::O1NoCrash,
            "gagal tulis temp sv",
        );
    }

    // 1. `mivon <sv>` — compile + elab.
    let args = vec![
        sv.to_string_lossy().to_string(),
        "-T".to_string(),
        "200".to_string(),
    ];
    let outcome = with_micd_isolated(|| crate::runner::run_args(&args, timeout_ms));
    let _ = std::fs::remove_file(&sv);

    match outcome.kind {
        crate::runner::Kind::Ok => {}
        crate::runner::Kind::CleanError => {
            return mk_c(
                Category::CleanError,
                Oracle::O1NoCrash,
                &format!("cli clean error: {}", outcome.stderr),
            );
        }
        crate::runner::Kind::Panic => {
            return mk_c(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("cli panic: {}", outcome.stderr),
            );
        }
        crate::runner::Kind::Abort => {
            return mk_c(
                Category::Abort,
                Oracle::O1NoCrash,
                &format!("cli abort: {}", outcome.stderr),
            );
        }
        crate::runner::Kind::Crash(code) => {
            return mk_c(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("cli crash code {code}: {}", outcome.stderr),
            );
        }
        crate::runner::Kind::Hang => {
            return mk_c(
                Category::Hang,
                Oracle::O1NoCrash,
                &format!("cli hang > {} ms", timeout_ms),
            );
        }
    }

    // O6: hidden diags.
    {
        let combined = format!("{}\n{}", outcome.stdout, outcome.stderr);
        if let Some((cat, detail)) = scan_hidden_diags(&combined) {
            return mk_c(cat, Oracle::O1NoCrash, &detail);
        }
    }

    // O4: deterministik - run 2×.
    let outcome2 = with_micd_isolated(|| crate::runner::run_args(&args, timeout_ms));
    if outcome.kind == crate::runner::Kind::Ok
        && outcome2.kind == crate::runner::Kind::Ok
        && outcome.stdout != outcome2.stdout
    {
        return mk_c(
            Category::NonDeterministic,
            Oracle::O4Determinism,
            "cli non-deterministik: dua run hasil beda",
        );
    }

    mk_c(
        Category::Ok,
        Oracle::O1NoCrash,
        "cli ok: deterministik + tanpa crash",
    )
}
