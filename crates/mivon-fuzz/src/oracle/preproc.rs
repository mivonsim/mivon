use super::*;

pub(crate) fn evaluate_preproc(source: &str, timeout_ms: u64) -> CaseResult {
    // Watchdog: preprocessor infinite loop pada input mutasi = kampanye macet.
    run_with_watchdog(
        Target::Preproc,
        source,
        timeout_ms,
        "mivon-fuzz-preproc",
        preproc_eval,
    )
}

fn preproc_eval(source: &str) -> CaseResult {
    use mivon_parser::preprocessor::Preprocessor;
    let mut pp = Preprocessor::new(source);
    let r = std::panic::catch_unwind(move || {
        let out = pp.preprocess();
        out
    });
    match r {
        Ok(out) => {
            let mut result = mk(
                Target::Preproc,
                Oracle::O1NoCrash,
                Category::Ok,
                &format!("preprocess ok ({} byte)", out.len()),
                source,
            );
            result.cov_keys = vec![format!("preproc|len|{}", out.len())];
            result
        }
        Err(_) => mk(
            Target::Preproc,
            Oracle::O1NoCrash,
            Category::Panic,
            "panic saat preprocess",
            source,
        ),
    }
}

fn mivon_preproc(source: &str) -> Result<String, String> {
    use mivon_parser::preprocessor::Preprocessor;
    let mut pp = Preprocessor::new(source);
    pp.preprocess().map_err(|e| e.to_string())
}
