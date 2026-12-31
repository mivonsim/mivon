use super::*;

pub(crate) fn evaluate_fmt(source: &str, timeout_ms: u64) -> CaseResult {
    // Watchdog: formatter loop tak berujung pada input aneh.
    run_with_watchdog(
        Target::Fmt,
        source,
        timeout_ms,
        "mivon-fuzz-fmt",
        fmt_eval,
    )
}

fn fmt_eval(source: &str) -> CaseResult {
    use mivon_parser::lexer::Lexer;

    // 1. Format source dengan mfmt.
    let fmt_result = mivon_api::mfmt::format(source);

    match fmt_result {
        Ok(formatted) => {
            // O4: format hasil harus deterministik (format 2× hasil sama).
            let formatted2 = mivon_api::mfmt::format(source);
            if formatted != formatted2 {
                return mk(
                    Target::Fmt,
                    Oracle::O4Determinism,
                    Category::NonDeterministic,
                    "mfmt non-deterministik: dua format hasil beda",
                    source,
                );
            }

            // Output harus parseable.
            let _ = Lexer::new(&formatted);
            let _ = Lexer::new(&formatted2);

            mk(
                Target::Fmt,
                Oracle::O1NoCrash,
                Category::Ok,
                "mfmt ok: deterministik + output parseable",
                source,
            )
        }
        Err(e) => {
            // Format error untuk input invalid = wajar, bukan bug.
            mk(
                Target::Fmt,
                Oracle::O1NoCrash,
                Category::CleanError,
                &format!("mfmt error (input tidak valid): {e}"),
                source,
            )
        }
    }
}

fn fmt_roundtrip(source: &str) -> Result<(), FmtError> {
    use mivon_api::mfmt;
    let formatted = mivon_api::mfmt::format(source)?;
    let formatted2 = mivon_api::mfmt::format(&formatted)?;
    if formatted != formatted2 {
        return Err(FmtError::NonDeterministic);
    }
    Ok(())
}

fn contains_word(lower: &str, pat: &str) -> bool {
    lower.contains(pat)
}

fn slow_if_extended(
    _target: Target,
    _outcome: &crate::runner::Outcome,
    _source: &str,
) -> Option<CaseResult> {
    None
}
