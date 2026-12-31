use super::*;

pub(crate) fn evaluate_judge(source: &str, timeout_ms: u64) -> CaseResult {
    // Watchdog: judge + subprocess dapat hang — worker dibiarkan hidup.
    run_with_watchdog(Target::Judge, source, timeout_ms, "mivon-fuzz-judge", judge_in_thread)
}

fn judge_in_thread(source: &str, timeout_ms: u64) -> CaseResult {
    use std::process::Command;
    let dir = std::env::temp_dir();
    let stem = format!("mivonfzj_{}_{}", std::process::id(), crate::next_crash_seq());
    let sv = dir.join(format!("{stem}.sv"));
    if std::fs::write(&sv, source).is_err() {
        return mk(
            Target::Judge,
            Oracle::O1NoCrash,
            Category::CleanError,
            "gagal tulis temp sv",
            source,
        );
    }
    let out = Command::new("mivon")
        .args([sv.to_string_lossy().as_ref(), "--judge", source])
        .output();
    let _ = std::fs::remove_file(&sv);
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            return mk(
                Target::Judge,
                Oracle::O1NoCrash,
                Category::CleanError,
                &format!("mivon judge gagal dijalankan: {e}"),
                source,
            );
        }
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    if !out.status.success() {
        return mk(
            Target::Judge,
            Oracle::O1NoCrash,
            Category::CleanError,
            &format!("mivon judge exit code {}: {}", out.status, stderr),
            source,
        );
    }

    // O1: crash/panic/abort tidak boleh terjadi.
    if stdout.contains("panicked") || stderr.contains("panicked") {
        return mk(
            Target::Judge,
            Oracle::O1NoCrash,
            Category::Panic,
            "mivon judge panic",
            source,
        );
    }

    // O4: deterministik - run 2× hasil harus sama.
    let out2 = Command::new("mivon")
        .args([sv.to_string_lossy().as_ref(), "--judge", source])
        .output();
    let _ = std::fs::remove_file(&sv);
    let out2 = match out2 {
        Ok(o) => o,
        Err(e) => {
            return mk(
                Target::Judge,
                Oracle::O1NoCrash,
                Category::CleanError,
                &format!("mivon judge run 2 gagal: {e}"),
                source,
            );
        }
    };
    let stdout2 = String::from_utf8_lossy(&out2.stdout);
    if stdout != stdout2 {
        return mk(
            Target::Judge,
            Oracle::O4Determinism,
            Category::NonDeterministic,
            "mivon judge non-deterministik",
            source,
        );
    }

    mk(
        Target::Judge,
        Oracle::O1NoCrash,
        Category::Ok,
        "mivon judge ok: deterministik + tanpa crash",
        source,
    )
}

fn extract_loc(msg: &str) -> bool {
    msg.contains(':') && msg.split(':').next().map_or(false, |s| s.parse::<usize>().is_ok())
}

fn has_num_colon(msg: &str) -> bool {
    msg.split(':').next().map_or(false, |s| {
        s.trim().parse::<usize>().is_ok()
    })
}
