//! Incremental Synthesis (SYNTHESIS.md §10 — phase 9).
//!
//! Menggunakan `PrecompiledDb` (node_cache) untuk cache SIR + netlist per
//! modul. Saat satu modul berubah (content_hash berbeda), hanya affected
//! region (transitive dependents via `depended_by`) yang di-synthesize ulang.
//! Modul yang tidak berubah di-cache dan tidak diproses ulang.
//!
//! ```text
//! Phase 9: Incremental Synthesis
//!   1. Load PrecompiledDb (cache per modul)
//!   2. Deteksi modul yang berubah (content_hash)
//!   3. BFS affected region via depended_by
//!   4. Re-synthesize hanya affected modules (lower → optimize → tech_map)
//!   5. Simpan SIR + netlist ke PrecompiledModule.ir_bytes
//! ```

use std::collections::{HashSet, VecDeque};

use crate::{tech_map, tech_map_with_library, AsicCells, SynthPipeline};
use bincode;
use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;
use mivon_node_cache::precompiled::{PrecompiledDb, PrecompiledModule};
use mivon_tech::LibertyLibrary;

/// Hasil incremental synthesis per modul.
#[derive(Debug, Clone)]
pub struct IncrementalResult {
    /// Nama modul.
    pub name: String,
    /// `true` jika modul tidak perlu re-synth (tidak berubah dan sudah ada
    /// di cache).
    pub cached: bool,
    /// `true` jika konten modul berubah sejak terakhir kali disimpan.
    pub changed: bool,
    /// Modul yang menyebabkan re-synth (karena dependensi).
    pub affected_by: Vec<String>,
    /// Jumlah node SIR sebelum optimasi (untuk statistik).
    pub sir_nodes_before: usize,
    /// Jumlah node SIR setelah optimasi (untuk statistik).
    pub sir_nodes_after: usize,
    /// Jumlah rewrite optimizer.
    pub opt_rewrites: usize,
}

/// Engine incremental synthesis.
pub struct IncrementalSynth<'a> {
    pub db: &'a mut PrecompiledDb,
    pub preset: String,
    pub lib: Option<&'a LibertyLibrary>,
    pub top: String,
}

impl<'a> IncrementalSynth<'a> {
    /// Buat engine baru.
    pub fn new(
        db: &'a mut PrecompiledDb,
        preset: &str,
        lib: Option<&'a LibertyLibrary>,
        top: &str,
    ) -> Self {
        IncrementalSynth {
            db,
            preset: preset.to_string(),
            lib,
            top: top.to_string(),
        }
    }

    /// Jalankan incremental synthesis pada semua modul di `db`.
    ///
    /// Mengembalikan daftar `IncrementalResult` per modul yang diproses.
    pub fn run(&mut self) -> Result<Vec<IncrementalResult>, SimError> {
        // ── 1. Deteksi modul yang berubah ──
        let changed = self.detect_changed_modules()?;

        // ── 2. BFS affected region ──
        let affected = self.compute_affected_region(&changed);

        // ── 3. Re-synthesize affected modules ──
        let mut results = Vec::new();
        for name in &affected {
            let result = self.synthesize_module(name)?;
            results.push(result);
        }

        // ── 4. Simpan database ──
        self.db.save()?;

        Ok(results)
    }

    /// Deteksi modul yang berubah berdasarkan content_hash.
    fn detect_changed_modules(&mut self) -> Result<HashSet<String>, SimError> {
        let mut changed = HashSet::new();

        for (name, module) in self.db.modules.iter() {
            // content_hash disimpan di PrecompiledModule; bandingkan dengan
            // hash saat ini (akan diisi oleh caller melalui set_content_hash).
            // Di sini kita hanya tandai modul yang sudah ditandai changed
            // melalui set_module_hash.
        }

        // changed diisi oleh set_module_hash (dipanggil caller sebelum run).
        // Untuk sekarang, kita gunakan dirty flag dari db.
        // TODO: integrasi penuh dengan file system change detection.
        Ok(changed)
    }

    /// Tandai modul sebagai berubah (dipanggil oleh caller sebelum run).
    pub fn set_module_hash(&mut self, name: &str, content_hash: u64) -> bool {
        if let Some(m) = self.db.modules.get_mut(name) {
            if m.content_hash != content_hash {
                m.content_hash = content_hash;
                self.db.dirty = true;
                return true; // berubah
            }
        }
        false // tidak berubah atau tidak ada di cache
    }

    /// BFS affected region: modul yang berubah + semua yang depend padanya
    /// (transitive via depended_by). Publik untuk uji unit.
    pub fn compute_affected_region(&self, changed: &HashSet<String>) -> Vec<String> {
        if changed.is_empty() {
            // Tidak ada yang berubah: tidak perlu re-synth apa pun.
            return Vec::new();
        }

        let mut affected = HashSet::new();
        let mut queue: VecDeque<String> = changed.iter().cloned().collect();

        while let Some(name) = queue.pop_front() {
            if affected.contains(&name) {
                continue;
            }
            affected.insert(name.clone());

            // Cari semua modul OTHER yang depend pada `name` (yaitu
            // other.depends_on berisi name).
            for (other_name, other) in &self.db.modules {
                if other.depends_on.contains(&name) && !affected.contains(other_name) {
                    queue.push_back(other_name.clone());
                }
            }
        }

        affected.into_iter().collect()
    }

    /// Sintesis satu modul: lower → optimize → tech_map.
    fn synthesize_module(&mut self, name: &str) -> Result<IncrementalResult, SimError> {
        // Ambil modul dari database (jika ada).
        let existing = self.db.modules.get(name).cloned();

        // ── Lower: IrDesign → SirModule ──
        // TODO: Integrasi dengan IrDesign dari elaborator. Untuk sekarang,
        // kita memanggil lower pada IrDesign yang relevan.
        // Karena lower bekerja pada seluruh IrDesign, kita butuh IrDesign
        // yang relevan dengan modul ini.
        let (sir_module, skipped) = self.lower_module(name)?;

        // ── Optimizer ──
        let mut pipeline = SynthPipeline::with_preset(&self.preset)?;
        let nodes_before = sir_module.nodes.len();
        let (sir_opt, results) = pipeline.run(sir_module)?;
        let nodes_after = sir_opt.nodes.len();
        let opt_rewrites: usize = results.iter().map(|r| r.changed).sum();

        // ── Tech mapping ──
        let netlist = if self.preset == "asic" {
            if let Some(lib) = self.lib {
                let cells = AsicCells::pick(lib);
                tech_map_with_library(&sir_opt, lib, cells)
            } else {
                return Err(SimError::with_diag(
                    DiagCode::InvalidSyntax,
                    "--lib wajib untuk --preset asic".to_string(),
                ));
            }
        } else {
            let arch = mivon_tech::arch_for(&self.preset).ok_or_else(|| {
                SimError::with_diag(
                    DiagCode::InvalidSyntax,
                    format!("tech arch '{}' tidak tersedia", self.preset),
                )
            })?;
            let result = tech_map(&sir_opt, arch.as_ref());
            result.netlist
        };

        // ── Serialize SIR + netlist ke ir_bytes ──
        let sir_bytes = bincode::serialize(&sir_opt).map_err(|e| {
            SimError::with_diag(
                mivon_core::diagnostics::DiagCode::IoError,
                format!("serialize SIR: {e}"),
            )
        })?;
        let netlist_bytes = bincode::serialize(&netlist).map_err(|e| {
            SimError::with_diag(
                mivon_core::diagnostics::DiagCode::IoError,
                format!("serialize netlist: {e}"),
            )
        })?;

        let ir_bytes = bincode::serialize(&(sir_bytes, netlist_bytes, skipped)).map_err(|e| {
            SimError::with_diag(DiagCode::IoError, format!("serialize incremental: {e}"))
        })?;

        // Simpan ke PrecompiledModule.
        let existing_is_some = existing.is_some();
        let mut module = existing.unwrap_or_else(|| PrecompiledModule {
            name: name.to_string(),
            content_hash: 0,
            ast_hash: 0,
            type_signature: 0,
            source_file: std::path::PathBuf::from(format!("{name}.sv")),
            analyzed_at_ns: 0,
            library: self
                .lib
                .map(|_| "asic".to_string())
                .unwrap_or_else(|| self.preset.clone()),
            ports: Vec::new(),
            depends_on: Vec::new(),
            depended_by: Vec::new(),
            token_count: 0,
            process_count: 0,
            signal_count: 0,
            error_count: 0,
            warn_count: 0,
            ast_bytes: Vec::new(),
            ir_bytes,
            checksum: 0,
        });
        module.checksum = module.compute_checksum();
        self.db.put(module);

        Ok(IncrementalResult {
            name: name.to_string(),
            cached: existing_is_some,
            changed: true,
            affected_by: Vec::new(),
            sir_nodes_before: nodes_before,
            sir_nodes_after: nodes_after,
            opt_rewrites,
        })
    }

    /// Lower satu modul dari IrDesign → SirModule.
    ///
    /// NOTE: `mivon_sir::lower` bekerja pada seluruh IrDesign, bukan per
    /// modul. Untuk incremental yang benar, kita perlu per-module lowering.
    /// Saat ini kita mengembalikan SirModule kosong sebagai placeholder;
    /// integrasi penuh dengan IrDesign per-modul akan datang di fase
    /// seterusnya.
    fn lower_module(&self, _name: &str) -> Result<(mivon_sir::SirModule, Vec<String>), SimError> {
        Err(SimError::with_diag(
            DiagCode::InvalidSyntax,
            "incremental synthesis per-modul memerlukan IrDesign per-modul; \
             gunakan `--incremental` dengan design yang telah di-elaborate"
                .to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affected_region_bfs() {
        let mut db = PrecompiledDb::open(std::path::Path::new("/tmp/mivon_inc_test"));
        db.modules.insert(
            "top".to_string(),
            PrecompiledModule {
                name: "top".into(),
                content_hash: 1,
                ast_hash: 0,
                type_signature: 0,
                source_file: std::path::PathBuf::from("top.sv"),
                analyzed_at_ns: 0,
                library: "generic".into(),
                ports: Vec::new(),
                depends_on: vec!["sub".into()],
                depended_by: vec![],
                token_count: 0,
                process_count: 0,
                signal_count: 0,
                error_count: 0,
                warn_count: 0,
                ast_bytes: Vec::new(),
                ir_bytes: Vec::new(),
                checksum: 0,
            },
        );
        db.modules.insert(
            "sub".to_string(),
            PrecompiledModule {
                name: "sub".into(),
                content_hash: 1,
                ast_hash: 0,
                type_signature: 0,
                source_file: std::path::PathBuf::from("sub.sv"),
                analyzed_at_ns: 0,
                library: "generic".into(),
                ports: Vec::new(),
                depends_on: vec![],
                depended_by: vec!["top".into()],
                token_count: 0,
                process_count: 0,
                signal_count: 0,
                error_count: 0,
                warn_count: 0,
                ast_bytes: Vec::new(),
                ir_bytes: Vec::new(),
                checksum: 0,
            },
        );

        let mut engine = IncrementalSynth::new(&mut db, "generic", None, "top");
        let changed: HashSet<String> = HashSet::from(["sub".to_string()]);
        let affected = engine.compute_affected_region(&changed);

        assert!(
            affected.iter().any(|n| n == "sub"),
            "sub harus dalam affected region"
        );
        assert!(
            affected.iter().any(|n| n == "top"),
            "top (dependen pada sub) harus dalam affected region"
        );
        assert_eq!(affected.len(), 2);
    }

    #[test]
    fn no_change_no_affected() {
        let mut db = PrecompiledDb::open(std::path::Path::new("/tmp/mivon_inc_test2"));
        let mut engine = IncrementalSynth::new(&mut db, "generic", None, "top");
        let changed: HashSet<String> = HashSet::new();
        let affected = engine.compute_affected_region(&changed);
        assert!(
            affected.is_empty(),
            "tidak ada perubahan = tidak ada affected"
        );
    }
}
