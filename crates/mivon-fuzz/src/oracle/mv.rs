use super::*;

pub(crate) fn evaluate_mv(source: &str, timeout_ms: u64) -> CaseResult {
    // Watchdog: transpile + compile check in-process (tanpa batas, loop
    // transpiler menghentikan kampanye).
    run_with_watchdog(Target::Mv, source, timeout_ms, "mivon-fuzz-mv", mv_eval)
}

fn mv_eval(source: &str) -> CaseResult {
    // Source kosong/whitespace-only hasil mutasi (file habis terhapus) —
    // transpile input kosong → output tak parseable wajar, BUKAN bug
    // transpiler (temuan kampanye: klass roundtrip_mismatch palsu).
    if source.trim().is_empty() {
        return mk(
            Target::Mv,
            Oracle::O1NoCrash,
            Category::CleanError,
            "source kosong setelah mutasi — bukan bug transpiler",
            source,
        );
    }
    let r1 = std::panic::catch_unwind(|| mivon_api::mv::transpile(source, "fz"));
    let r2 = std::panic::catch_unwind(|| mivon_api::mv::transpile(source, "fz"));
    match (r1, r2) {
        (Ok(Ok(t1)), Ok(Ok(t2))) => {
            if t1.sv != t2.sv || t1.svh != t2.svh {
                return mk(
                    Target::Mv,
                    Oracle::O4Determinism,
                    Category::NonDeterministic,
                    "transpile non-deterministik",
                    source,
                );
            }
            // Output SV harus parseable — sertakan pesan error di detail
            // (tanpa ini "tidak parseable" tak bisa dibedakan: EL3001 no-top
            // = noise vs kerusakan codegen = bug nyata).
            let combined = format!("{}\n{}", t1.svh, t1.sv);
            match std::panic::catch_unwind(|| mivon_api::compile_str_quiet(&combined)) {
                Ok(Ok(_)) => mk(
                    Target::Mv,
                    Oracle::O1NoCrash,
                    Category::Ok,
                    "mv transpile deterministik + output parseable",
                    source,
                ),
                Ok(Err(e)) => {
                    let msg = e.to_string();
                    if is_global_error(&msg) {
                        // Output VALID tapi tanpa top module (design
                        // class/package/interface saja) — E3005 by design,
                        // sama dgn guard evaluate_compile. BUKAN kerusakan
                        // codegen (false positive: class_model.mv utuh
                        // dilaporkan roundtrip_mismatch).
                        mk(
                            Target::Mv,
                            Oracle::O1NoCrash,
                            Category::Ok,
                            &format!("mv transpile ok — tanpa top module: {msg}"),
                            source,
                        )
                    } else if source.contains("@sv") {
                        // Blok `@sv { ... }` = SV VERBATIM (transpiler
                        // meneruskan mentah by-design). Mutasi merusak isi
                        // verbatim → output tak parseable BUKAN bug codegen
                        // (temuan fuzz bug_0474: splice RTL ke dalam @sv).
                        // Klasifikasi jujur: CleanError, bukan mismatch.
                        mk(
                            Target::Mv,
                            Oracle::O1NoCrash,
                            Category::CleanError,
                            &format!("output tak parseable di wilayah @sv verbatim: {msg}"),
                            source,
                        )
                    } else {
                        mk(
                            Target::Mv,
                            Oracle::O3Roundtrip,
                            Category::RoundtripMismatch,
                            &format!(
                                "transpile output tidak parseable (transpiler merusak source): {msg}"
                            ),
                            source,
                        )
                    }
                }
                Err(_) => mk(
                    Target::Mv,
                    Oracle::O3Roundtrip,
                    Category::RoundtripMismatch,
                    "panic saat compile output transpile",
                    source,
                ),
            }
        }
        (Ok(Err(_e1)), Ok(Err(_e2))) => {
            // Error deterministik — MV tak valid, bukan bug.
            mk(
                Target::Mv,
                Oracle::O1NoCrash,
                Category::CleanError,
                "mv transpile error deterministik",
                source,
            )
        }
        _ => mk(
            Target::Mv,
            Oracle::O1NoCrash,
            Category::Panic,
            "panic saat transpile MV",
            source,
        ),
    }
}
