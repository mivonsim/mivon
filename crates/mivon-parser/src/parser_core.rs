use super::*;

impl Parser {
    /// Batas advance per token (budget amat luas untuk backtracking normal,
    /// yang memanggil advance berkali-kali per token). Dihitung dinamis dari
    /// ukuran input agar desain besar (ribuan module / jutaan token) tidak
    /// kena limit statis; anti infinite-loop tetap efektif karena budget per
    /// token yang wajar jauh di bawah ini.
    pub(crate) fn step_limit(&self) -> usize {
        self.tokens.len().saturating_mul(256).max(10_000_000)
    }

    /// Batas panggilan peek per parse_design. peek() dipanggil beberapa kali
    /// per token (lookahead); 64× token adalah budget luas. Di-reset setiap
    /// `parse_design()` agar counter tidak akumulatif lintas pemanggilan.
    pub(crate) fn peek_limit(&self) -> usize {
        self.tokens.len().saturating_mul(64).max(1_000_000)
    }
    /// LANG-42b: jalankan f dengan scope deklarasi SVA bernama terisolasi.
    /// Sequence/property bersifat module/interface/program/checker scoped —
    /// snapshot sebelum, restore sesudah, agar nama dari unit lain tidak bocor
    /// (menyebabkan E2001 palsu). Deklarasi compilation-unit yang sudah ada
    /// tetap terlihat di dalam scope.
    pub(crate) fn with_named_scope<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved_seq = self.named_sequences.clone();
        let saved_prop = self.named_properties.clone();
        let out = f(self);
        self.named_sequences = saved_seq;
        self.named_properties = saved_prop;
        out
    }

    pub fn new(tokens: Vec<(Token, usize, usize)>, source_file: &str) -> Self {
        Self {
            tokens,
            pos: std::cell::Cell::new(0),
            source_file: source_file.to_string(),
            source_lines: Vec::new(),
            file_lines: std::collections::HashMap::new(),
            class_names: {
                let mut s = std::collections::HashSet::new();
                s.insert(Symbol::intern("process"));
                s.insert(Symbol::intern("uvm_object"));
                s.insert(Symbol::intern("uvm_component"));
                s.insert(Symbol::intern("uvm_sequence_item"));
                s.insert(Symbol::intern("uvm_sequence"));
                s.insert(Symbol::intern("uvm_sequencer"));
                s.insert(Symbol::intern("uvm_driver"));
                s.insert(Symbol::intern("uvm_monitor"));
                s.insert(Symbol::intern("uvm_scoreboard"));
                s.insert(Symbol::intern("uvm_analysis_port"));
                s.insert(Symbol::intern("uvm_analysis_imp"));
                s.insert(Symbol::intern("uvm_test"));
                s.insert(Symbol::intern("uvm_config_db"));
                s.insert(Symbol::intern("uvm_report_object"));
                s.insert(Symbol::intern("uvm_factory"));
                s.insert(Symbol::intern("uvm_resource_db"));
                s
            },
            typedef_names: std::collections::HashSet::new(),
            global_class_names: std::collections::HashSet::new(),
            global_typedef_names: std::collections::HashSet::new(),
            module_type_params: std::collections::HashSet::new(),
            package_tdefs: std::collections::HashMap::new(),
            type_param_names: Vec::new(),
            file_line_map: Vec::new(),
            line_base: 0,
            recursion_depth: 0,
            parse_steps: 0,
            peek_count: std::cell::Cell::new(0),
            timescale_segments: Vec::new(),
            timescale_at_line: None,
            pending_assigns: std::cell::RefCell::new(Vec::new()),
            current_class_is_virtual: false,
            named_sequences: std::collections::HashMap::new(),
            named_properties: std::collections::HashMap::new(),
            errors: Vec::new(),
        }
    }

    pub fn with_source_lines(mut self, source: &str) -> Self {
        self.source_lines = source.lines().map(|s| s.to_string()).collect();
        // Bangun peta isi per-file dari `line directive di combined source.
        // Token include di-label dgn file directive; teks baris utk snippet
        // harus dari FILE itu (bukan combined yang beda offset).
        let mut cur_file: Option<String> = None;
        let mut cur_pos: usize = 0;
        let mut cur_val: usize = 0;
        for (idx, line) in self.source_lines.iter().enumerate() {
            let t = line.trim_start();
            if let Some(rest) = t.strip_prefix("`line") {
                let after = rest.trim();
                let (num_str, path) = match after.find('"') {
                    Some(q) => {
                        let p = after[q + 1..].split('"').next().unwrap_or("").to_string();
                        (after[..q].trim().to_string(), p)
                    }
                    None => (after.to_string(), String::new()),
                };
                if let Ok(n) = num_str.parse::<usize>() {
                    cur_file = Some(path);
                    cur_pos = idx;
                    cur_val = n;
                }
                continue;
            }
            if let Some(f) = &cur_file {
                if idx > cur_pos {
                    let rel = cur_val + (idx - cur_pos) - 1;
                    self.file_lines
                        .entry(f.clone())
                        .or_default()
                        .insert(rel, line.clone());
                }
            }
        }
        self
    }

    /// Teks baris utk snippet — prioritas peta per-file (dari `line directive,
    /// akurat utk semua file termasuk yang punya include = combined ≠ fisik);
    /// fallback source_lines (FastLexer / tanpa directive).
    pub(crate) fn snippet_source_line(&self, file: &str, display_line: usize) -> Option<String> {
        if let Some(m) = self.file_lines.get(file) {
            if let Some(l) = m.get(&display_line) {
                return Some(l.clone());
            }
        }
        if file.is_empty() || file == self.source_file {
            // Konvensi header-aligned: source_lines[0] = `line directive, konten
            // baris N di [N]. Jalur tanpa directive (FastLexer/API lama) = 0-based:
            // coba display_line, lalu display_line-1 sebagai fallback.
            if let Some(l) = self.source_lines.get(display_line) {
                return Some(l.clone());
            }
            if display_line > 0 {
                if let Some(l) = self.source_lines.get(display_line - 1) {
                    return Some(l.clone());
                }
            }
            None
        } else {
            None
        }
    }

    pub fn with_file_line_map(mut self, map: Vec<(usize, usize, String)>) -> Self {
        self.file_line_map = map;
        self
    }

    /// Set cumulative line base offset untuk konversi token line → file-relative.
    /// Dipakai saat file_line_map kosong (FastLexer).
    pub fn with_line_base(mut self, base: usize) -> Self {
        self.line_base = base;
        self
    }

    /// Tambahkan nama class & typedef GLOBAL (lintas file) yang ditemukan lewat
    /// discovery pass di CompileSession. Parsing per-file hanya tahu nama di
    /// file-nya sendiri; tanpa ini, `class_name var;` dari file lain akan
    /// disalahartikan sebagai instansiasi module (`type inst;`).
    pub fn with_global_type_names(
        mut self,
        classes: &std::collections::HashSet<Symbol>,
        typedefs: &std::collections::HashSet<Symbol>,
    ) -> Self {
        // Simpan salinan global di field terpisah: `parse_design()` me-reset
        // class_names (dan parse_module/parse_interface me-reset typedef_names),
        // jadi kalau hanya di-extend ke set aktif, nama global akan hilang
        // sebelum body module/interface diparse → `ClassType var;` lintas file
        // salah di-parse sebagai instance module.
        self.global_class_names = classes.iter().copied().collect();
        self.global_typedef_names = typedefs.iter().copied().collect();
        self.class_names.extend(classes.iter().copied());
        self.typedef_names.extend(typedefs.iter().copied());
        self
    }

    pub(crate) fn resolve_source_file(&self, cumulative_line: usize) -> (String, usize) {
        let mut best_file = self.source_file.clone();
        let mut best_pos: Option<usize> = None;
        let mut best_val: usize = 0;
        for (pos, val, file) in &self.file_line_map {
            if *pos < cumulative_line && best_pos.is_none_or(|bp| *pos > bp) {
                best_pos = Some(*pos);
                best_val = *val;
                best_file = file.clone();
            }
        }
        let file_relative = if let Some(bp) = best_pos {
            // Value-aware (formula bersama di mivon_core, jangan duplikasi):
            // token fisik C di bawah directive (baris fisik bp, nilai V = line
            // file untuk baris bp+1) → rel = V + (C - bp) - 1.
            cumulative_to_file_line(bp, best_val, cumulative_line)
        } else if self.line_base > 0 && cumulative_line > self.line_base {
            // Fallback: pakai line_base (FastLexer path)
            cumulative_line - self.line_base
        } else {
            cumulative_line
        };
        (best_file, file_relative)
    }

    pub(crate) fn push_depth(&mut self) -> Result<(), SimError> {
        self.recursion_depth += 1;
        // Limit 1024 (bukan lebih tinggi): build debug, satu level nested
        // begin/end menghabiskan puluhan-KB stack (frame besar Stmt by-value),
        // 2000 level sudah overflow 256MB SEBELUM limit lama (4096) tersentuh.
        // Nesting statement/ekspresi >1024 tidak ada di HDL nyata.
        if self.recursion_depth > 1024 {
            self.recursion_depth = 0;
            return Err(self.err_with_code(
                DiagCode::InvalidSyntax,
                "parser recursion depth exceeded (possible infinite recursion)",
            ));
        }
        Ok(())
    }

    pub(crate) fn pop_depth(&mut self) {
        self.recursion_depth = self.recursion_depth.saturating_sub(1);
    }

    pub(crate) fn peek(&self) -> &Token {
        let pc = self.peek_count.get() + 1;
        self.peek_count.set(pc);
        // Guard: if peek() called excessively without advance(), force EOF
        // This catches infinite loops that peek() without calling advance()
        if pc > self.peek_limit() {
            self.pos.set(self.tokens.len());
            return &Token::Eof;
        }
        if self.pos.get() >= self.tokens.len() {
            return &Token::Eof;
        }
        &self.tokens[self.pos.get()].0
    }

    pub(crate) fn peek_line(&self) -> usize {
        if self.pos.get() >= self.tokens.len() {
            return 0;
        }
        self.tokens[self.pos.get()].1
    }

    pub(crate) fn peek_col(&self) -> usize {
        if self.pos.get() >= self.tokens.len() {
            return 0;
        }
        self.tokens[self.pos.get()].2
    }

    pub(crate) fn err(&self, msg: impl Into<String>) -> SimError {
        let msg = msg.into();
        self.err_with_code(Self::guess_parse_code(&msg), msg)
    }

    /// Kode dari pesan error — LEGACY fallback, dipakai hanya untuk call site
    /// yang pesannya dinamis (bukan string literal). Semua call site static
    /// sudah dimigrasi ke `err_with_code` dengan kode eksplisit.
    pub(crate) fn guess_parse_code(msg: &str) -> DiagCode {
        if msg.contains("unexpected token") || msg.contains("Unexpected") {
            DiagCode::UnexpectedToken
        } else if msg.contains("expected") && msg.contains("';'") {
            DiagCode::ExpectedSemi
        } else if msg.contains("expected") {
            DiagCode::ExpectedToken
        } else if msg.contains("unclosed")
            || msg.contains("unterminated")
            || msg.contains("unexpected EOF")
        {
            DiagCode::UnclosedBlock
        } else {
            DiagCode::InvalidSyntax
        }
    }

    /// Build SimError para error parse dengan kode eksplisit (tanpa guess).
    pub(crate) fn err_with_code(&self, code: DiagCode, msg: impl Into<String>) -> SimError {
        let msg_str = msg.into();
        let cumulative_line = self.peek_line();
        let mut col = self.peek_col();
        let (display_file, mut display_line) = self.resolve_source_file(cumulative_line);

        // Error di EOF (pos >= token len → peek_line 0): resolve_source_file
        // mengembalikan display_line 0 → TANPA source snippet → render tidak
        // punya file:line:col (fuzzer O2 salah klasifikasi; UX buruk).
        // Arahkan ke baris TERAKHIR file + col = akhir baris.
        if display_line == 0 && !self.source_lines.is_empty() {
            let last_idx = self.source_lines.len().saturating_sub(1);
            if let Some(last) = self.source_lines.get(last_idx) {
                display_line = last_idx;
                col = last.chars().count().saturating_add(1);
            }
        }

        // Buat source snippet — text dari file yang benar: combined utk file
        // current, peta per-file utk include (display_file ≠ source_file).
        let source_line = if display_line > 0 {
            self.snippet_source_line(&display_file, display_line)
        } else {
            None
        };

        // Generate fix-it hints untuk error umum
        let msg_for_diag = msg_str.clone();
        let mut diag = Diagnostic::error(code, msg_for_diag);

        // Generate fix-it hints untuk error umum
        if let Some(sl) = &source_line {
            match code {
                DiagCode::ExpectedSemi => {
                    // Fix-it: tambahkan semicolon di akhir baris
                    let trimmed = sl.trim_end();
                    if !trimmed.ends_with(';') {
                        let fix_it = FixItHint::insert(
                            display_file.clone(),
                            display_line,
                            trimmed.len() + 1,
                            ";",
                            "Add missing semicolon",
                        );
                        diag = diag.with_fix_it(fix_it);
                    }
                }
                DiagCode::UnclosedBlock => {
                    // Fix-it: tambahkan closing keyword di akhir file
                    // Gunakan resolve_source_file untuk konversi combined line ke file line
                    let (fix_file, fix_line) = (display_file.clone(), display_line);
                    let fix_it = FixItHint::insert(
                        fix_file,
                        fix_line + 1, // Insert after last line of original file
                        1,
                        "\nend",
                        "Add missing 'end' to close block",
                    );
                    diag = diag.with_fix_it(fix_it);
                }
                DiagCode::UnexpectedToken => {
                    // Fix-it: hapus token yang tidak diharapkan
                    if let Some(tok) = self.tokens.get(self.pos.get()) {
                        let token_col = tok.2;
                        let token_len = format!("{}", tok.0).len();
                        let fix_it = FixItHint::delete(
                            display_file.clone(),
                            display_line,
                            token_col,
                            display_line,
                            token_col + token_len,
                            "Remove unexpected token",
                        );
                        diag = diag.with_fix_it(fix_it);
                    }
                }
                DiagCode::ExpectedToken => {
                    // Fix-it: untuk expected keyword seperti endmodule, end, endfunction, dll.
                    let msg_lower = msg_str.to_lowercase();
                    if msg_lower.contains("endmodule")
                        || msg_lower.contains("endfunction")
                        || msg_lower.contains("endtask")
                        || msg_lower.contains("endclass")
                        || msg_lower.contains("endinterface")
                        || msg_lower.contains("endpackage")
                        || msg_lower.contains("end")
                    {
                        let (fix_file, fix_line) = (display_file.clone(), display_line);
                        let fix_it = FixItHint::insert(
                            fix_file,
                            fix_line + 1,
                            1,
                            "\nend",
                            "Add missing 'end' keyword",
                        );
                        diag = diag.with_fix_it(fix_it);
                    }
                }
                _ => {}
            }
        } else if display_line > 0 && display_line <= self.source_lines.len() {
            // Fallback: gunakan display_line jika cumulative_line tidak valid
            // (index header-aligned: baris N di [N]).
            let Some(sl) = self.source_lines.get(display_line) else {
                return SimError::from_parse_diagnostic(diag);
            };
            match code {
                DiagCode::ExpectedSemi => {
                    let trimmed = sl.trim_end();
                    if !trimmed.ends_with(';') {
                        let fix_it = FixItHint::insert(
                            display_file.clone(),
                            display_line,
                            trimmed.len() + 1,
                            ";",
                            "Add missing semicolon",
                        );
                        diag = diag.with_fix_it(fix_it);
                    }
                }
                DiagCode::UnclosedBlock => {
                    let (fix_file, fix_line) = (display_file.clone(), display_line);
                    let fix_it = FixItHint::insert(
                        fix_file,
                        fix_line + 1,
                        1,
                        "\nend",
                        "Add missing 'end' to close block",
                    );
                    diag = diag.with_fix_it(fix_it);
                }
                DiagCode::ExpectedToken => {
                    let msg_lower = msg_str.to_lowercase();
                    if msg_lower.contains("endmodule")
                        || msg_lower.contains("endfunction")
                        || msg_lower.contains("endtask")
                        || msg_lower.contains("endclass")
                        || msg_lower.contains("endinterface")
                        || msg_lower.contains("endpackage")
                        || msg_lower.contains("end")
                    {
                        let (fix_file, fix_line) = (display_file.clone(), display_line);
                        let fix_it = FixItHint::insert(
                            fix_file,
                            fix_line + 1,
                            1,
                            "\nend",
                            "Add missing 'end' keyword",
                        );
                        diag = diag.with_fix_it(fix_it);
                    }
                }
                _ => {}
            }
        } else if !self.source_lines.is_empty() {
            // Fallback 2: error at EOF (display_line=0) - insert at end of file
            match code {
                DiagCode::ExpectedToken => {
                    let msg_lower = msg_str.to_lowercase();
                    if msg_lower.contains("endmodule")
                        || msg_lower.contains("endfunction")
                        || msg_lower.contains("endtask")
                        || msg_lower.contains("endclass")
                        || msg_lower.contains("endinterface")
                        || msg_lower.contains("endpackage")
                        || msg_lower.contains("end")
                    {
                        let (fix_file, fix_line) = (display_file.clone(), display_line);
                        let fix_it = FixItHint::insert(
                            fix_file,
                            fix_line + 1,
                            1,
                            "\nend",
                            "Add missing 'end' keyword",
                        );
                        diag = diag.with_fix_it(fix_it);
                    }
                }
                DiagCode::UnclosedBlock => {
                    let (fix_file, fix_line) = (display_file.clone(), display_line);
                    let fix_it = FixItHint::insert(
                        fix_file,
                        fix_line + 1,
                        1,
                        "\nend",
                        "Add missing 'end' to close block",
                    );
                    diag = diag.with_fix_it(fix_it);
                }
                _ => {}
            }
        }

        if let Some(sl) = source_line {
            let snippet = SourceSnippet::new(&display_file, display_line, col, sl.trim_end());
            diag = diag.with_source_snippet(snippet);
        }

        // Jika ada source lines, gunakan Diagnostic variant
        if !self.source_lines.is_empty() {
            SimError::from_parse_diagnostic(diag)
        } else {
            // Fallback: tetap pakai flat string
            SimError::parse(format!(
                "{}:{}:{}: {}",
                display_file, display_line, col, msg_str
            ))
        }
    }

    pub(crate) fn push_warning_at(&mut self, msg: impl Into<String>, line: usize, col: usize) {
        self.push_warning_code_at(DiagCode::InvalidSyntax, msg, line, col);
    }

    /// Push warning dengan kode diagnostic tertentu.
    ///
    /// `line`/`col` adalah posisi YANG DITUJUKAN diagnostic (titik masalah,
    /// bukan token sesudahnya). Posisi yang sama dipakai untuk ketiganya
    /// secara konsisten: source snippet (caret), `DiagSpan` (file_id + baris
    /// untuk konsumen span-based seperti LSP/GUI), dan fix-it — sehingga
    /// lokasi render dan saran perbaikan tidak pernah berbeda.
    pub(crate) fn push_warning_code_at(
        &mut self,
        code: DiagCode,
        msg: impl Into<String>,
        line: usize,
        col: usize,
    ) {
        let msg: String = msg.into();
        let msg_for_diag = msg.clone();
        let (display_file, display_line) = self.resolve_source_file(line);
        let mut diag = Diagnostic::new(DiagLevel::Warning, code, msg_for_diag).with_code_context();
        // file_id (Symbol) + baris/kolom tujuan ikut disimpan di span agar
        // konsumen tanpa source_snippet tetap tahu file asal lintas modul.
        diag = diag.with_span(DiagSpan::new(
            Symbol::intern(&display_file),
            display_line as u32,
            col as u32,
        ));
        // NOTE: gunakan display_line (file-relative), bukan line (cumulative lintas file).
        // Index source_lines KONSISTEN dgn err(): source_lines[0] = `line N "file"`
        // directive, konten baris k di [k] → idx = display_line (bukan -1).
        if display_line > 0 {
            if let Some(source_line) = self.snippet_source_line(&display_file, display_line) {
                let snippet =
                    SourceSnippet::new(&display_file, display_line, col, source_line.trim_end());
                diag = diag.with_source_snippet(snippet);

                // Fix-it untuk semicolon: titik sisip = `col` yang sama dengan
                // caret (dulu dihitung ulang dari baris TOKEN BERIKUT → lokasi
                // fix-it meleset dari caret dan kadang merusak baris lain).
                // Jangan pasang fix-it ';' pada E1007: pesan warning itu
                // MENYALIN alasan parse asli, jadi bisa memuat "expected ';'"
                // padahal titik sisipnya (kolom keyword assert) bukan tempat
                // yang salah. Fix-it hanya untuk diagnostic sintaks langsung.
                if code != DiagCode::UnsupportedAssertion
                    && (msg.contains("missing semicolon") || msg.contains("expected ';'"))
                {
                    let fix_it = FixItHint::insert(
                        display_file.clone(),
                        display_line,
                        col,
                        ";",
                        "Add missing semicolon",
                    );
                    diag = diag.with_fix_it(fix_it);
                }
            }
        }
        self.errors.push(diag);
    }

    /// Titik masalah untuk deklarasi yang hilang `;`: sisip tepat SETELAH
    /// token terakhir deklarasi (bukan di token penyebab berikutnya —
    /// `endmodule`/`logic` baris sesudahnya menunjuk baris SALAH ke user).
    ///
    /// - Token terakhir deklarasi beda baris dari token berikutnya
    ///   (kasus umum: `;` lupa di akhir baris) → ujung baris tersebut,
    ///   setelah whitespace/komentar trailing dibuang.
    /// - Masih satu baris (mis. `logic a = 1 logic b;`) → tepat sebelum
    ///   token berikutnya.
    pub(crate) fn missing_semi_loc(&self) -> (usize, usize) {
        let next_line = self.peek_line();
        let next_col = self.peek_col();
        let Some(prev) = self
            .pos
            .get()
            .checked_sub(1)
            .and_then(|i| self.tokens.get(i))
        else {
            return (next_line, next_col);
        };
        let (prev_line, prev_col) = (prev.1, prev.2);
        if prev_line != next_line {
            let (file, display_line) = self.resolve_source_file(prev_line);
            let Some(raw) = self.snippet_source_line(&file, display_line) else {
                return (prev_line, prev_col);
            };
            // Buang komentar trailing (`//` atau `/*`) + whitespace → ujung
            // konten deklarasi. Koma/`;` sudah tertangani alur lain.
            let mut end = raw.len();
            if let Some(i) = raw.find("//") {
                end = end.min(i);
            }
            if let Some(i) = raw.find("/*") {
                end = end.min(i);
            }
            let trimmed = raw[..end].trim_end();
            // `line` tujuan harus baris ASLI (prev_line) supaya
            // resolve_source_file menghasilkan display_line yang sama.
            return (prev_line, trimmed.chars().count() + 1);
        }
        (prev_line, next_col)
    }

    pub(crate) fn peek_ahead(&self, n: usize) -> &Token {
        if self.tokens.is_empty() {
            return &Token::Eof;
        }
        // PENTING: jangan me-clamp ke token terakhir. Stream token TIDAK
        // diakhiri `Token::Eof` (Phase 5 lexing membuangnya), sehingga clamp
        // mengembalikan token terakhir (mis. `Semi`) selamanya → loop
        // `peek_bracket_has_range_colon`/`peek_is_packed_dim` yang menunggu
        // `Token::Eof => return false` tidak pernah berhenti (hang di parse
        // saat kombinasi file tertentu, mis. entropy_src DV 676-688).
        // Kembalikan `Token::Eof` begitu indeks melewati akhir stream.
        let idx = self.pos.get() + n;
        if idx >= self.tokens.len() {
            return &Token::Eof;
        }
        &self.tokens[idx].0
    }

    pub(crate) fn advance(&mut self) {
        self.pos.set(self.pos.get() + 1);
        self.parse_steps += 1;
        // Safety guard: if step limit exceeded, force EOF to break
        // out of any sub-parser infinite loop (parse_class, parse_module, etc.)
        if self.parse_steps > self.step_limit() {
            self.pos.set(self.tokens.len());
        }
    }

    pub(crate) fn expect(&mut self, expected: Token) -> Result<(), SimError> {
        if self.peek() == &expected {
            self.advance();
            Ok(())
        } else {
            Err(self.err_with_code(
                DiagCode::ExpectedToken,
                format!("expected {}, found {}", expected, self.peek()),
            ))
        }
    }

    pub(crate) fn skip_semi(&mut self) {
        if self.peek() == &Token::Semi {
            self.advance();
        }
    }

    pub(crate) fn expect_ident(&mut self) -> Result<Symbol, SimError> {
        let tok = self.peek().clone();
        match &tok {
            Token::Ident(s) => {
                self.advance();
                Ok(*s)
            }
            Token::New => {
                self.advance();
                Ok(Symbol::intern("new"))
            }
            Token::This => {
                self.advance();
                Ok(Symbol::intern("this"))
            }
            // covergroup `.option.weight` / `.option.at_least` — `option` is a
            // keyword (Token::Option_) but acts as a member-name in SV DV code.
            // Accept it as an identifier in member-access positions.
            Token::Option_ => {
                self.advance();
                Ok(Symbol::intern("option"))
            }
            // `none`/`some` adalah keyword SV (dipakai sebagai nama bin di
            // covergroup), namun kerap digunakan sebagai nama field struct /
            // nama variabel di DV code (cva6: `fus_busy[i].none`, `logic none,
            // load, ...`). Terima sebagai identifier di posisi identifier.
            // Konteks covergroup tetap menangani Token::None/Some_ di match arm
            // tersendiri (stmt.rs) sebelum mencapai expect_ident ini.
            Token::None => {
                self.advance();
                Ok(Symbol::intern("none"))
            }
            Token::Some_ => {
                self.advance();
                Ok(Symbol::intern("some"))
            }
            _ => Err(self.err_with_code(
                DiagCode::ExpectedToken,
                format!("expected identifier, found {}", self.peek()),
            )),
        }
    }

    /// Nama member setelah `.` — menerima identifier biasa plus keyword yang
    /// juga nama method bawaan array (LRM 1800 §7.12.3): `unique`/`and`/`or`/
    /// `xor`. Tanpa ini `q.unique()`/`q.and()` gagal parse ("expected
    /// identifier, found unique"). Dipakai HANYA di posisi member-access
    /// (setelah `.`), jadi keyword ini tetap keyword di konteks lain
    /// (`unique case`, gate primitive `and (...)`).
    pub(crate) fn expect_member_name(&mut self) -> Result<Symbol, SimError> {
        let kw = match self.peek() {
            Token::Unique => Some("unique"),
            Token::And => Some("and"),
            Token::Or => Some("or"),
            Token::Xor => Some("xor"),
            _ => None,
        };
        match kw {
            Some(name) => {
                self.advance();
                Ok(Symbol::intern(name))
            }
            None => self.expect_ident(),
        }
    }

}
