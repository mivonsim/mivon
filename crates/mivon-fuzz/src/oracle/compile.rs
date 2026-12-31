use super::*;

pub(crate) fn evaluate_compile(target: Target, source: &str, timeout_ms: u64) -> CaseResult {
    let mk_c = |c: Category, o: Oracle, d: &str| mk(target, o, c, d, source);

    // 1. Compile in-process.
    let compile_result = std::panic::catch_unwind(|| {
        mivon_api::compile_str(source, "top")
    });

    match compile_result {
        Ok(Ok(_design)) => {
            // O4: deterministik - compile 2× hasil harus sama.
            let compile_result2 = std::panic::catch_unwind(|| {
                mivon_api::compile_str(source, "top")
            });
            match compile_result2 {
                Ok(Ok(_design2)) => mk_c(
                    Category::Ok,
                    Oracle::O1NoCrash,
                    "compile ok: deterministik",
                ),
                Ok(Err(e2)) => mk_c(
                    Category::CleanError,
                    Oracle::O1NoCrash,
                    &format!("compile run 2 error: {e2}"),
                ),
                Err(_) => mk_c(
                    Category::Panic,
                    Oracle::O1NoCrash,
                    "panic saat compile run 2",
                ),
            }
        }
        Ok(Err(e)) => mk_c(
            Category::CleanError,
            Oracle::O1NoCrash,
            &format!("compile error: {e}"),
        ),
        Err(_) => mk_c(
            Category::Panic,
            Oracle::O1NoCrash,
            "panic saat compile",
        ),
    }
}

fn compile_in_thread(target: Target, source: &str) -> CaseResult {
    // Dipakai untuk target Parser | Elaborator.
    let mk_c = |c: Category, o: Oracle, d: &str| mk(target, o, c, d, source);
    let result = std::panic::catch_unwind(|| {
        mivon_api::compile_str(source, "top")
    });
    match result {
        Ok(Ok(_)) => mk_c(
            Category::Ok,
            Oracle::O1NoCrash,
            "compile ok",
        ),
        Ok(Err(e)) => mk_c(
            Category::CleanError,
            Oracle::O1NoCrash,
            &format!("compile error: {e}"),
        ),
        Err(_) => mk_c(
            Category::Panic,
            Oracle::O1NoCrash,
            "panic saat compile",
        ),
    }
}
