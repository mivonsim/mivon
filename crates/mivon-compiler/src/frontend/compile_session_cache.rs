use super::*;

impl CompileSession {
    pub fn open_cache_no_restore(&mut self, mut db: ProjectCache) {
        let current_flags = node_cache::flags_hash(&self.config.defines, &self.config.incdirs);
        db.flags_hash = current_flags;
        db.dirty = true;

        self.collect_cache_include_deps(&db);

        db.restored = 0;
        self.node_cache = Some(db);
        self.cache_restored = 0;
        self.cache_restored_paths = HashSet::new();
        self.cache_restore_expected = Self::restorable_count(&self.config);
    }

    /// Himpunan path restorable (sources + libfiles − inline, unik) — Fase 6.
    pub(crate) fn restorable_paths(config: &SessionConfig) -> HashSet<PathBuf> {
        config
            .sources
            .iter()
            .chain(config.libfiles.iter())
            .filter(|p| !config.inline_sources.contains_key(*p))
            .cloned()
            .collect()
    }

    /// Jumlah path restorable — penyebut gerbang reuse IR cache.
    pub(crate) fn restorable_count(config: &SessionConfig) -> usize {
        Self::restorable_paths(config).len()
    }

    /// Salin include deps dari database (dipakai saat save ulang).
    pub(crate) fn collect_cache_include_deps(&mut self, db: &ProjectCache) {
        let mut include_deps = HashMap::new();
        for (p, meta) in db.files.iter() {
            if !meta.include_hashes.is_empty() {
                include_deps.insert(
                    p.clone(),
                    meta.include_hashes.iter().map(|(d, _)| d.clone()).collect(),
                );
            }
        }
        self.cache_include_deps = include_deps;
    }

    pub fn attach_cache(&mut self, mut db: ProjectCache) -> usize {
        let current_flags = node_cache::flags_hash(&self.config.defines, &self.config.incdirs);
        // Koreksi correctness: defines/incdirs berubah → preprocessed output
        // meng-embed ekspansi makro lama → SEMUA file harus di-reprocess.
        let flags_changed = db.flags_hash != 0 && db.flags_hash != current_flags;
        db.flags_hash = current_flags;
        if flags_changed {
            db.dirty = true;
        }
        // Set flags_hash untuk save berikutnya (sebelum restore tidak
        // diperlukan; record_file memakai current_flags pada save_cache).

        let mut restored = 0usize;
        let mut restored_paths = HashSet::new();
        let sources: Vec<PathBuf> = self
            .config
            .sources
            .iter()
            .chain(self.config.libfiles.iter())
            // F10: path inline (buffer transpile `.mv`) TIDAK di-restore —
            // kontennya tidak stabil di disk (hash basis buffer vs .mv) dan
            // selalu di-transpile ulang tiap run. node_cache hanya untuk file disk.
            .filter(|p| !self.config.inline_sources.contains_key(*p))
            .cloned()
            .collect();
        // Fase 6: penyebut gerbang = himpunan restorable (unik), bukan
        // `sources.len()` — libfile yang tak-terestore harus menggagalkan.
        self.cache_restore_expected = sources.iter().collect::<HashSet<_>>().len();

        if !flags_changed {
            // Parallel restore: baca + hash + deserialize per file (independen).
            // `&db` aman dibagi antar thread (ProjectCache adalah Sync).
            let db_ref = &db;
            let restored_items: Vec<(PathBuf, Design, String)> = sources
                .par_iter()
                .filter_map(|path| {
                    let Ok(content) = std::fs::read(path) else {
                        return None;
                    };
                    let hash = compute_checksum(&content);
                    // Koreksi correctness: jangan reuse bila header berubah.
                    if !db_ref.deps_unchanged(path, hash).unwrap_or(false) {
                        return None;
                    }
                    // BUG #2 (CRITICAL): file dengan diagnostik parse TIDAK
                    // boleh di-restore — AST cache tidak membawa error-nya,
                    // sehingga run hangat melaporkan 0 error dan desain yang
                    // gagal parse lolos ke simulasi (silent miscompilation).
                    // File ini di-parse ulang tiap run → jumlah & isi error
                    // deterministik: dingin == hangat. Entry `diag.mdb`
                    // dikunci ke content hash yang sama; file berubah →
                    // hash beda → tidak menahan restore (AST miss sudah
                    // cukup untuk memaksa parse ulang).
                    if db_ref
                        .get_diags(path)
                        .is_some_and(|d| d.content_hash == hash && !d.entries.is_empty())
                    {
                        return None;
                    }
                    let ast = db_ref
                        .get_ast(path, hash)
                        .and_then(|bytes| node_cache::deserialize_design(&bytes))?;
                    // Fase 0 (Kritik B): ref tanpa clone PreprocEntry penuh —
                    // clone hanya combined String, bukan timescale_segments.
                    let combined = db_ref.get_preprocessed_combined(path, hash)?.to_owned();
                    Some((path.clone(), ast, combined))
                })
                .collect();

            for (path, design, combined) in restored_items {
                self.prev_designs.insert(path.clone(), design);
                self.prev_checksums
                    .insert(path.clone(), self.metadata_fingerprint(&path));
                self.prev_combined_sources.insert(path.clone(), combined);
                // Touch LRU (Kritik 6 db.md): file yang di-restore dianggap
                // baru diakses → tidak di-evict GC.
                if let Some(h) = db.files.get(&path).map(|m| m.content_hash) {
                    db.touch_ast(&path, h);
                    db.touch_preproc(&path, h);
                    db.touch_verify(h);
                }
                restored += 1;
                restored_paths.insert(path);
            }
        }

        // ── Debug node_cache (guard env MIVON_DEBUG_NODE_CACHE): ukur titik kegagalan
        // restore agar run hangat tidak full rebuild (cached=0). ──
        if std::env::var("MIVON_DEBUG_NODE_CACHE").is_ok() {
            let db_ref = &db;
            let mut deps_ok = 0usize;
            let mut ast_ok = 0usize;
            let mut pre_ok = 0usize;
            for path in &sources {
                if let Ok(content) = std::fs::read(path) {
                    let hash = compute_checksum(&content);
                    if db_ref.deps_unchanged(path, hash).unwrap_or(false) {
                        deps_ok += 1;
                        if db_ref.get_ast(path, hash).is_some() {
                            ast_ok += 1;
                            // Fase 0: cek tanpa clone.
                            if db_ref.has_valid_preproc(path, hash) {
                                pre_ok += 1;
                            }
                        }
                    }
                }
            }
            eprintln!(
                "[node_cache-DBG] attach: files={} flags(db)={:x} flags(cur)={:x} flags_changed={} deps_ok={} ast_ok={} preproc_ok={} restored={}",
                db.files.len(),
                db.flags_hash,
                current_flags,
                flags_changed,
                deps_ok,
                ast_ok,
                pre_ok,
                restored
            );
        }

        self.collect_cache_include_deps(&db);

        db.restored = restored;
        db.dirty = false;
        self.node_cache = Some(db);
        self.cache_restored = restored;
        self.cache_restored_paths = restored_paths;
        restored
    }

    /// Simpan seluruh state compile ke node_cache (file terdaftar, AST, combined
    /// source, dependency graph, symbol index, verify cache, diag).
    pub fn save_cache(&mut self) -> Result<Option<CacheStats>, String> {
        if self.node_cache.is_none() {
            return Ok(None);
        }

        let flags = node_cache::flags_hash(&self.config.defines, &self.config.incdirs);
        let file_deps = self.compute_file_deps();

        // ── Fase 1: kumpulkan data per file (ringan untuk warm run —
        // file restored tidak dibaca ulang / tidak diserialize). ──
        let t_gather = std::time::Instant::now();
        // Cache AST-hash per path utk fase 2 (verify ast_hash) — sebelumnya
        // serialize_design() dieksekusi 2x per file (1270 + 1359) → ~1GB
        // serialize ulang sia-sia. Compute hash SEKALI dari bytes fase 1.
        let mut ast_hash_cache: HashMap<PathBuf, u64> = HashMap::new();
        let mut items: Vec<(
            PathBuf,
            u64,
            u64,
            Vec<PathBuf>,
            node_cache::FileStatus,
            Option<String>,
            Option<Vec<u8>>,
            Vec<(PathBuf, u64)>,
        )> = Vec::new();
        let mut hash_by_path: HashMap<PathBuf, u64> = HashMap::new();
        let mut built_changed = 0usize;

        // ── Parallel gather ──
        // save_cache untuk design besar terukur lambat: 32.9s gather utk 3888
        // file OpenTitan (fs::read + serialize_design bincode + include hash —
        // SEQUENTIAL). Semua komponen baca-only → par_iter (skala core).
        use rayon::prelude::*;
        let entries: Vec<(PathBuf, &Design)> = self
            .prev_designs
            .iter()
            .map(|(p, d)| (p.clone(), d))
            .collect();
        // Pre-hash SEMUA distinct include sekali (paralel) — cache by path
        // tanpa kontensi Mutex antar worker.
        let distinct_incs: std::collections::HashSet<PathBuf> = self
            .cache_include_deps
            .values()
            .flatten()
            .cloned()
            .collect();
        let inc_hashes: HashMap<PathBuf, u64> = distinct_incs
            .par_iter()
            .map(|inc| {
                let h = std::fs::read(inc)
                    .map(|b| compute_checksum(&b))
                    .unwrap_or(0);
                (inc.clone(), h)
            })
            .collect();

        let gathered: Vec<(
            Option<PathBuf>, // None = inline (skip)
            u64,             // content_hash
            u64,             // size
            Vec<PathBuf>,    // deps
            node_cache::FileStatus,
            Option<String>,      // combined
            Option<Vec<u8>>,     // design_bytes
            Vec<(PathBuf, u64)>, // include_hashes
            u64,                 // ast_hash
            bool,                // was_changed
        )> = entries
            .par_iter()
            .map(|(path, design)| {
                // F10: path inline (buffer transpile `.mv`) tidak direkam ke node_cache.
                if self.config.inline_sources.contains_key(path) {
                    return (
                        None,
                        0,
                        0,
                        Vec::new(),
                        node_cache::FileStatus::Unchanged,
                        None,
                        None,
                        Vec::new(),
                        0,
                        false,
                    );
                }
                let is_restored = self.cache_restored_paths.contains(path);
                let (content_hash, combined, design_bytes, ast_hash) = if is_restored {
                    let h = self
                        .node_cache
                        .as_ref()
                        .and_then(|d| d.get_file_meta(path))
                        .map(|m| m.content_hash)
                        .unwrap_or(0);
                    (h, None, None, 0)
                } else {
                    let content_hash = std::fs::read(path)
                        .map(|b| compute_checksum(&b))
                        .unwrap_or(0);
                    let combined = self.prev_combined_sources.get(path).cloned();
                    let design_bytes = node_cache::serialize_design(design).ok();
                    let ast_hash = design_bytes
                        .as_ref()
                        .map(|b| compute_checksum(b))
                        .unwrap_or(0);
                    (content_hash, combined, design_bytes, ast_hash)
                };
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                let deps = file_deps.get(path).cloned().unwrap_or_default();
                let include_hashes: Vec<(PathBuf, u64)> = if is_restored {
                    self.node_cache
                        .as_ref()
                        .and_then(|d| d.get_file_meta(path))
                        .map(|m| m.include_hashes.clone())
                        .unwrap_or_default()
                } else {
                    self.cache_include_deps
                        .get(path)
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|inc| {
                            let h = inc_hashes.get(&inc).copied().unwrap_or(0);
                            (inc, h)
                        })
                        .collect()
                };
                let prev_hash = self
                    .node_cache
                    .as_ref()
                    .and_then(|d| d.get_file_meta(path))
                    .map(|m| m.content_hash);
                let was_changed = prev_hash != Some(content_hash);
                let status = if is_restored {
                    node_cache::FileStatus::Unchanged
                } else {
                    node_cache::FileStatus::Recompiled
                };
                (
                    Some(path.clone()),
                    content_hash,
                    size,
                    deps,
                    status,
                    combined,
                    design_bytes,
                    include_hashes,
                    ast_hash,
                    was_changed,
                )
            })
            .collect();

        for g in gathered {
            if let Some(p) = g.0 {
                hash_by_path.insert(p.clone(), g.1);
                ast_hash_cache.insert(p.clone(), g.8);
                if g.9 {
                    built_changed += 1;
                }
                items.push((p, g.1, g.2, g.3, g.4, g.5, g.6, g.7));
            }
        }
        let full_write = built_changed > 0;

        // ── Fase 2: turunan (symbols / verify / type signatures) hanya
        // dibangun bila ada perubahan — warm run (0 perubahan) melewatinya
        // sehingga save menjadi near-no-op dan verify lama tidak di-downgrade. ──
        let mut symbols: Vec<(String, String, PathBuf)> = Vec::new();
        let mut verify_results: Vec<node_cache::VerifyResult> = Vec::new();
        let mut type_entries: Vec<(String, u64)> = Vec::new();
        let mut symbol_defs: Vec<(String, PathBuf)> = Vec::new();
        let mut symbol_uses: Vec<(PathBuf, String)> = Vec::new();
        if full_write {
            for (path, design) in &self.prev_designs {
                // F10: konsisten dengan loop `items` di atas — path inline
                // (buffer transpile `.mv`) tidak ikut turunan (symbols /
                // verify / type_entries) agar tidak merekam entry hash 0.
                if self.config.inline_sources.contains_key(path) {
                    continue;
                }
                for m in &design.modules {
                    symbols.push((m.name.to_string(), "module".to_string(), path.clone()));
                }
                for p in &design.packages {
                    symbols.push((p.name.to_string(), "package".to_string(), path.clone()));
                }
                for c in &design.classes {
                    symbols.push((c.name.to_string(), "class".to_string(), path.clone()));
                }
                let content_hash = hash_by_path.get(path).copied().unwrap_or(0);
                // Multi-level hash (Kritik 1 db.md): AST hash untuk reuse saat
                // content hash berubah tapi AST identik (mis. komentar).
                let is_restored = self.cache_restored_paths.contains(path);
                let ast_hash = if is_restored {
                    self.node_cache
                        .as_ref()
                        .and_then(|d| d.get_verify(content_hash))
                        .map(|v| v.ast_hash)
                        .unwrap_or(0)
                } else {
                    // Hash dihitung dari bytes fase 1 (serialize_design 1x),
                    // bukan serialize ulang.
                    ast_hash_cache.get(path).copied().unwrap_or(0)
                };
                let mut v = node_cache::VerifyResult::fresh(content_hash);
                v.ast_hash = ast_hash;
                v.parse_ok = true;
                v.parse_ms = self
                    .timing
                    .preprocess_us
                    .saturating_add(self.timing.lex_us)
                    .saturating_add(self.timing.parse_us);
                // Kritik 9: hasil verifikasi dipisah per kategori.
                v.set_check(
                    node_cache::VerifyCheckKind::Parse,
                    node_cache::CheckResult::pass(ast_hash),
                );
                v.set_check(
                    node_cache::VerifyCheckKind::Elaborate,
                    node_cache::CheckResult::fresh(),
                );
                verify_results.push(v);

                // types.mdb: signature module (deteksi perubahan struktural)
                // sekaligus semantic hash (Kritik 1 — reuse bila signature
                // tipe/port/param tidak berubah).
                let mut semantic = 0u64;
                for m in &design.modules {
                    let mut sig = 0u64;
                    sig = sig
                        .wrapping_mul(31)
                        .wrapping_add(compute_checksum(m.name.as_str().as_bytes()));
                    for p in &m.ports {
                        sig = sig
                            .wrapping_mul(31)
                            .wrapping_add(compute_checksum(p.name.as_str().as_bytes()));
                    }
                    for pr in &m.params {
                        sig = sig
                            .wrapping_mul(31)
                            .wrapping_add(compute_checksum(pr.name.as_str().as_bytes()));
                    }
                    semantic = semantic.wrapping_mul(31).wrapping_add(sig);
                    type_entries.push((m.name.to_string(), sig));
                }
                if let Some(v) = verify_results.last_mut() {
                    v.semantic_hash = semantic;
                }
            }
            // Kritik 2 db.md: dependency level simbol. Definisikan simbol yang
            // ada di file ini + catat simbol yang dipakai (instance & import
            // item). Wildcard import ("*") dilewati — dependensinya sudah
            // ditangkap oleh edge file-level. Dikumpulkan di sini, diterapkan
            // ke db di Fase 3.
            let sym_to_file: HashMap<Symbol, PathBuf> = self
                .module_index
                .iter()
                .map(|(name, _kind, meta)| (name, meta.file.clone()))
                .collect();
            for (name, kind, meta) in self.module_index.iter() {
                if kind != EntryKind::Module {
                    continue;
                }
                symbol_defs.push((name.as_str().to_string(), meta.file.clone()));
                for inst in &meta.instances {
                    symbol_uses.push((meta.file.clone(), inst.as_str().to_string()));
                }
                for (_pkg, item) in &meta.imports {
                    if item.as_str() == "*" {
                        continue;
                    }
                    symbol_uses.push((meta.file.clone(), item.as_str().to_string()));
                    if let Some(def_file) = sym_to_file.get(item) {
                        symbol_defs.push((item.as_str().to_string(), def_file.clone()));
                    }
                }
            }
        }

        // Artefak pipeline per kategori (elaborate/generate/optimize/
        // expression) kini ditulis langsung oleh tool lewat
        // `node_cache::CacheLayer`; compiler tidak lagi menduplikasinya.

        // ── Fase 3: terapkan ke db + simpan (hanya store yang dirty). ──
        let db = self.node_cache.as_mut().expect("checked above");
        if std::env::var("MIVON_DEBUG_NODE_CACHE").is_ok() {
            eprintln!("[node_cache-DBG] gather loop = {:?}", t_gather.elapsed());
        }
        // node_cache adalah cache per-project: file aktif sesi ini (untuk prune
        // file lintas-project yang menempel di root yang sama).
        let active: Vec<PathBuf> = items
            .iter()
            .map(|(p, _, _, _, _, _, _, _)| p.clone())
            .collect();
        let t_apply = std::time::Instant::now();
        for (path, content_hash, size, deps, status, combined, design_bytes, include_hashes) in
            items
        {
            db.record_file(
                path.clone(),
                content_hash,
                deps,
                status,
                flags,
                size,
                include_hashes,
            );
            if let Some(bytes) = design_bytes {
                db.cache_ast(path.clone(), content_hash, bytes);
            }
            if let Some(combined) = combined {
                // Direktif `timescale dibaca dari AST module saat simulasi;
                // entry preprocess cukup menyimpan combined source.
                let timescale = None;
                db.cache_preprocessed(
                    path.clone(),
                    PreprocEntry {
                        content_hash,
                        combined,
                        timescale,
                        // Segmen presisi multi-timescale tetap kosong di jalur
                        // ini (butuh koordinat global); timescale tunggal di
                        // atas mencakup kasus umum 1 timescale per file.
                        timescale_segments: Vec::new(),
                    },
                );
            }
            // BUG #2: rekam diagnostik parse per file ke `diag.mdb` —
            // disamping fungsinya IDE/LSP (file → daftar diagnostic tanpa
            // compile ulang), entry ini menjadi penanda di attach_cache agar
            // file ber-diagnostik tidak di-restore (error selalu terlapor di
            // run hangat). File yang di-restore TIDAK disentuh: tidak diparse
            // ulang → diagnostiknya tidak berubah. Tulis hanya bila berubah
            // agar run hangat tidak menandai db dirty tanpa alasan.
            if !self.cache_restored_paths.contains(&path) {
                let new_entries: Vec<node_cache::DiagEntry> = self
                    .file_parse_diags
                    .get(&path)
                    .map(|ds| ds.iter().map(diag_to_entry).collect())
                    .unwrap_or_default();
                let unchanged = db.get_diags(&path).is_some_and(|old| {
                    old.content_hash == content_hash && old.entries == new_entries
                });
                if !unchanged {
                    if new_entries.is_empty() {
                        db.diags.remove(&path);
                        db.dirty_diag = true;
                    } else {
                        db.set_diags(node_cache::FileDiags {
                            path: path.clone(),
                            entries: new_entries,
                            content_hash,
                        });
                    }
                }
            }
        }
        if full_write {
            for (name, kind, path) in symbols {
                db.add_symbol(name, kind, path);
            }
            for (name, sig) in type_entries {
                db.set_module_type(name, sig);
            }
            for v in verify_results {
                db.set_verify(v);
            }
            for (file, deps) in &file_deps {
                db.set_file_deps(file.clone(), deps.clone());
            }
            // Kritik 2: dependency level simbol.
            for (name, file) in symbol_defs {
                db.set_symbol_def(name, file);
            }
            for (file, name) in symbol_uses {
                db.add_symbol_use(file, name);
            }
        }

        // node_cache adalah cache per-project: buang file yang bukan bagian dari
        // sources sesi ini (akumulasi run lain di root yang sama = sampah).
        let pruned = db.prune_stale(&active);
        if std::env::var("MIVON_DEBUG_NODE_CACHE").is_ok() {
            eprintln!("[node_cache-DBG] prune_stale removed {} file(s)", pruned);
        }
        if std::env::var("MIVON_DEBUG_NODE_CACHE").is_ok() {
            eprintln!("[node_cache-DBG] apply loop = {:?}", t_apply.elapsed());
        }

        let cum_changed = db.changed;
        let t_save = std::time::Instant::now();
        let mut stats = db.save().map_err(|e| e.to_string())?;
        if std::env::var("MIVON_DEBUG_NODE_CACHE").is_ok() {
            eprintln!("[node_cache-DBG] db.save() = {:?}", t_save.elapsed());
        }
        stats.changed_files = built_changed;
        // Auto-snapshot build (seperti commit git) saat ada perubahan nyata.
        if built_changed > 0 && cum_changed > db.last_snapshotted_changed {
            db.last_snapshotted_changed = cum_changed;
            if let Ok(id) = db.snapshot(format!("build: {} file(s) recompiled", built_changed)) {
                stats.snapshot_id = id;
            }
        }

        // Kritik 14 db.md: rekam profil build ke stats.mdb (save kedua ringan,
        // hanya menulis stats.mdb).
        let t_stats = std::time::Instant::now();
        let mut prof = db.stats_db.next_profile();
        prof.total_ms = self.timing.total_us;
        prof.preprocess_ms = self.timing.preprocess_us;
        prof.lex_ms = self.timing.lex_us;
        prof.parse_ms = self.timing.parse_us;
        prof.elaborate_ms = self.timing.elab_us;
        prof.save_ms = t_save.elapsed().as_millis() as u64;
        prof.files = db.files.len();
        prof.changed_files = built_changed;
        prof.dirty_nodes = built_changed;
        prof.restored_designs = self.cache_restored;
        prof.cache_hits = self.cache_restored;
        prof.cache_misses = db.files.len().saturating_sub(self.cache_restored);
        prof.peak_mem_kb = node_cache::peak_rss_kb();
        prof.snapshot_id = stats.snapshot_id;
        // Fase 2: cermin cache/profile "last" ditulis di dalam set_stats
        // (satu jalur via mirror) — tidak ada tulis manual ganda lagi.
        // db.save() di bawah ikut menyimpan cache_layer yang dirty.
        db.set_stats(prof);
        let _ = db.save().map_err(|e| e.to_string())?;
        if std::env::var("MIVON_DEBUG_NODE_CACHE").is_ok() {
            eprintln!("[node_cache-DBG] stats save = {:?}", t_stats.elapsed());
        }

        self.cache_restored = 0;

        // Populate precompiled database (VCS AN.DB / Questa _info analog).
        // Artefak per module disimpan agar tool downstream baca tanpa compile ulang.
        self.populate_precompiled();

        Ok(Some(stats))
    }

    /// Tandai seluruh file sebagai ter-elaborasi (verify cache: elab_ok=true)
    /// dan simpan verify.mdb SAJA (ringan, tanpa tulis ulang metadata/ast).
    pub fn cache_mark_elaborated(&mut self) {
        if let Some(db) = self.node_cache.as_mut() {
            db.mark_elaborated();
        }
    }

    /// Isi kategori cache elaborate/ + generate/ dari IR hasil elaborasi
    /// (db.md "5. elaborate/", "16. generate/"). Dipanggil SETELAH elaborasi
    /// sukses — save_cache (sebelum elaborate) tidak punya IR, jadi kategori
    /// ini diisi di sini agar warm run berikutnya dapat membacanya tanpa
    /// menjalankan elaborator ulang. Best-effort: kegagalan tidak fatal.
    ///
    /// `expanded_design` adalah design SETELAH generate expansion (milik
    /// elaborator, `elab.design`) — dipakai fallback elaborate/ untuk module
    /// top yang IR-nya di-flatten. Boleh `None` (fallback memakai
    /// `prev_designs` yang pre-expansion).
    pub fn save_elaborate_cache(
        &mut self,
        ir: &mivon_ir::IrDesign,
        _expanded_design: Option<&mivon_ast::types::Design>,
        _opt_snapshot: Option<mivon_elaboration::util::OptimizeSnapshot>,
        context: &str,
    ) {
        let Some(db) = self.node_cache.as_mut() else {
            return;
        };
        // Simpan IrDesign LENGKAP (bincode) di key `ir:<top>` — dipakai warm
        // run untuk melewati elaborator sepenuhnya (db.md "5. elaborate/"):
        // 1000 instance generate tidak perlu dielaborasi ulang. Dipanggil
        // SEBELUM populate (store juga memakai cache_layer, hindari double
        // borrow). Sidik input dihitung dulu (immutable) lalu store (mutabel).
        let inputs_hash = db.elaboration_inputs_hash(ir.top.name.as_str());
        db.store_elaborate_ir(ir, inputs_hash, context);
        // Update precompiled modules dengan IR bytes (tool downstream bisa
        // skip elaborasi bila IR tersedia di precompiled). IR raksasa
        // (array memori 1e9 bit) TIDAK di-serialize: bytes ~1GB lalu di-clone
        // PER MODULE → 29GB live arena (heaptrack) & OOM mesin kecil.
        if let Some(pdb) = db.precompiled_db.as_mut() {
            let ir_bytes = if ir_est_bits_large(ir) {
                Vec::new()
            } else {
                bincode::serialize(ir).unwrap_or_default()
            };
            for module in pdb.modules.values_mut() {
                if !module.ir_bytes.is_empty() || module.error_count == 0 {
                    if ir_bytes.is_empty() {
                        // IR raksasa: tandai kosong (tool re-elaborate).
                        module.ir_bytes = Vec::new();
                        pdb.dirty = true;
                    } else {
                        module.ir_bytes = ir_bytes.clone();
                        module.checksum = module.compute_checksum();
                        pdb.dirty = true;
                    }
                }
            }
        }
        if let Err(e) = db.save() {
            eprintln!("[node_cache] elaborate IR save warning: {}", e);
        }
    }

    /// Jumlah AST yang di-restore dari node_cache pada sesi ini.
    pub fn cache_restored_count(&self) -> usize {
        self.cache_restored
    }

    /// Jumlah file yang di-restore dari node_cache — SAMA dengan
    /// `cache_restored_count()` TAPI tidak di-reset oleh `save_cache()` (set
    /// `cache_restored` di-nol-kan di akhir save, set path tetap). Dipakai
    /// memutuskan reuse IR cache SETELAH save parse (lihat run_fast).
    pub fn cache_restored_paths_count(&self) -> usize {
        self.cache_restored_paths.len()
    }

    /// Gerbang reuse IR cache (Fase 6): SELURUH path restorable (sources +
    /// libfiles − inline) ter-restore, dan himpunan tak-kosong. Menggantikan
    /// perbandingan `== sources.len()` yang buta libfile (miss bila libfile
    /// ada; STALE bila libfile berubah).
    pub fn cache_restore_complete(&self) -> bool {
        self.cache_restore_expected > 0
            && self.cache_restored_paths.len() == self.cache_restore_expected
    }

    /// Coba restore `IrDesign` hasil elaborasi dari cache pipeline (db.md
    /// "5. elaborate/"). Dipanggil pada warm run (seluruh file tidak berubah
    /// — node_cache restore penuh) agar elaborator bisa di-skip sepenuhnya.
    /// `expected_inputs_hash` = sidik input kini (lihat
    /// `ProjectCache::elaboration_inputs_hash`); beda → `None` (Fase 6: anti
    /// stale IR). `expected_context` = mode elaborasi (`StrictSimulation` vs
    /// `AnalysisRecovery` — IR hasil recovery tak boleh dipakai sim strict).
    /// `None` juga bila tidak ada entry / corrupt / top berbeda
    /// (pemanggil fallback ke elaborasi penuh).
    pub fn restore_elaborate_ir(
        &mut self,
        top: &str,
        expected_inputs_hash: u64,
        expected_context: &str,
    ) -> Option<mivon_ir::IrDesign> {
        self.node_cache
            .as_mut()?
            .restore_elaborate_ir(top, expected_inputs_hash, expected_context)
    }

    /// Sidik input elaborasi kini (Fase 6) — `None` bila tanpa node_cache.
    /// Dipakai gerbang restore IR di run_fast/run.
    pub fn cache_elaboration_inputs_hash(&self, top: &str) -> Option<u64> {
        self.node_cache
            .as_ref()
            .map(|db| db.elaboration_inputs_hash(top))
    }
    /// Isi precompiled database dari hasil compile sesi ini (per module).
    /// Dipanggil setelah parsing/compile berhasil. Menyimpan artefak per module
    /// (AST, type signature, port info, dependensi) agar tool downstream
    /// (`mlint`, `melab`, `msim`) bisa baca tanpa compile ulang.
    /// Best-effort: kegagalan tidak fatal.
    pub fn populate_precompiled(&mut self) {
        let Some(db) = self.node_cache.as_mut() else {
            return;
        };
        let Some(pdb) = db.precompiled_db.as_mut() else {
            return;
        };

        // Legacy path: prev_designs kosong (source digabung, bukan per-file).
        if self.prev_designs.is_empty() {
            return;
        }

        // Kumpulkan IR bytes bila tersedia (untuk simpan di precompiled).
        let ir_bytes: Vec<u8> = self
            .cached_ir_design
            .as_ref()
            .and_then(|ir| bincode::serialize(ir).ok())
            .unwrap_or_default();

        for (path, design) in &self.prev_designs {
            let content_hash = std::fs::read(path)
                .map(|b| crate::cache::compute_checksum(&b))
                .unwrap_or(0);

            // AST bytes (disimpan untuk full restore tool downstream).
            let ast_bytes = bincode::serialize(design).unwrap_or_default();
            let ast_hash = crate::cache::compute_checksum(&ast_bytes);

            for m in &design.modules {
                let name = m.name.to_string();

                // Skip bila fingerprint tidak berubah.
                if pdb.has_valid(&name, content_hash) {
                    continue;
                }

                // Type signature.
                let mut sig = 0u64;
                sig = sig
                    .wrapping_mul(31)
                    .wrapping_add(crate::cache::compute_checksum(name.as_bytes()));
                for p in &m.ports {
                    sig = sig
                        .wrapping_mul(31)
                        .wrapping_add(crate::cache::compute_checksum(p.name.as_str().as_bytes()));
                }
                for pr in &m.params {
                    sig = sig
                        .wrapping_mul(31)
                        .wrapping_add(crate::cache::compute_checksum(pr.name.as_str().as_bytes()));
                }

                // Port info.
                use mivon_ast::types::PortDirection;
                let ports: Vec<crate::node_cache::precompiled::PortInfo> = m
                    .ports
                    .iter()
                    .map(|p| {
                        let dir = match p.direction {
                            PortDirection::Input => "input",
                            PortDirection::Output => "output",
                            PortDirection::Inout => "inout",
                            PortDirection::Ref => "ref",
                        };
                        crate::node_cache::precompiled::PortInfo {
                            name: p.name.to_string(),
                            dir: dir.to_string(),
                            width: p.range.as_ref().map(|r| r.width()).unwrap_or(1),
                            is_signed: false,
                        }
                    })
                    .collect();

                // Dependensi: module lain yang diinstansiasi / di-import.
                let depends_on: Vec<String> = m
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        mivon_ast::types::ModuleItem::Instance(inst) => {
                            Some(inst.module_name.to_string())
                        }
                        mivon_ast::types::ModuleItem::Import { package, .. } => {
                            Some(package.to_string())
                        }
                        _ => None,
                    })
                    .collect();

                // Process count.
                let process_count = m
                    .items
                    .iter()
                    .filter(|item| {
                        matches!(
                            item,
                            mivon_ast::types::ModuleItem::Always(_)
                                | mivon_ast::types::ModuleItem::Initial(_)
                                | mivon_ast::types::ModuleItem::Final(_)
                        )
                    })
                    .count();

                // Error/warning dari design (bila ada parse error count).
                let error_count = 0; // TODO: dari session.parse_errors
                let warn_count = 0;

                let mut module = crate::node_cache::precompiled::PrecompiledModule {
                    name: name.clone(),
                    content_hash,
                    ast_hash,
                    type_signature: sig,
                    source_file: path.clone(),
                    analyzed_at_ns: crate::node_cache::verify::now_ns(),
                    library: "work".to_string(),
                    ports,
                    depends_on,
                    depended_by: vec![],
                    token_count: 0,
                    process_count,
                    signal_count: 0,
                    error_count,
                    warn_count,
                    ast_bytes: ast_bytes.clone(),
                    ir_bytes: ir_bytes.clone(),
                    checksum: 0,
                };
                module.checksum = module.compute_checksum();
                pdb.put(module);
            }
        }
        let _ = pdb.save();
    }

    /// Coba restore module dari precompiled database. Bila fingerprint
    /// (content_hash) cocok, AST dan IR bisa di-skip. Mengembalikan
    /// (ast_design, ir_design) bila ada, None bila tidak ada/corrupt.
    pub fn restore_precompiled(
        &self,
        path: &std::path::Path,
    ) -> Option<(Option<mivon_ast::Design>, Option<mivon_ir::IrDesign>)> {
        let db = self.node_cache.as_ref()?;
        let pdb = db.precompiled_db.as_ref()?;

        // Hitung content hash file saat ini.
        let content_hash = std::fs::read(path)
            .map(|b| crate::cache::compute_checksum(&b))
            .ok()?;

        // Cari module yang source_file-nya path ini.
        let module = pdb.modules.values().find(|m| m.source_file == path)?;

        // Verifikasi fingerprint.
        if module.content_hash != content_hash || !module.verify_checksum() {
            return None;
        }

        // Deserialize AST bila ada.
        let ast = if !module.ast_bytes.is_empty() {
            bincode::deserialize(&module.ast_bytes).ok()
        } else {
            None
        };

        // Deserialize IR bila ada.
        let ir = if !module.ir_bytes.is_empty() {
            bincode::deserialize(&module.ir_bytes).ok()
        } else {
            None
        };

        Some((ast, ir))
    }

    /// Dependency graph file-level dari module index: file A bergantung pada
    /// file B bila module di A menginstansiasi / mengimpor module di B.
    pub fn compute_file_deps(&self) -> HashMap<PathBuf, Vec<PathBuf>> {
        let mut mod_to_file: HashMap<Symbol, PathBuf> = HashMap::new();
        for (name, kind, meta) in self.module_index.iter() {
            if kind == EntryKind::Module {
                mod_to_file.insert(name, meta.file.clone());
            }
        }
        let mut deps: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        for (_name, kind, meta) in self.module_index.iter() {
            if kind != EntryKind::Module {
                continue;
            }
            let mut list: Vec<PathBuf> = Vec::new();
            for inst in &meta.instances {
                if let Some(f) = mod_to_file.get(inst) {
                    if *f != meta.file && !list.contains(f) {
                        list.push(f.clone());
                    }
                }
            }
            for (pkg, _item) in &meta.imports {
                if let Some(f) = mod_to_file.get(pkg) {
                    if *f != meta.file && !list.contains(f) {
                        list.push(f.clone());
                    }
                }
            }
            if !list.is_empty() {
                deps.entry(meta.file.clone()).or_default().extend(list);
            }
        }
        deps
    }

    /// Daftar file yang terdampak bila `changed` berubah (via graph.mdb).
    pub fn cache_affected(&mut self, changed: &[PathBuf]) -> Vec<PathBuf> {
        self.node_cache
            .as_mut()
            .map(|db| db.affected(changed))
            .unwrap_or_default()
    }

    pub fn cache_summary(&self) -> Option<String> {
        self.node_cache.as_ref().map(|db| db.summary())
    }

}
