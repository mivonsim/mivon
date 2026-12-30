use super::*;

impl CompileSession {
    pub fn elaborate_lazy_module(
        &self,
        name: Symbol,
    ) -> Option<std::sync::Arc<crate::hir::HirModule>> {
        if !self.config.use_lazy_elab {
            return None;
        }

        // 1. Check cache first
        if let Some(module) = self.lazy_elab.elaborate(name) {
            return Some(module);
        }

        // 2. Cache miss — try fallback to merged_design for AST→HIR conversion
        if let Some(ref design) = self.merged_design {
            if let Some(ast_module) = design.modules.iter().find(|m| m.name == name) {
                let signals: Vec<crate::hir::HirSignal> = ast_module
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

                // Extract params
                let params: Vec<crate::hir::HirParam> = ast_module
                    .params
                    .iter()
                    .map(|p| crate::hir::HirParam {
                        name: p.name,
                        dtype: crate::hir::HirType::BitVec { width: 1 },
                        default: None,
                        is_local: false,
                    })
                    .collect();

                return Some(self.lazy_elab.elaborate_with_data(
                    name,
                    params,
                    signals,
                    vec![], // stmts expanded on-demand
                ));
            }
        }

        None
    }

    /// Number of lazily-elaborated modules.
    pub fn lazy_elaborated_count(&self) -> usize {
        self.lazy_elab.len()
    }

    /// Check if a module has been lazily elaborated.
    pub fn is_lazy_elaborated(&self, name: Symbol) -> bool {
        self.lazy_elab.is_elaborated(name)
    }

    /// Invalidate all lazily-elaborated modules (e.g., on recompile).
    pub fn invalidate_lazy_elab(&mut self) {
        self.lazy_elab.invalidate_all();
    }

    /// Compile AND elaborate in one call.
    ///
    /// Combines `compile()` + `Elaborator::elaborate()` into a single pipeline step.
    /// When `use_lazy_elab` is set, pre-populates the LazyElaborator and stores
    /// the merged Design for on-demand module lookup via `elaborate_lazy_module()`.
    ///
    /// Returns (compiled Design, elaborated IrDesign, module index length).
    pub fn compile_and_elaborate(
        &mut self,
        top_name: Option<&str>,
    ) -> Result<(Design, mivon_ir::IrDesign, usize), SimError> {
        let (design, module_index) = self.compile()?;
        let index_len = module_index.len();

        // Ukur waktu elaborasi secara terpisah (untuk panel Pipeline GUI).
        let elab_start = Instant::now();

        // Create elaborator with source info for rich diagnostics
        let (source_lines, source_file) = self.source_info().unwrap_or_default();
        let mut elaborator = if source_lines.is_empty() {
            mivon_elaboration::Elaborator::new(design.clone())
        } else {
            mivon_elaboration::Elaborator::with_source(design.clone(), source_lines, source_file)
        };

        // Prime with session-level cache from previous compile
        if !self.cached_elab_modules.is_empty() {
            elaborator.set_cache(std::mem::take(&mut self.cached_elab_modules));
        }

        let ir_design = match elaborator.elaborate(top_name, ElaborateMode::StrictSimulation) {
            Ok(ir) => ir,
            Err(e) => {
                // Simpan diagnostik + cache walau elaborasi gagal — tanpa ini
                // akar masalah (mis. instance tak ter-resolve) hilang dan tool
                // hanya menampilkan E3005 generik.
                self.elab_diagnostics = elaborator.flush_diagnostics();
                self.cached_elab_modules = elaborator.take_cache();
                return Err(e);
            }
        };
        self.timing.elab_us = elab_start.elapsed().as_micros() as u64;

        // Store module cache back for next incremental compile
        // Simpan diagnostik elaborasi (dulu terbuang — warning elab hilang
        // di jalur tool; lihat field elab_diagnostics).
        self.elab_diagnostics = elaborator.flush_diagnostics();
        self.cached_elab_modules = elaborator.take_cache();

        // Cache IR design for access after compile. IR dengan array memori
        // flatten raksasa (est bit sinyal besar) TIDAK di-cache — clone
        // penuh = 183MB+ duplikat heap (heaptrack: IrDesign/IrModule clone
        // peak elab); store_elaborate_ir juga skip utk kasus yang sama.
        if !ir_est_bits_large(&ir_design) {
            self.cached_ir_design = Some(ir_design.clone());
        }

        Ok((design, ir_design, index_len))
    }

    /// Compile AND elaborate with specified mode.
    ///
    /// Similar to `compile_and_elaborate` but allows specifying the elaboration mode
    /// (StrictSimulation for simulation, AnalysisRecovery for analysis tools).
    pub fn compile_and_elaborate_with_mode(
        &mut self,
        top_name: Option<&str>,
        mode: ElaborateMode,
    ) -> Result<(Design, mivon_ir::IrDesign, usize), SimError> {
        let (design, module_index) = self.compile()?;
        let index_len = module_index.len();

        // Ukur waktu elaborasi secara terpisah (untuk panel Pipeline GUI).
        let elab_start = Instant::now();

        // Create elaborator with source info for rich diagnostics
        let (source_lines, source_file) = self.source_info().unwrap_or_default();
        let mut elaborator = if source_lines.is_empty() {
            mivon_elaboration::Elaborator::new(design.clone())
        } else {
            mivon_elaboration::Elaborator::with_source(design.clone(), source_lines, source_file)
        };

        // Prime with session-level cache from previous compile
        if !self.cached_elab_modules.is_empty() {
            elaborator.set_cache(std::mem::take(&mut self.cached_elab_modules));
        }

        let ir_design = match elaborator.elaborate(top_name, mode) {
            Ok(ir) => ir,
            Err(e) => {
                // Sama seperti jalur Strict: jangan buang diagnostik saat gagal.
                self.elab_diagnostics = elaborator.flush_diagnostics();
                self.cached_elab_modules = elaborator.take_cache();
                return Err(e);
            }
        };
        self.timing.elab_us = elab_start.elapsed().as_micros() as u64;

        // Store module cache back for next incremental compile
        // Simpan diagnostik elaborasi (dulu terbuang — warning elab hilang
        // di jalur tool; lihat field elab_diagnostics).
        self.elab_diagnostics = elaborator.flush_diagnostics();
        self.cached_elab_modules = elaborator.take_cache();

        // Cache IR design for access after compile. IR dengan array memori
        // flatten raksasa (est bit sinyal besar) TIDAK di-cache — clone
        // penuh = 183MB+ duplikat heap (heaptrack: IrDesign/IrModule clone
        // peak elab); store_elaborate_ir juga skip utk kasus yang sama.
        if !ir_est_bits_large(&ir_design) {
            self.cached_ir_design = Some(ir_design.clone());
        }

        Ok((design, ir_design, index_len))
    }

    /// Compile-only mode with lazy elaboration.
    ///
    /// Compiles the design and pre-populates the LazyElaborator, but
    /// skips full IR elaboration. Useful for IDE features, analysis,
    /// and quick syntax/port checks.
    ///
    /// Returns (compiled Design, elaborated HIR count, module index length).
    pub fn compile_lazy_only(&mut self) -> Result<(Design, usize, usize), SimError> {
        if !self.config.use_lazy_elab {
            return Err(SimError::with_diag(
                DiagCode::NotImplemented,
                "lazy mode not enabled (use --lazy)",
            ));
        }

        let (design, module_index) = self.compile()?;
        let index_len = module_index.len();
        let hir_count = self.lazy_elaborated_count();

        Ok((design, hir_count, index_len))
    }

    /// Get cached IR design (if previously elaborated).
    pub fn get_cached_ir(&self) -> Option<&mivon_ir::IrDesign> {
        self.cached_ir_design.as_ref()
    }

    /// Ambil diagnostics elaborasi terakhir (sekali baca — diambil lalu
    /// dikosongkan). Render dgn `TerminalEmitter` di tool yang butuh
    /// (mcov dsb) — warning elab dulu terbuang senyap di jalur tool.
    pub fn take_elab_diagnostics(&mut self) -> Vec<mivon_core::diagnostics::Diagnostic> {
        std::mem::take(&mut self.elab_diagnostics)
    }

    /// Get merged source info: (source_lines, first_source_file)
    /// Returns None if merged_source hasn't been populated (e.g., before first compile).
    /// Lepas cache parse-hit dari memori setelah `save_cache()` (run_fast jalur
    /// main.rs): prev_designs + prev_combined_sources + combined_parts +
    /// cache in-memory node_cache (ast_cache/preproc_cache — sudah ditulis ke disk
    /// oleh save; ~1GB+ AST bytes pada design besar). TIDAK lagi dibutuhkan
    /// selama ELABORASI/SIMULASI berikutnya — bocor memori penyebab OOM utk
    /// design besar (OpenTitan): parse ~2.9GB → elaborasi/sim harus muat
    /// di sisa RAM mesin kecil.
    pub fn release_parse_cache(&mut self) {
        self.prev_designs.clear();
        self.prev_combined_sources.clear();
        self.combined_parts.lock().unwrap().clear();
        // Lepas cache elaborasi (IR/module) yang sudah tidak diperlukan setelah
        // open_elaborated — hemat RAM pada synth/sim besar.
        self.cached_ir_design = None;
        self.cached_elab_modules.clear();
        self.merged_design = None;
        if let Some(db) = self.node_cache.as_mut() {
            db.release_memory_cache();
        }
    }

    pub fn source_info(&self) -> Option<(Vec<String>, String)> {
        self.merged_source.as_ref().map(|src| {
            let lines: Vec<String> = src.lines().map(|l| l.to_string()).collect();
            // Extract first source file from the `line directive
            let first_source = self
                .config
                .sources
                .first()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            (lines, first_source)
        })
    }
}
