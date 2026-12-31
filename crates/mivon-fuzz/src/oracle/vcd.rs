use super::*;

pub(crate) fn evaluate_vcd(source: &str, timeout_ms: u64) -> CaseResult {
    use std::path::PathBuf;
    let mk_v = |c: Category, o: Oracle, d: &str| mk(Target::Vcd, o, c, d, source);

    // Hash source → RNG deterministik per-case.
    let mut h: u64 = 0x9E3779B97F4A7C15;
    for b in source.bytes() {
        h = h.rotate_left(5) ^ u64::from(b).wrapping_mul(0x100000001B3);
        h = h.wrapping_mul(0x9E3779B97F4A7C15);
    }
    let mut rng = crate::Rng::new(h);

    // ── 1. Generate VCD base ──
    let dir = std::env::temp_dir();
    let stem = format!(
        "mivonfzv_{}_{}",
        std::process::id(),
        crate::next_crash_seq()
    );
    let sv = dir.join(format!("{stem}.sv"));
    let vcd_base = dir.join(format!("{stem}_base.vcd"));
    let vcd_mut = dir.join(format!("{stem}_mut.vcd"));
    let vcd_out = dir.join(format!("{stem}_out.vcd"));
    if std::fs::write(&sv, source).is_err() {
        return mk_v(
            Category::CleanError,
            Oracle::O1NoCrash,
            "gagal tulis temp sv",
        );
    }
    let args = vec![
        "msim".to_string(),
        sv.to_string_lossy().to_string(),
        "-T".to_string(),
        "200".to_string(),
        "-o".to_string(),
        vcd_base.to_string_lossy().to_string(),
    ];
    let outcome = crate::runner::run_args(&args, timeout_ms);
    let _ = std::fs::remove_file(&sv);
    if outcome.kind != crate::runner::Kind::Ok {
        // Source tidak sim-ok (mutasi merusak sintaks/elab) — bukan area VCD.
        let _ = std::fs::remove_file(&vcd_base);
        return mk_v(
            Category::CleanError,
            Oracle::O1NoCrash,
            "sim pendahulu gagal — VCD tidak dihasilkan",
        );
    }
    // O6: bug menyamar sbg warning/error (lihat scan_hidden_diags) — output
    // sim pendahulu (stderr) dgn degradasi internal tak boleh tergolong Ok.
    {
        let combined = format!("{}\n{}", outcome.stdout, outcome.stderr);
        if let Some((cat, detail)) = scan_hidden_diags(&combined) {
            let _ = std::fs::remove_file(&vcd_base);
            return mk_v(cat, Oracle::O1NoCrash, &detail);
        }
    }
    let vcd_src = match std::fs::read_to_string(&vcd_base) {
        Ok(s) if s.trim().len() >= 32 => s,
        _ => {
            let _ = std::fs::remove_file(&vcd_base);
            return mk_v(
                Category::CleanError,
                Oracle::O1NoCrash,
                "VCD kosong/tidak terbentuk",
            );
        }
    };

    // ── 2. Mutasi VCD 0-1x (tanpa splice corpus — Corpus kosong) ──
    let empty_corpus = crate::corpus::Corpus::load(Some(&PathBuf::from("/nonexistent-fz-vcd")));
    let mut vcd_target = vcd_src;
    if rng.chance(70) {
        let mut mutator = crate::mutator::Mutator::new(&mut rng);
        vcd_target = mutator.mutate(&vcd_target, &empty_corpus);
    }
    if std::fs::write(&vcd_mut, &vcd_target).is_err() {
        let _ = std::fs::remove_file(&vcd_base);
        return mk_v(
            Category::CleanError,
            Oracle::O1NoCrash,
            "gagal tulis VCD mutasi",
        );
    }

    let mcmd = |args2: Vec<String>| -> crate::runner::Outcome {
        with_micd_isolated(|| crate::runner::run_args(&args2, timeout_ms))
    };
    let vcd_mut_s = vcd_mut.to_string_lossy().to_string();
    let vcd_base_s = vcd_base.to_string_lossy().to_string();
    let vcd_out_s = vcd_out.to_string_lossy().to_string();

    // ── 3. Kombinasi mwave subcommand (2 acak dari 10) ──
    // WAV-16 decode (protokol APB/AXI4Lite/AHB) — area BELUM di-fuzz
    // sebelumnya (daftar lama 8 subcommand tanpa decode).
    let cmds: [Vec<String>; 10] = [
        vec!["mwave".into(), "stats".into(), vcd_mut_s.clone()],
        vec!["mwave".into(), "tree".into(), vcd_mut_s.clone()],
        vec![
            "mwave".into(),
            "search".into(),
            vcd_mut_s.clone(),
            "*".into(),
        ],
        vec!["mwave".into(), "export".into(), vcd_mut_s.clone()],
        vec![
            "mwave".into(),
            "compare".into(),
            vcd_base_s.clone(),
            vcd_mut_s.clone(),
        ],
        vec![
            "mwave".into(),
            "filter".into(),
            vcd_mut_s.clone(),
            "q".into(),
            "clk".into(),
        ],
        vec![
            "mwave".into(),
            "merge".into(),
            vcd_base_s.clone(),
            vcd_mut_s.clone(),
            "-o".into(),
            vcd_out_s.clone(),
        ],
        vec![
            "mwave".into(),
            "get".into(),
            vcd_mut_s.clone(),
            "--at".into(),
            "0".into(),
        ],
        vec![
            "mwave".into(),
            "decode".into(),
            vcd_mut_s.clone(),
            "--proto".into(),
            "apb".into(),
        ],
        vec![
            "mwave".into(),
            "decode".into(),
            vcd_mut_s.clone(),
            "--proto".into(),
            "axi4lite".into(),
        ],
    ];
    let n = 1 + rng.below(2);
    let mut stage_slow = false;
    for _ in 0..n {
        let idx = rng.below(cmds.len());
        let o = mcmd(cmds[idx].clone());
        stage_slow |= o.slow;
        match o.kind {
            crate::runner::Kind::Ok => {}
            crate::runner::Kind::CleanError => {
                // VCD corrupt → error parser wajar (bukan bug).
                let _ = std::fs::remove_file(&vcd_base);
                let _ = std::fs::remove_file(&vcd_mut);
                return mk_v(
                    Category::CleanError,
                    Oracle::O1NoCrash,
                    "mwave clean error (VCD invalid)",
                );
            }
            crate::runner::Kind::Panic => {
                let _ = std::fs::remove_file(&vcd_base);
                let _ = std::fs::remove_file(&vcd_mut);
                return mk_v(
                    Category::Panic,
                    Oracle::O1NoCrash,
                    &format!("mwave panic: {}", o.stderr),
                );
            }
            crate::runner::Kind::Abort => {
                let _ = std::fs::remove_file(&vcd_base);
                let _ = std::fs::remove_file(&vcd_mut);
                return mk_v(
                    Category::Abort,
                    Oracle::O1NoCrash,
                    &format!("mwave abort: {}", o.stderr),
                );
            }
            crate::runner::Kind::Crash(code) => {
                let _ = std::fs::remove_file(&vcd_base);
                let _ = std::fs::remove_file(&vcd_mut);
                return mk_v(
                    Category::Panic,
                    Oracle::O1NoCrash,
                    &format!("mwave crash code {code}: {}", o.stderr),
                );
            }
            crate::runner::Kind::Hang => {
                let _ = std::fs::remove_file(&vcd_base);
                let _ = std::fs::remove_file(&vcd_mut);
                return mk_v(
                    Category::Hang,
                    Oracle::O1NoCrash,
                    &format!("mwave hang > {} ms", timeout_ms),
                );
            }
        }
    }

    // ── 4. O4 stats double-run (output identik antar run) ──
    let stats_args = vec!["mwave".into(), "stats".into(), vcd_mut_s.clone()];
    let o1 = mcmd(stats_args.clone());
    let o2 = mcmd(stats_args);
    if o1.kind == crate::runner::Kind::Ok
        && o2.kind == crate::runner::Kind::Ok
        && o1.stdout != o2.stdout
    {
        let _ = std::fs::remove_file(&vcd_base);
        let _ = std::fs::remove_file(&vcd_mut);
        return mk_v(
            Category::NonDeterministic,
            Oracle::O4Determinism,
            "mwave stats non-deterministik: dua run identik hasil beda",
        );
    }

    let _ = std::fs::remove_file(&vcd_base);
    let _ = std::fs::remove_file(&vcd_mut);
    let _ = std::fs::remove_file(&vcd_out);
    if o1.slow || o2.slow || stage_slow {
        // mwave stats double-run atau stage acak selesai via perpanjangan
        // progresif (kind sudah Ok semua di titik ini — Hang/Crash/Panic
        // return lebih awal di atas).
        return mk_v(Category::Slow, Oracle::O1NoCrash, "mwave lambat-berprogres");
    }
    mk_v(
        Category::Ok,
        Oracle::O1NoCrash,
        "vcd pipeline ok: mwave robust + deterministic",
    )
}
