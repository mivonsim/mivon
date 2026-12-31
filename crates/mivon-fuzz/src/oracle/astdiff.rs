use super::*;

pub(crate) fn evaluate_astdiff(source: &str, timeout_ms: u64) -> CaseResult {
    let mk_a = |c: Category, o: Oracle, d: &str| mk(Target::Astdiff, o, c, d, source);

    let dir = std::env::temp_dir();
    let stem = format!("mivonfza_{}_{}", std::process::id(), crate::next_crash_seq());
    let sv1 = dir.join(format!("{stem}_a.sv"));
    let sv2 = dir.join(format!("{stem}_b.sv"));
    if std::fs::write(&sv1, source).is_err() || std::fs::write(&sv2, source).is_err() {
        return mk_a(
            Category::CleanError,
            Oracle::O1NoCrash,
            "gagal tulis temp sv",
        );
    }

    // 1. Compile kedua file dengan elab yang sama.
    let args1 = vec![
        sv1.to_string_lossy().to_string(),
        "--ast".to_string(),
    ];
    let args2 = vec![
        sv2.to_string_lossy().to_string(),
        "--ast".to_string(),
    ];
    let o1 = with_micd_isolated(|| crate::runner::run_args(&args1, timeout_ms));
    let o2 = with_micd_isolated(|| crate::runner::run_args(&args2, timeout_ms));
    let _ = std::fs::remove_file(&sv1);
    let _ = std::fs::remove_file(&sv2);

    match (o1.kind, o2.kind) {
        (crate::runner::Kind::Ok, crate::runner::Kind::Ok) => {}
        (crate::runner::Kind::CleanError, _) | (_, crate::runner::Kind::CleanError) => {
            return mk_a(
                Category::CleanError,
                Oracle::O1NoCrash,
                "astdiff compile clean error",
            );
        }
        (crate::runner::Kind::Panic, _) | (_, crate::runner::Kind::Panic) => {
            return mk_a(
                Category::Panic,
                Oracle::O1NoCrash,
                "astdiff compile panic",
            );
        }
        (crate::runner::Kind::Abort, _) | (_, crate::runner::Kind::Abort) => {
            return mk_a(
                Category::Abort,
                Oracle::O1NoCrash,
                "astdiff compile abort",
            );
        }
        (crate::runner::Kind::Crash(code), _) | (_, crate::runner::Kind::Crash(code)) => {
            return mk_a(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("astdiff compile crash code {code}"),
            );
        }
        (crate::runner::Kind::Hang, _) | (_, crate::runner::Kind::Hang) => {
            return mk_a(
                Category::Hang,
                Oracle::O1NoCrash,
                &format!("astdiff compile hang > {} ms", timeout_ms),
            );
        }
    }

    // O4: AST harus identik untuk source identik.
    if o1.stdout != o2.stdout {
        return mk_a(
            Category::NonDeterministic,
            Oracle::O4Determinism,
            "astdiff AST non-deterministik: dua compile hasil beda",
        );
    }

    // O5: diff antara AST yang seharusnya identik = kosong.
    let diff_args = vec![
        "--ast-diff".to_string(),
        sv1.to_string_lossy().to_string(),
        sv2.to_string_lossy().to_string(),
    ];
    // sv1/sv2 sudah dihapus, gunakan source langsung sebagai file baru.
    let sv3 = dir.join(format!("{stem}_c.sv"));
    let sv4 = dir.join(format!("{stem}_d.sv"));
    std::fs::write(&sv3, source).ok();
    std::fs::write(&sv4, source).ok();
    let diff_out = with_micd_isolated(|| crate::runner::run_args(&diff_args, timeout_ms));
    let _ = std::fs::remove_file(&sv3);
    let _ = std::fs::remove_file(&sv4);

    match diff_out.kind {
        crate::runner::Kind::Ok => {}
        crate::runner::Kind::CleanError => {
            return mk_a(
                Category::CleanError,
                Oracle::O1NoCrash,
                &format!("astdiff clean error: {}", diff_out.stderr),
            );
        }
        crate::runner::Kind::Panic => {
            return mk_a(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("astdiff panic: {}", diff_out.stderr),
            );
        }
        crate::runner::Kind::Abort => {
            return mk_a(
                Category::Abort,
                Oracle::O1NoCrash,
                &format!("astdiff abort: {}", diff_out.stderr),
            );
        }
        crate::runner::Kind::Crash(code) => {
            return mk_a(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("astdiff crash code {code}: {}", diff_out.stderr),
            );
        }
        crate::runner::Kind::Hang => {
            return mk_a(
                Category::Hang,
                Oracle::O1NoCrash,
                &format!("astdiff hang > {} ms", timeout_ms),
            );
        }
    }

    // Diff output harus kosong (identik).
    if !diff_out.stdout.trim().is_empty() {
        return mk_a(
            Category::RoundtripMismatch,
            Oracle::O5Differential,
            &format!("astdiff diff non-kosong untuk source identik: {}", diff_out.stdout),
        );
    }

    mk_a(
        Category::Ok,
        Oracle::O1NoCrash,
        "astdiff ok: AST deterministik + diff kosong",
    )
}
