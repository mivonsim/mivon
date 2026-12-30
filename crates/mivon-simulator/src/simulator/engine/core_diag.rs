use super::*;

// Diagnostik engine (emit_diag, diag_error, flush_diagnostics, dst).

impl SimulationEngine {
    pub fn max_time_limit(&self) -> u64 {
        self.sim_limit.bound()
    }

    /// Buat RuntimeContext dari state engine saat ini.
    /// Menyertakan: time, delta, module, process, seed.
    pub fn runtime_context(&self) -> RuntimeContext {
        let mut ctx = RuntimeContext::new()
            .with_time(format!("{} ns", self.state.time))
            .with_delta(self.current_delta)
            .with_module(self.design.top.name.as_str());
        if let Some(ref pname) = self.current_process_name {
            ctx = ctx.with_process(pname.clone());
        }
        if let Some(ref inst) = self.current_instance_path {
            ctx = ctx.with_instance(inst.clone());
        }
        ctx
    }

    /// Cari baris source pertama yang memuat `needle` (fallback lokasi
    /// runtime saat ekspresi IR tak membawa posisi). 1-based; 0 = tak ada.
    pub fn find_source_line_containing(&self, needle: &str) -> usize {
        if needle.is_empty() {
            return 0;
        }
        if let Some(ref lines) = self.design.source_lines {
            for (i, l) in lines.iter().enumerate() {
                if l.contains(needle) {
                    return i + 1;
                }
            }
        }
        0
    }

    /// Catat posisi source terakhir yang diketahui (dari evaluasi ekspresi
    /// berposisi). Diabaikan bila line==0 (posisi tidak tersedia).
    pub fn set_cur_src_pos(&self, line: usize, col: usize) {
        if line > 0 {
            self.cur_src_line.set(line);
            self.cur_src_col.set(col);
        }
    }

    /// Posisi source terakhir yang diketahui — (0,0) bila belum ada.
    pub fn cur_src_pos(&self) -> (usize, usize) {
        (self.cur_src_line.get(), self.cur_src_col.get())
    }

    /// Lokasi source saat ini sebagai string "file:line:col" — None bila
    /// posisi belum diketahui (line==0). Dipakai emit_severity & pesan runtime
    /// lain yang tidak lewat DiagSink agar tetap menunjuk ke baris source.
    pub fn cur_src_loc_str(&self) -> Option<String> {
        let (line, col) = self.cur_src_pos();
        if line == 0 {
            return None;
        }
        let (file, display_line) = self.resolve_source_location(line);
        Some(format!("{}:{}:{}", file, display_line, col))
    }

    /// Emit diagnostic runtime ke DiagSink dengan lokasi source saat ini
    /// (file:line:col via resolve_source_location bila line>0). Level
    /// non-error/warning (Info/Note/Help/dll.) tetap dipertahankan — hanya
    /// Warning yang dipetakan ke diag_warn_at (F20).
    pub fn emit_diag(&self, level: DiagLevel, code: DiagCode, message: impl Into<String>) {
        let msg: String = message.into();
        let (line, col) = self.cur_src_pos();
        match level {
            DiagLevel::Error => {
                let _ = self.diag_error_at(code, msg, line, col);
            }
            DiagLevel::Fatal => {
                let _ = self.diag_fatal_at(code, msg, line, col);
            }
            DiagLevel::Warning => self.diag_warn_at(code, msg, line, col),
            _ => {
                // Level lain (Info/Note/Help/Bug/Debug/dll.): push dengan level
                // aslinya + snippet bila posisi tersedia (jangan coerce ke Warning).
                let mut diag = Diagnostic::new(level, code, msg)
                    .with_runtime_context(self.runtime_context())
                    .with_code_context();
                if line > 0 {
                    if let Some(ref source_lines) = self.design.source_lines {
                        if line <= source_lines.len() {
                            let source_line = &source_lines[line - 1];
                            let (file, display_line) = self.resolve_source_location(line);
                            diag = diag.with_source_snippet(SourceSnippet::new(
                                file,
                                display_line,
                                col,
                                source_line,
                            ));
                        }
                    }
                }
                self.diag_sink.push(diag);
            }
        }
    }

    /// Emit warning diagnostic ke DiagSink dengan lokasi source saat ini.
    pub fn emit_warning(&self, code: DiagCode, message: impl Into<String>) {
        let msg: String = message.into();
        let (line, col) = self.cur_src_pos();
        self.diag_warn_at(code, msg, line, col);
    }

    /// Resolve nama file sumber dari directive `` `line `` di merged source,
    /// scan mundur dari baris error (1-based). Fallback ke `source_file`.
    /// Resolve nama file + baris relatif-file dari directive `` `line `` di merged source.
    pub(crate) fn resolve_source_location(&self, line: usize) -> (String, usize) {
        let source_lines = self.design.source_lines.as_deref().unwrap_or(&[]);
        let default_file = self.design.source_file.as_deref().unwrap_or("<unknown>");
        mivon_core::diagnostics::resolve_source_location(source_lines, default_file, line)
    }

    /// Emit error diagnostic ke DiagSink dan return SimError dengan full context.
    pub fn diag_error(&self, code: DiagCode, message: impl Into<String>) -> SimError {
        let (line, col) = self.cur_src_pos();
        self.diag_error_at(code, message, line, col)
    }

    /// Emit error diagnostic dengan posisi source (line, col).
    pub fn diag_error_at(
        &self,
        code: DiagCode,
        message: impl Into<String>,
        line: usize,
        col: usize,
    ) -> SimError {
        let msg: String = message.into();
        let mut diag = Diagnostic::new(DiagLevel::Error, code, msg)
            .with_runtime_context(self.runtime_context())
            .with_code_context();
        // Add source snippet if source lines are available
        if line > 0 {
            if let Some(ref source_lines) = self.design.source_lines {
                if line <= source_lines.len() {
                    let source_line = &source_lines[line - 1];
                    let (file, display_line) = self.resolve_source_location(line);
                    diag = diag.with_source_snippet(SourceSnippet::new(
                        file,
                        display_line,
                        col,
                        source_line,
                    ));
                }
            }
        }
        self.diag_sink.push(diag.clone());
        SimError::Diagnostic(diag)
    }

    /// Emit warning diagnostic dengan posisi source (line, col).
    pub fn diag_warn_at(
        &self,
        code: DiagCode,
        message: impl Into<String>,
        line: usize,
        col: usize,
    ) {
        let msg: String = message.into();
        let mut diag = Diagnostic::new(DiagLevel::Warning, code, msg)
            .with_runtime_context(self.runtime_context())
            .with_code_context();
        if line > 0 {
            if let Some(ref source_lines) = self.design.source_lines {
                if line <= source_lines.len() {
                    let source_line = &source_lines[line - 1];
                    let (file, display_line) = self.resolve_source_location(line);
                    diag = diag.with_source_snippet(SourceSnippet::new(
                        file,
                        display_line,
                        col,
                        source_line,
                    ));
                }
            }
        }
        self.diag_sink.push(diag);
    }

    /// Emit fatal diagnostic ke DiagSink dan return SimError dengan full context.
    pub fn diag_fatal(&self, code: DiagCode, message: impl Into<String>) -> SimError {
        let (line, col) = self.cur_src_pos();
        self.diag_fatal_at(code, message, line, col)
    }

    /// Emit fatal diagnostic dengan posisi source.
    pub fn diag_fatal_at(
        &self,
        code: DiagCode,
        message: impl Into<String>,
        line: usize,
        col: usize,
    ) -> SimError {
        let msg: String = message.into();
        let mut diag = Diagnostic::new(DiagLevel::Fatal, code, msg)
            .with_runtime_context(self.runtime_context())
            .with_code_context();
        if line > 0 {
            if let Some(ref source_lines) = self.design.source_lines {
                if line <= source_lines.len() {
                    let source_line = &source_lines[line - 1];
                    let (file, display_line) = self.resolve_source_location(line);
                    diag = diag.with_source_snippet(SourceSnippet::new(
                        file,
                        display_line,
                        col,
                        source_line,
                    ));
                }
            }
        }
        self.diag_sink.push(diag.clone());
        SimError::Diagnostic(diag)
    }

    pub fn flush_diagnostics(&self) -> Vec<Diagnostic> {
        self.diag_sink.diagnostics()
    }
}
