use super::*;

/// O1 + O4 untuk lexer — verifikasi deterministik dan tanpa panic.
pub(crate) fn evaluate_lexer(source: &str, timeout_ms: u64) -> CaseResult {
    // Watchdog: lexer infinite loop pada input mutasi = kampanye macet
    // total (tanpa baris progres, CPU 100%) — lex tetap di thread besar.
    run_with_watchdog(
        Target::Lexer,
        source,
        timeout_ms,
        "mivon-fuzz-lexer",
        lex_eval,
    )
}

fn lex_eval(source: &str) -> CaseResult {
    use mivon_parser::lexer::Lexer;
    let lex_once = || -> Vec<(String, usize, usize)> {
        let mut lx = Lexer::new(source);
        let mut toks = Vec::new();
        loop {
            let (tok, line, col) = lx.next_token();
            if tok == mivon_parser::lexer::Token::Eof {
                break;
            }
            toks.push((format!("{:?}", tok), line, col));
        }
        toks
    };
    let r1 = std::panic::catch_unwind(lex_once);
    let r2 = std::panic::catch_unwind(lex_once);
    match (r1, r2) {
        (Ok(t1), Ok(t2)) => {
            if t1 != t2 {
                return mk(
                    Target::Lexer,
                    Oracle::O4Determinism,
                    Category::NonDeterministic,
                    &format!(
                        "lexer non-deterministik: dua lex identik hasil beda ({} vs {} tokens)",
                        t1.len(),
                        t2.len()
                    ),
                    source,
                );
            }
            let mut result = mk(
                Target::Lexer,
                Oracle::O1NoCrash,
                Category::Ok,
                &format!("lexer ok ({} token)", t1.len()),
                source,
            );
            // Keys coverage lexer: token-kind yang dicapai → corpus evolusi
            // melihat input yang membuka kind baru (feed ke record_keys).
            let mut kinds = std::collections::BTreeSet::new();
            for (kind, _, _) in &t1 {
                kinds.insert(format!("lex|t|{kind}"));
            }
            result.cov_keys = kinds.into_iter().collect();
            result
        }
        (Err(_), _) | (_, Err(_)) => mk(
            Target::Lexer,
            Oracle::O1NoCrash,
            Category::Panic,
            "panic saat lex",
            source,
        ),
    }
}
