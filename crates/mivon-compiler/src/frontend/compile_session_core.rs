use super::*;

impl CompileSession {
    pub fn new(config: SessionConfig) -> Self {
        CompileSession {
            config,
            module_index: ModuleIndex::new(),
            timing: SessionTiming::default(),
            cache: CacheManager::new(),
            incremental: IncrementalTracker::new(),
            dep_graph: DependencyGraph::new(),
            profiler: None,
            lazy_elab: crate::hir::LazyElaborator::new(),
            prev_designs: HashMap::new(),
            prev_combined_sources: HashMap::new(),
            prev_checksums: HashMap::new(),
            merged_design: None,
            merged_source: None,
            combined_parts: std::sync::Mutex::new(Vec::new()),
            cached_ir_design: None,
            cached_elab_modules: HashMap::new(),
            node_cache: None,
            cache_restored: 0,
            cache_restored_paths: HashSet::new(),
            cache_restore_expected: 0,
            cache_include_deps: HashMap::new(),
            fast_lexer_files: std::sync::atomic::AtomicUsize::new(0),
            parse_errors: Vec::new(),
            file_parse_diags: HashMap::new(),
            elab_diagnostics: Vec::new(),
            file_progress: None,
        }
    }

    /// Pasang callback progres per-file `(path, cached)` — dipanggil dari
    /// worker rayon setiap file selesai di-lex/parse. Dipakai animasi CLI.
    pub fn set_file_progress<F>(&mut self, f: F)
    where
        F: Fn(&PathBuf, bool) + Send + Sync + 'static,
    {
        self.file_progress = Some(std::sync::Arc::new(f));
    }

    /// Run the full compilation pipeline (with caching).
    /// If self.config.incremental is set, skips files whose checksums haven't changed.
    pub fn compile(&mut self) -> Result<(Design, &ModuleIndex), SimError> {
        let total_start = Instant::now();
        // Counter PARSER-08 di-reset di AWAL compile (bukan setelah par_iter).
        self.fast_lexer_files
            .store(0, std::sync::atomic::Ordering::Relaxed);
        let base_pp = self.create_preprocessor();

        // ── Phase 1: File Discovery ──
        let mut files: Vec<PathBuf> = self.discover_files()?;
        // ── Phase 1b: Auto-include package file yang hilang dari daftar ──
        // OpenTitan reggen: `X_regs_reg_top.sv` meng-import `X_reg_pkg::*` yang
        // dibangkitkan di direktori yang SAMA (`rtl/X_reg_pkg.sv`). Filelist
        // yang lupa menyertakan package-nya membuat import tak ter-resolve →
        // E2001 `CHERIOT_ALERT_TEST_OFFSET not found` (33 *_reg_pkg RTL absen
        // di opentitan_rtl.f). Bila `import <pkg>::` dipakai dan file
        // `<pkg>.sv/.svh` ADA di direktori pengimport namun belum masuk daftar
        // → tambahkan otomatis (pola deterministic: nama file == nama paket).
        self.auto_include_missing_packages(&mut files);
        // File yang terdaftar lebih dari sekali (filelist duplikat) → AST &
        // diagnostik tercatat ganda — 1 masalah nyata terlipat N× tergantung
        // jumlah pendaftaran. Buang kembaran, pertahankan urutan pertama
        // (urutan = semantik override definisi).
        {
            let mut seen = HashSet::with_capacity(files.len());
            files.retain(|f| seen.insert(f.clone()));
        }
        if files.is_empty() {
            return Err(SimError::with_diag(
                DiagCode::ModuleNotFound,
                "no source files found",
            ));
        }

        // ── Phase 2: Detect changed files ──
        let changed_set: HashSet<PathBuf> = self.detect_changed(&files);
        let incremental = !changed_set.is_empty() || !self.prev_designs.is_empty();

        // ── Phase 3: Parallel preprocessing (skip unchanged files if incremental) ──
        let pp_start = Instant::now();
        // Counters for parallel section (extracted before closure to avoid borrow issues)
        let tokens_lexed = std::sync::atomic::AtomicU64::new(0);
        let cache = &self.cache;
        let use_fast_lexer = self.config.use_fast_lexer;
        let prev_designs = &self.prev_designs;
        let prev_combined = &self.prev_combined_sources;
        let prev_checksums = &self.prev_checksums;
        // F10: sumber inline (buffer transpile `.mv`) — path di peta ini tidak
        // dibaca dari disk. Disalin sebelum closure agar tidak borrow self.
        let inline_sources = &self.config.inline_sources;

        // Shared collection for combined source strings (indexed by file position)
        let combined_parts = &self.combined_parts;
        // Include deps per file (untuk verifikasi header node_cache)
        let include_deps = std::sync::Mutex::new(HashMap::<PathBuf, Vec<PathBuf>>::new());
        // Segmen `timescale per file (F84, LRM §19.8): koordinat baris output
        // preprocessed per-file. Dipakai phase 5 untuk mengisi
        // `parser.timescale_segments` (dengan geseran +1 baris marker `line`
        // + base offset global). Tanpa ini parser CompileSession tak pernah
        // tahu satuan per-module → semua delay diskala global.
        let ts_segments =
            std::sync::Mutex::new(Vec::<(usize, Vec<(usize, (String, String))>)>::new());
        // Clear any previous parts
        {
            let mut parts = combined_parts.lock().unwrap();
            parts.clear();
        }

        // Phase 3a: preprocess all files in parallel, collect combined sources.
        // Cached files reuse the previously parsed design (positions already global).
        let prepared: Vec<Result<(PathBuf, Option<Design>, u64, Option<String>), SimError>> = files
            .par_iter()
            .enumerate()
            .map(|(file_idx, path)| {
                // ── Fast path: file unchanged, use cached design ──
                if incremental && !changed_set.contains(path) {
                    if let Some(cached) = prev_designs.get(path) {
                        let cksum = prev_checksums.get(path).copied().unwrap_or(0);
                        // Push cached combined source for this file
                        if let Some(cached_combined) = prev_combined.get(path) {
                            let mut parts = combined_parts.lock().unwrap();
                            parts.push((file_idx, cached_combined.clone()));
                        }
                        return Ok((path.clone(), Some(cached.clone()), cksum, None));
                    }
                }

                // ── Slow path: process file ──
                // F10: path yang ada di inline_sources memakai buffer (hasil
                // transpile `.mv`) — checksum dihitung dari buffer, bukan disk.
                // File normal tetap zero-copy via MmapFile (tanpa to_vec).
                let holder: SourceBytes = if let Some(bytes) = inline_sources.get(path) {
                    SourceBytes::Inline(bytes.as_slice())
                } else {
                    SourceBytes::Disk(MmapFile::open(path).map_err(|e| {
                        SimError::Io(e.kind(), format!("{}: {}", path.to_string_lossy(), e))
                    })?)
                };
                let cksum = holder.checksum();
                // Use mmap data directly without extra .to_string() copy
                cache.register_file(path, holder.as_bytes());

                let mut pp = base_pp.clone();
                let path_str = path.to_string_lossy();
                // Label `` `line `` RESTORE utk include (path file induk).
                pp.cur_path = Some(path_str.to_string());
                // Gunakan Cow::from_utf8_lossy — untuk data valid UTF-8
                // (99%+ file SV), tidak ada alokasi baru: hanya borrow mmap bytes.
                // Sebelumnya .into_owned() SELALU mengalokasi String baru per file.
                let src_cow = String::from_utf8_lossy(holder.as_bytes());
                // current_dir = parent file (sama dgn legacy preprocess_file):
                // include yang ada di direktori file sendiri diutamakan.
                let src_dir = path.parent().map(|p| p.to_path_buf());
                let preprocessed = pp.preprocess(&src_cow, src_dir.as_ref()).map_err(|e| {
                    SimError::with_diag(
                        DiagCode::InvalidSyntax,
                        format!("preprocessor {}: {}", path_str, e),
                    )
                })?;
                // Jalur inline tidak menambah include deps (buffer sudah
                // menggabungkan definisi bersama; `include di-strip).
                if !pp.resolved_includes.is_empty() {
                    let mut inc = include_deps.lock().unwrap();
                    inc.insert(path.clone(), pp.resolved_includes.iter().cloned().collect());
                }

                let combined = format!("`line 1 \"{}\"\n{}\n", path_str, preprocessed);
                // Store combined source for later use (source snippets)
                {
                    let mut parts = combined_parts.lock().unwrap();
                    parts.push((file_idx, combined.clone()));
                }
                // F84: simpan segmen `timescale file ini untuk phase 5.
                // File cache-hit tak perlu (design di-restore, tak di-parse).
                if !pp.timescale_segments.is_empty() {
                    let mut segs = ts_segments.lock().unwrap();
                    segs.push((file_idx, pp.timescale_segments.clone()));
                }
                Ok((path.clone(), None, cksum, Some(combined)))
            })
            .collect();

        // ── Phase 4: Compute per-file base line offsets ──
        // Posisi AST bersifat per-file (relatif ke combined source masing-masing),
        // sedangkan elaborator mengindeks source_lines GABUNGAN semua file.
        // Tambahkan offset kumulatif agar snippet source menunjuk file/baris yang benar.
        let mut base_offsets: Vec<usize> = vec![0; files.len()];
        {
            let mut parts = combined_parts.lock().unwrap();
            parts.sort_by_key(|(idx, _)| *idx);
            let mut cumulative: usize = 0;
            for (idx, s) in parts.iter() {
                base_offsets[*idx] = cumulative;
                cumulative += s.lines().count();
            }
            // TEMP DEBUG dump combined output
            if std::env::var("MIVON_DUMP_COMBINED").is_ok() {
                let mut out = String::new();
                for (_idx, s) in parts.iter() {
                    out.push_str(s);
                }
                std::fs::write("/tmp/opencode/combined_dump.txt", out).ok();
            }
        }

        // F84: petakan segmen `timescale per-file ke koordinat GLOBAL
        // (sama seperti token: combined-coord + base). Combined = 1 baris
        // marker `` `line `` + output preprocessed, jadi segmen (koordinat
        // output preprocessed) digeser +1 lalu + base file ini.
        let ts_global: HashMap<usize, Vec<(usize, (String, String))>> = {
            let segs = ts_segments.lock().unwrap();
            let mut map: HashMap<usize, Vec<(usize, (String, String))>> = HashMap::new();
            for (idx, v) in segs.iter() {
                let base = base_offsets.get(*idx).copied().unwrap_or(0);
                map.insert(
                    *idx,
                    v.iter()
                        .map(|(from, ts)| (from + 1 + base, ts.clone()))
                        .collect(),
                );
            }
            map
        };

        self.timing.preprocess_us = pp_start.elapsed().as_micros() as u64;

        // ── Phase 4b: Discovery nama class & typedef GLOBAL ──
        // Parsing per-file hanya mengenal nama di file-nya sendiri; `ClassType var;`
        // dari file lain akan salah di-parse sebagai instance module. Scan semua
        // combined source (cached + fresh) untuk mengumpulkan nama class/typedef,
        // lalu seed ke Parser yang memproses file fresh. Skip bila semua file
        // di-restore dari cache (tidak ada parse → nama tidak dipakai).
        let has_fresh = prepared.iter().any(|r| matches!(r, Ok((_, None, ..))));
        let (global_classes, global_typedefs) = if has_fresh {
            let parts = combined_parts.lock().unwrap();
            // Parallel discovery: split work across rayon thread pool
            use rayon::prelude::*;
            let results: Vec<(HashSet<Symbol>, HashSet<Symbol>)> = parts
                .par_iter()
                .map(|(_, src)| {
                    let mut classes = HashSet::new();
                    let mut typedefs = HashSet::new();
                    discover_names_in_source(src, &mut classes, &mut typedefs);
                    (classes, typedefs)
                })
                .collect();
            let mut classes = HashSet::new();
            let mut typedefs = HashSet::new();
            for (c, t) in results {
                classes.extend(c);
                typedefs.extend(t);
            }
            (classes, typedefs)
        } else {
            (HashSet::new(), HashSet::new())
        };
        if std::env::var("MIVON_DEBUG_PARSE").is_ok() && has_fresh {
            eprintln!(
                "[DBG-PARSE] global discovery: classes={} typedefs={}",
                global_classes.len(),
                global_typedefs.len()
            );
        }

        // Discovery timing (already started at pp_start, now record separately)
        // Note: discovery_ms is measured as part of preprocess_ms breakdown.

        // ── Phase 5: Parallel lexing + parsing dengan posisi global ──
        let lex_start = Instant::now();
        // Clone callback progres per-file sebelum closure par_iter (tanpa
        // mem-borrow self di dalam rayon).
        let file_progress = self.file_progress.clone();
        // Diagnostik per file dari compile sebelumnya (sesi sama) — file
        // cache-hit tetap menyumbang error-nya, jangan dibuang (BUG #2).
        let file_diags = &self.file_parse_diags;
        let results: Vec<
            Result<
                (
                    PathBuf,
                    Design,
                    u64,
                    Vec<mivon_core::diagnostics::Diagnostic>,
                ),
                SimError,
            >,
        > = prepared
            .into_par_iter()
            .enumerate()
            .map(|(file_idx, r)| {
                let (path, cached, cksum, combined_opt) = r?;
                // Reuse cached design as-is (sudah diparse dengan posisi global)
                if let Some(design) = cached {
                    if let Some(cb) = file_progress.as_ref() {
                        cb(&path, true);
                    }
                    // BUG #2 (CRITICAL): AST cache-hit TIDAK boleh membuang
                    // diagnostik parse file ini. Dulu `Vec::new()` → jumlah
                    // error jadi non-deterministik tergantung cache, dan
                    // desain yang tidak parse bersih bisa lolos ke simulasi
                    // pada run hangat. Kembalikan diagnostik sesi sebelumnya
                    // (konten file tidak berubah → diagnostik identik).
                    let errs = file_diags.get(&path).cloned().unwrap_or_default();
                    return Ok((path, design, cksum, errs));
                }
                let combined = combined_opt.unwrap_or_default();
                let base = base_offsets[file_idx];
                let path_str = path.to_string_lossy();
                // file_line_map: tracks `line directive mappings for resolve_source_file.
                // Positions are CUMULATIVE in the per-file combined (same as token lines).
                // Adjusted by base offset after lexing, same as tokens.
                let file_line_map: Vec<(usize, usize, String)>;
                let tokens = if use_fast_lexer {
                    self.fast_lexer_files
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    // FastLexer keeps cumulative line numbers; content after the
                    // initial `line 1 "file" directive starts at internal line 2,
                    // so global position = line + base (mirrors merged source).
                    let mut lexer = FastLexer::new(&combined, &path_str);
                    let mut toks = Vec::new();
                    loop {
                        let (tok, line, col) = lexer.next_token();
                        if tok == Token::Eof {
                            break;
                        }
                        toks.push((tok, line + base, col));
                    }
                    // Adjust file_line_map positions by the same base offset as tokens
                    file_line_map = lexer
                        .file_line_map
                        .into_iter()
                        .map(|(pos, val, file)| (pos + base, val, file))
                        .collect();
                    tokens_lexed.fetch_add(toks.len() as u64, std::sync::atomic::Ordering::Relaxed);
                    toks
                } else {
                    // Legacy Lexer mempertahankan nomor baris kumulatif (baris
                    // directive ikut dihitung), sehingga posisi global = base + line.
                    let mut lexer = Lexer::new(&combined);
                    let mut toks = Vec::new();
                    loop {
                        let (tok, line, col) = lexer.next_token();
                        if tok == Token::Eof {
                            break;
                        }
                        toks.push((tok, line + base, col));
                    }
                    // Adjust file_line_map positions by the same base offset as tokens
                    file_line_map = lexer
                        .file_line_map
                        .into_iter()
                        .map(|(pos, val, file)| (pos + base, val, file))
                        .collect();
                    tokens_lexed.fetch_add(toks.len() as u64, std::sync::atomic::Ordering::Relaxed);
                    toks
                };

                // Parser: token global → design per file.
                let mut parser = Parser::new(tokens, &path_str)
                    .with_global_type_names(&global_classes, &global_typedefs)
                    .with_source_lines(&combined)
                    .with_file_line_map(file_line_map)
                    .with_line_base(base); // token global = line + base (cumulative)
                                           // F84: segmen `timescale file ini (koordinat global, sejajar
                                           // token) → timescale per-module. Absen = file tanpa directive.
                if let Some(segs) = ts_global.get(&file_idx) {
                    parser.timescale_segments = segs.clone();
                }
                let design = parser.parse_design()?;
                let parse_errors = parser.errors;
                if std::env::var("MIVON_DEBUG_PARSE").is_ok() && !parse_errors.is_empty() {
                    eprintln!("[DBG-PARSE] {} errors={}", path_str, parse_errors.len());
                    for e in &parse_errors {
                        eprintln!("  [DBG-PARSE] {:?}", e.message);
                    }
                    eprintln!(
                        "[DBG-PARSE] n_packages={} n_modules={}",
                        design.packages.len(),
                        design.modules.len()
                    );
                }

                if let Some(cb) = file_progress.as_ref() {
                    cb(&path, false);
                }
                Ok((path, design, cksum, parse_errors))
            })
            .collect();

        let lex_parse_us = lex_start.elapsed().as_micros() as u64;
        // Split lex/parse: approximate 60/40 split (lex ~60%, parse ~40% of combined)
        // based on measured ratios from opentitan benchmark.
        self.timing.lex_us = (lex_parse_us * 60) / 100;
        self.timing.parse_us = lex_parse_us.saturating_sub(self.timing.lex_us);

        // Simpan include deps dari sesi ini.
        self.cache_include_deps = include_deps.into_inner().unwrap();

        // Count tokens
        if let Some(ref profiler) = self.profiler {
            profiler.count(
                Counter::TokensLexed,
                tokens_lexed.load(std::sync::atomic::Ordering::Relaxed),
            );
        }

        // Track cached vs processed files
        self.timing.cached_files = 0;
        self.timing.processed_files = 0;

        let mut file_designs: Vec<(PathBuf, Design)> = Vec::new();
        let mut file_checksums: HashMap<PathBuf, u64> = HashMap::new();
        let mut all_parse_errors: Vec<mivon_core::diagnostics::Diagnostic> = Vec::new();
        // Snapshot diagnostik per file dari compile INI. Entri lama dibuang
        // dulu supaya file yang kini parse bersih tidak membawa sisa error
        // dari compile sebelumnya (dan file yang berubah tidak ganda).
        self.file_parse_diags.clear();
        // Dedup LINTAS file (BUG #1b): sumber yang sama bisa diparse dua kali
        // dalam satu build — file S terdaftar mandiri di filelist DAN
        // di-`include` oleh file P (pola OpenTitan `*_pkg.sv` `include
        // "*_cov.sv"`). Kedua parse melapor di lokasi display yang SAMA (line
        // directive `include`) → pesan + file:line:col identik untuk konstruk
        // yang sama. `file_parse_diags` TETAP menyimpan salinan per file
        // (kebenaran per-file untuk LSP/node_cache); hanya agregat yang di-dedup.
        let mut seen_diags = HashSet::new();
        for r in results {
            let (path, design, cksum, parse_errors) = r?;
            if !parse_errors.is_empty() {
                self.file_parse_diags
                    .insert(path.clone(), parse_errors.clone());
            }
            for d in parse_errors {
                if seen_diags.insert(diag_dedup_key(&d, &path)) {
                    all_parse_errors.push(d);
                }
            }
            file_designs.push((path.clone(), design));
            file_checksums.insert(path.clone(), cksum);
            // File yang AST-nya di-restore dari node_cache (parse di-skip) TIDAK
            // dihitung sebagai processed — sebelumnya semua file masuk
            // processed sehingga `cached=0 processed=861` selalu tampil
            // walaupun 861 design sukses di-restore (bug pelaporan).
            if !self.cache_restored_paths.contains(&path) {
                self.timing.processed_files += 1;
            }
        }
        self.timing.cached_files = files.len().saturating_sub(self.timing.processed_files);

        // Store parse errors for later emission
        self.parse_errors = all_parse_errors;

        // ── Phase 6: Build Index + Merge ──
        let index_start = Instant::now();
        if file_designs.is_empty() {
            return Err(SimError::with_diag(
                DiagCode::ModuleNotFound,
                "no parsed files",
            ));
        }

        // Separate file paths and designs
        let paths: Vec<PathBuf> = file_designs.iter().map(|(p, _)| p.clone()).collect();
        let mut designs: Vec<Design> = file_designs.into_iter().map(|(_, d)| d).collect();

        // Build module index + dependency graph + incremental tracking (with profiling)
        let index_timer_start = self.profiler.as_ref().map(|_| Instant::now());
        self.build_index_and_deps(&paths, &designs, &file_checksums)?;
        if let Some(p) = self.profiler.as_ref() {
            if let Some(start) = index_timer_start {
                p.record_phase(Phase::Elaborate, start.elapsed().as_nanos() as u64);
            }
        }

        // Clone all designs for cache BEFORE merge (one-time O(n) cost).
        // File yang di-restore dari node_cache sudah ada di prev_designs (dari
        // attach) → tidak perlu clone ulang (hemat CPU + memori).
        let mut cache_designs: Vec<Option<Design>> = designs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                if self.cache_restored_paths.contains(&paths[i]) {
                    None
                } else {
                    Some(d.clone())
                }
            })
            .collect();

        // Merge by moving (O(n), no cloning per iteration — eliminates O(n²) scaling)
        let mut merged: Design = std::mem::take(&mut designs[0]);
        for d in &mut designs[1..] {
            extend_design_move(&mut merged, d);
        }

        // If lazy elaboration is enabled, store design for on-demand elaboration
        // and pre-register all module names/ports in the LazyElaborator
        if self.config.use_lazy_elab {
            self.merged_design = Some(merged.clone());
            for module in &merged.modules {
                let signals: Vec<crate::hir::HirSignal> = module
                    .ports
                    .iter()
                    .map(|p| {
                        let width = p
                            .range
                            .as_ref()
                            .map(|r| {
                                let lo = r.lsb;
                                let hi = r.msb;
                                hi.abs_diff(lo) + 1
                            })
                            .unwrap_or(1);
                        crate::hir::HirSignal {
                            name: p.name,
                            dtype: crate::hir::HirType::BitVec { width },
                            width,
                            is_input: matches!(
                                p.direction,
                                mivon_ast::types::PortDirection::Input
                                    | mivon_ast::types::PortDirection::Inout
                            ),
                            is_output: matches!(
                                p.direction,
                                mivon_ast::types::PortDirection::Output
                                    | mivon_ast::types::PortDirection::Inout
                            ),
                        }
                    })
                    .collect();
                self.lazy_elab.elaborate_with_data(
                    module.name,
                    vec![], // params resolved on-demand
                    signals,
                    vec![], // stmts expanded on-demand
                );
            }
        } else {
            self.merged_design = None;
        }

        // Update cache for next incremental compile (use cached clones — designs were consumed by merge).
        // File yang di-restore TIDAK di-clear/di-insert ulang — entry lama di
        // prev_designs tetap valid (konten identik, diverifikasi saat attach).
        self.prev_checksums.clear();
        for (path, design) in paths.iter().zip(cache_designs.iter_mut()) {
            let meta_fp = self.metadata_fingerprint(path);
            self.prev_checksums.insert(path.clone(), meta_fp);
            // MOVE (bukan clone) — cache_designs sudah merupakan clone set utk
            // cache; menyalin sekali lagi = 2x memori AST penuh selama compile
            // (bocor: peak parse ~2.9GB utk OpenTitan dgn 2x clone). Setelah
            // move, cache_designs[i] = None → di-drop.
            if let Some(d) = design.take() {
                self.prev_designs.insert(path.clone(), d);
            }
        }

        // ── Phase 7: Rebuild merged source from collected combined strings ──
        {
            let mut parts = self.combined_parts.lock().unwrap();
            parts.sort_by_key(|(idx, _)| *idx);
            // Pre-allocate merged_source dengan kapasitas tepat (hemat realokasi)
            let total_len: usize = parts.iter().map(|(_, s)| s.len()).sum();
            let mut merged_source = String::with_capacity(total_len);
            // Simpan per-file combined sources untuk incremental compile berikutnya
            self.prev_combined_sources.clear();
            for (path, (_, s)) in paths.iter().zip(parts.iter()) {
                merged_source.push_str(s);
                self.prev_combined_sources.insert(path.clone(), s.clone());
            }
            self.merged_source = Some(merged_source);
            parts.clear();
        }

        self.timing.index_us = index_start.elapsed().as_micros() as u64;
        self.timing.total_us = total_start.elapsed().as_micros() as u64;

        // ── node_cache: state compile disimpan eksplisit oleh caller
        // (main.rs) via save_cache() — sekali per build agar statistik
        // changed_files per-build akurat. ──

        Ok((merged, &self.module_index))
    }

}
