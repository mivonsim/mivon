use super::*;

pub(crate) fn evaluate_synth(source: &str, timeout_ms: u64) -> CaseResult {
    let mk_y = |c: Category, o: Oracle, d: &str| mk(Target::Synth, o, c, d, source);

    let dir = std::env::temp_dir();
    let stem = format!("mivonfzsy_{}_{}", std::process::id(), crate::next_crash_seq());
    let sv = dir.join(format!("{stem}.sv"));
    if std::fs::write(&sv, source).is_err() {
        return mk_y(Category::CleanError, Oracle::O1NoCrash, "gagal tulis temp sv");
    }

    // 1. SYN check-only (SYN-1..9).
    let check_args = vec![
        "--check-only".to_string(),
        sv.to_string_lossy().to_string(),
    ];
    let check = with_micd_isolated(|| crate::runner::run_args(&check_args, timeout_ms));
    let _ = std::fs::remove_file(&sv);

    match check.kind {
        crate::runner::Kind::Ok => {}
        crate::runner::Kind::CleanError => {
            return mk_y(
                Category::CleanError,
                Oracle::O1NoCrash,
                &format!("synth clean error: {}", check.stderr),
            );
        }
        crate::runner::Kind::Panic => {
            return mk_y(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("synth panic: {}", check.stderr),
            );
        }
        crate::runner::Kind::Abort => {
            return mk_y(
                Category::Abort,
                Oracle::O1NoCrash,
                &format!("synth abort: {}", check.stderr),
            );
        }
        crate::runner::Kind::Crash(code) => {
            return mk_y(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("synth crash code {code}: {}", check.stderr),
            );
        }
        crate::runner::Kind::Hang => {
            return mk_y(
                Category::Hang,
                Oracle::O1NoCrash,
                &format!("synth hang > {} ms", timeout_ms),
            );
        }
    }

    // O6: hidden diags di output check-only.
    {
        let combined = format!("{}\n{}", check.stdout, check.stderr);
        if let Some((cat, detail)) = scan_hidden_diags(&combined) {
            return mk_y(cat, Oracle::O1NoCrash, &detail);
        }
    }

    // 2. Default: netlist + report utilisasi.
    let net_args = vec![
        sv.to_string_lossy().to_string(),
        "--dump-sir".to_string(),
    ];
    let net = with_micd_isolated(|| crate::runner::run_args(&net_args, timeout_ms));

    match net.kind {
        crate::runner::Kind::Ok => {}
        crate::runner::Kind::CleanError => {
            return mk_y(
                Category::CleanError,
                Oracle::O1NoCrash,
                &format!("synth netlist clean error: {}", net.stderr),
            );
        }
        crate::runner::Kind::Panic => {
            return mk_y(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("synth netlist panic: {}", net.stderr),
            );
        }
        crate::runner::Kind::Abort => {
            return mk_y(
                Category::Abort,
                Oracle::O1NoCrash,
                &format!("synth netlist abort: {}", net.stderr),
            );
        }
        crate::runner::Kind::Crash(code) => {
            return mk_y(
                Category::Panic,
                Oracle::O1NoCrash,
                &format!("synth netlist crash code {code}: {}", net.stderr),
            );
        }
        crate::runner::Kind::Hang => {
            return mk_y(
                Category::Hang,
                Oracle::O1NoCrash,
                &format!("synth netlist hang > {} ms", timeout_ms),
            );
        }
    }

    // O4: netlist harus ada dan non-empty.
    let out = net.stdout;
    if out.trim().is_empty() {
        return mk_y(
            Category::CleanError,
            Oracle::O1NoCrash,
            "synth netlist output kosong",
        );
    }

    if let Some(slow) = slow_if_extended(Target::Synth, &net, source) {
        return slow;
    }

    mk_y(
        Category::Ok,
        Oracle::O1NoCrash,
        &format!("synth check-only ok: {} arg", net.stdout.lines().count()),
    )
}
