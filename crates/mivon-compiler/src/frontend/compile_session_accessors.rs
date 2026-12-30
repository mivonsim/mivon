use super::*;

impl CompileSession {
    pub fn create_preprocessor(&self) -> Preprocessor {
        let mut pp = Preprocessor::new();
        for dir in &self.config.incdirs {
            if let Some(s) = dir.to_str() {
                pp.add_search_path(s);
            }
        }
        // Fast-pipeline terpisah dari legacy: legacy men-scan ancestor dirs dan
        // memasang semua parent dir file SV sebagai include search path
        // (collect_sv_dirs di main.rs). run_fast TIDAK melakukannya → include
        // lintas direktori (`dv_macros.svh` di dv_utils/, dsb.) gagal resolve →
        // definisi macro hilang → parse error sisa pada file DV. Samakan
        // perilakunya: selalu tambahkan parent dir setiap source sebagai search
        // path (murah, linear; filelist openTitan = 592 dir unik).
        let mut seen_dirs: HashSet<&std::path::Path> = HashSet::new();
        for src in &self.config.sources {
            if let Some(parent) = src.parent() {
                if seen_dirs.insert(parent) {
                    if let Some(s) = parent.to_str() {
                        pp.add_search_path(s);
                    }
                }
            }
        }
        for (name, value) in &self.config.defines {
            pp.define(name, value);
        }
        // ── Internal UVM library connection (mivon + uvm-core) ──
        // Prioritas PALING RENDAH (setelah incdirs & parent source):
        // 1. `uvm-core/src` (Accellera IEEE 1800.2-2020) bila proyek
        //    mendownloadnya → `include "uvm_pkg.sv" / "uvm.sv" resolve ke
        //    library nyata (verified: uvm_pkg.sv parse 0 error).
        // 2. CWD/repo-root (file uvm_macros.svh kompatibilitas mivon dsb.) →
        //    `include "uvm_macros.svh" di DV resolve ke macro mivon yang
        //    aman di-parse (bukan library penuh yang `uvm_field_* paste
        //    belum di-support preprocessor).
        for cand in [
            std::path::PathBuf::from("."),
            std::path::PathBuf::from("uvm-core/src"),
            std::path::PathBuf::from("vendor/uvm-core/src"),
        ] {
            if cand.join("uvm_macros.svh").is_file() {
                if let Some(s) = cand.to_str() {
                    pp.add_search_path(s);
                }
            }
        }
        pp
    }

    pub fn print_timing(&self) {
        // Show µs for fast phases (< 1ms), ms for slow phases
        let fmt = |us: u64| -> String {
            if us < 1000 {
                format!("{}µs", us)
            } else {
                format!("{}.{:03}ms", us / 1000, us % 1000)
            }
        };
        eprintln!(
            "Compile timing: discovery={} pp={} lex={} parse={} index={} total={} | cached={} processed={}",
            fmt(self.timing.discovery_us),
            fmt(self.timing.preprocess_us),
            fmt(self.timing.lex_us),
            fmt(self.timing.parse_us),
            fmt(self.timing.index_us),
            fmt(self.timing.total_us),
            self.timing.cached_files,
            self.timing.processed_files,
        );
    }

    pub fn interned_top_module(&self) -> Option<Symbol> {
        self.config.top_module.as_ref().map(|s| Symbol::intern(s))
    }

    pub fn get_module_by_sym(
        &self,
        name: Symbol,
    ) -> Option<crate::frontend::module_index::ModuleMeta> {
        self.module_index
            .lookup(name, crate::frontend::module_index::EntryKind::Module)
    }

    pub fn get_module_by_name(
        &self,
        name: &str,
    ) -> Option<crate::frontend::module_index::ModuleMeta> {
        self.module_index.lookup(
            Symbol::intern(name),
            crate::frontend::module_index::EntryKind::Module,
        )
    }

    pub fn source_count(&self) -> usize {
        self.config.sources.len()
    }

    pub fn enable_profiling(&mut self) {
        self.profiler = Some(Profiler::new());
    }

    pub fn profile_report(&self) -> Option<crate::profiling::ProfileReport> {
        self.profiler.as_ref().map(|p| p.report())
    }

    pub fn set_remote_cache(
        &mut self,
        backend: Arc<dyn RemoteCacheBackend>,
        sync_mode: RemoteSyncMode,
    ) {
        self.cache.set_remote_backend(backend);
        self.cache.set_remote_sync_mode(sync_mode);
    }

    pub fn clear_cache(&mut self, clear_node_cache: bool) {
        self.cache.clear();
        // If remote is set, also clear remote
        if let Some(ref backend) = self.cache.remote {
            let _ = backend.clear();
        }
        // Clear node_cache persistent database if attached
        if clear_node_cache {
            if let Some(db) = self.node_cache.as_mut() {
                let _ = db.clear();
            }
        }
        self.cache_restored = 0;
        self.prev_checksums.clear();
        self.prev_designs.clear();
        self.prev_combined_sources.clear();
        self.cached_elab_modules.clear();
        self.cached_ir_design = None;
        self.merged_design = None;
        self.merged_source = None;
    }

    pub fn cache_stats(&self) -> crate::cache::CacheStats {
        self.cache.stats()
    }

    // ─────────────────────────── node_cache ───────────────────────────
    // Persistent incremental compilation database. Terpasang secara eksplisit
    // dari CLI (bukan default di new() — agar test tidak menulis database).

}
