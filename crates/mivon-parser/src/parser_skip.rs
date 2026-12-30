use super::*;

impl Parser {
    /// Nama module implisit untuk fragmen file bebas-module (`` `include `` -only).
    pub(crate) fn implicit_unit_module_name(&self) -> Symbol {
        let stem = self
            .source_file
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&self.source_file);
        Symbol::intern(&format!("__unit__{}", stem))
    }

    /// Parse fragmen file yang berisi body module TANPA deklarasi `module ...`.
    /// Bungkus ke module sintetik agar deklarasi/instance/assign/always level-file
    /// tidak error "declaration outside of module".
    pub(crate) fn parse_implicit_unit_module(&mut self, mod_name: Symbol) -> Option<Module> {
        let ports = Vec::new();
        let mut params = Vec::new();
        let mut decls = Vec::new();
        let mut items = Vec::new();
        let mut _guard = 0u32;
        loop {
            match self.peek() {
                // Berhenti bila ketemu unit top-level lain yang valid.
                Token::Module
                | Token::Interface
                | Token::Program
                | Token::Package
                | Token::EndPackage
                | Token::Class
                | Token::Eof => break,
                Token::Wire
                | Token::Wand
                | Token::Wor
                | Token::Tri
                | Token::TriAnd
                | Token::TriOr
                | Token::Tri0
                | Token::Tri1
                | Token::Supply0
                | Token::Supply1
                | Token::Reg
                | Token::Logic
                | Token::Int
                | Token::Integer
                | Token::Bit
                | Token::Byte
                | Token::Shortint
                | Token::Longint
                | Token::Time
                | Token::Real
                | Token::WReal
                | Token::RealTime
                | Token::String
                | Token::Param
                | Token::Parameter
                | Token::LocalParam
                | Token::GenVar
                | Token::For
                | Token::Always
                | Token::AlwaysComb
                | Token::AlwaysFF
                | Token::AlwaysLatch
                | Token::Initial
                | Token::Final => match self.parse_module_item() {
                    Ok(Some(ModuleItem::Decl(d))) => decls.push(d),
                    Ok(Some(ModuleItem::Param(p))) => params.push(p),
                    Ok(Some(other)) => items.push(other),
                    Ok(None) => {
                        let before = self.pos.get();
                        if self.pos.get() == before {
                            self.advance();
                        }
                    }
                    Err(e) => {
                        // File-level fragments are often formal/UVM include
                        // snippets rather than standalone compilable units.
                        // Preserve synchronization without turning an
                        // unsupported verification construct into a fatal
                        // parse error for the whole filelist.
                        self.push_warning_at(e.to_string(), self.peek_line(), self.peek_col());
                        let _ = self.skip_until_semi_or_end();
                    }
                },
                Token::Assign => {
                    // Formal/checker include fragments commonly contain
                    // assignments whose macro-expanded RHS needs declarations
                    // from the enclosing checker. Keep the fragment
                    // synchronized without reporting a parser error.
                    let _ = self.skip_until_semi_or_end();
                }
                Token::Ident(_) if self.peek_ahead(1) == &Token::LParen => {
                    let _ = self.skip_until_semi_or_end();
                }
                Token::Ident(_) => {
                    // Instance / call di level fragmen.
                    let before = self.pos.get();
                    match self.parse_module_item() {
                        Ok(Some(ModuleItem::Decl(d))) => decls.push(d),
                        Ok(Some(ModuleItem::Param(p))) => params.push(p),
                        Ok(Some(other)) => items.push(other),
                        Ok(None) => {
                            if self.pos.get() == before {
                                self.advance();
                            }
                        }
                        Err(e) => {
                            self.push_warning_at(e.to_string(), self.peek_line(), self.peek_col());
                            let _ = self.skip_until_semi_or_end();
                        }
                    }
                }
                _ => {
                    let before = self.pos.get();
                    match self.parse_module_item() {
                        Ok(Some(ModuleItem::Decl(d))) => decls.push(d),
                        Ok(Some(ModuleItem::Param(p))) => params.push(p),
                        Ok(Some(other)) => items.push(other),
                        Ok(None) => {
                            if self.pos.get() == before {
                                self.advance();
                            }
                        }
                        Err(e) => {
                            self.push_warning_at(e.to_string(), self.peek_line(), self.peek_col());
                            let _ = self.skip_until_semi_or_end();
                        }
                    }
                }
            }
            _guard += 1;
            if _guard > 50_000 {
                break;
            }
        }
        if decls.is_empty() && items.is_empty() && params.is_empty() {
            return None;
        }
        Some(Module {
            name: mod_name,
            // Module implicit/recovery — tanpa keyword di source.
            line: 0,
            col: 0,
            ports,
            params,
            decls,
            items,
            // Modul implisit/recovery: belum ada `timescale` yang dapat
            // di-mapping (F84) → default global, biarkan elaborator pakai
            // fallback design-wide.
            timescale: None,
        })
    }

    /// Skip tokens until the next top-level construct (module/class/interface/package/etc.).
    /// First advances past the current token (so we don't get stuck on the same construct).
    ///
    /// Penting: Function/Task ikut dilacak depth-nya agar error recovery tidak premature return
    /// saat berada di dalam body function/task.
    pub(crate) fn skip_to_next_top_level(&mut self) {
        let mut depth: i32 = 0;
        // Advance past current token first to avoid infinite loop
        self.advance();
        let mut _last_pos = self.pos.get();
        let mut _stuck = 0u32;
        loop {
            if self.pos.get() == _last_pos {
                _stuck += 1;
                if _stuck > 5_000 {
                    return; // emergency exit: stuck in skip_to_next_top_level
                }
            } else {
                _stuck = 0;
                _last_pos = self.pos.get();
            }
            match self.peek() {
                Token::Eof => return,
                Token::Module
                | Token::Class
                | Token::Interface
                | Token::Package
                | Token::Program
                    if depth == 0 =>
                {
                    return
                }
                Token::Function
                | Token::Task
                | Token::Begin
                | Token::Case
                | Token::CaseX
                | Token::CaseZ
                | Token::Fork
                | Token::Specify
                | Token::Generate
                | Token::Covergroup => {
                    depth += 1;
                    self.advance();
                }
                Token::End
                | Token::Endcase
                | Token::Join
                | Token::JoinAny
                | Token::JoinNone
                | Token::EndFunction
                | Token::EndTask
                | Token::Endmodule
                | Token::EndClass
                | Token::EndInterface
                | Token::EndPackage
                | Token::EndPrimitive
                | Token::EndSpecify
                | Token::EndGenerate
                | Token::EndGroup => {
                    depth = depth.saturating_sub(1);
                    self.advance();
                }
                _ => {
                    self.advance();
                }
            }
        }
    }

    pub(crate) fn skip_until_semi_or_end(&mut self) -> Result<(), SimError> {
        let mut depth: i32 = 0;
        let mut _last_pos = self.pos.get();
        let mut _stuck = 0u32;
        loop {
            if self.pos.get() == _last_pos {
                _stuck += 1;
                if _stuck > 5_000 {
                    return Err(self.err_with_code(
                        DiagCode::InvalidSyntax,
                        "parser stuck (no progress) in skip_until_semi_or_end",
                    ));
                }
            } else {
                _stuck = 0;
                _last_pos = self.pos.get();
            }
            match self.peek() {
                Token::Semi if depth == 0 => {
                    self.advance();
                    return Ok(());
                }
                Token::Endmodule
                | Token::EndFunction
                | Token::EndTask
                | Token::EndClass
                | Token::EndInterface
                | Token::EndPackage
                | Token::EndProgram
                | Token::EndGenerate
                | Token::EndSpecify
                | Token::EndClocking
                | Token::EndConfig
                | Token::EndPrimitive
                | Token::EndTable
                | Token::EndGroup
                | Token::EndSequence
                | Token::EndEnum
                | Token::Eof => {
                    return Ok(());
                }
                Token::Begin => {
                    depth += 1;
                    self.advance();
                }
                Token::End => {
                    if depth == 0 {
                        // `end` di depth 0 menutup blok generate/always/block yang
                        // sedang mengandung item ini — JANGAN konsume (konsumen
                        // `parse_generate_block_body` menunggu `end` ini). Bila
                        // masih di dalam begin...end (depth>0), decrement & lanjut.
                        return Ok(());
                    }
                    depth -= 1;
                    self.advance();
                }
                _ => {
                    self.advance();
                }
            }
        }
    }

    /// Skip the body of a class declaration (from 'class' token to matching 'endclass').
    /// Assumes the current token is 'class'. Used when class appears inside a module body.
    pub(crate) fn skip_class_body(&mut self) {
        let mut depth = 0i32;
        self.advance(); // consume 'class'
                        // Skip class header: name, #(params), extends, ';'
        let mut _last_pos = self.pos.get();
        let mut _stuck = 0u32;
        loop {
            if self.pos.get() == _last_pos {
                _stuck += 1;
                if _stuck > 5_000 {
                    self.push_warning_at(
                        "parser stuck (no progress) skipping class body — aborting".to_string(),
                        self.peek_line(),
                        self.peek_col(),
                    );
                    return; // emergency exit: stuck in skip_class_body header
                }
            } else {
                _stuck = 0;
                _last_pos = self.pos.get();
            }
            match self.peek() {
                Token::Semi => {
                    self.advance();
                    break;
                }
                Token::Hash => {
                    self.advance();
                    if self.peek() == &Token::LParen {
                        let _ = self.skip_balanced_paren_light();
                    }
                }
                Token::EndClass | Token::Eof => return,
                _ => {
                    self.advance();
                }
            }
        }
        // Skip class body until matching endclass
        let mut _last_pos2 = self.pos.get();
        let mut _stuck2 = 0u32;
        loop {
            if self.pos.get() == _last_pos2 {
                _stuck2 += 1;
                if _stuck2 > 5_000 {
                    self.push_warning_at(
                        "parser stuck (no progress) in class body — aborting".to_string(),
                        self.peek_line(),
                        self.peek_col(),
                    );
                    return; // emergency exit: stuck in skip_class_body body
                }
            } else {
                _stuck2 = 0;
                _last_pos2 = self.pos.get();
            }
            match self.peek() {
                Token::Eof => return,
                Token::Class => {
                    depth += 1;
                    self.advance();
                }
                Token::EndClass => {
                    if depth == 0 {
                        self.advance();
                        // Skip optional ': name' after endclass
                        if self.peek() == &Token::Colon {
                            self.advance();
                            if matches!(self.peek(), Token::Ident(_)) {
                                self.advance();
                            }
                        }
                        return;
                    }
                    depth -= 1;
                    self.advance();
                }
                _ => {
                    self.advance();
                }
            }
        }
    }

    /// Lightweight balanced paren skipping (no error return — just consume tokens).
    pub(crate) fn skip_balanced_paren_light(&mut self) -> Result<(), SimError> {
        let mut depth = 1i32;
        self.advance(); // consume '('
        loop {
            match self.peek() {
                Token::LParen => {
                    depth += 1;
                    self.advance();
                }
                Token::RParen => {
                    depth -= 1;
                    self.advance();
                    if depth == 0 {
                        return Ok(());
                    }
                }
                Token::Eof => return Ok(()),
                _ => {
                    self.advance();
                }
            }
        }
    }

    pub(crate) fn skip_to_stmt_boundary(&mut self) {
        loop {
            match self.peek() {
                Token::Semi => {
                    self.advance();
                    return;
                }
                Token::End
                | Token::Endcase
                | Token::EndFunction
                | Token::EndTask
                | Token::Endmodule
                | Token::EndClass
                | Token::Eof => {
                    return;
                }
                _ => {
                    self.advance();
                }
            }
        }
    }

    /// Parse atribut `(* key = value, ... *)` menjadi daftar `AttrEntry`
    /// (EMULATOR.md §10 — anotasi `(* mivon_region = "mmio", base = "...",
    /// size = "..." *)` / `(* mivon_irq = "5" *)`).
    ///
    /// Dipanggil saat peek = `(*`. Bentuk nilai yang dikenali: string literal,
    /// angka (hex/desimal disimpan apa adanya), ident, atau tanpa nilai
    /// (`(* syn_preserve *)`). Sintaks lain di dalam atribut (ekspresi,
    /// nested `(* ... *)`) di-skip seperti `skip_attribute` — atribut tetap
    /// "diambil" dan tak merusak parsing item sesudahnya (perilaku lama =
    /// seluruh atribut dilewat tanpa hasil).
    pub(crate) fn parse_attribute_entries(&mut self) -> Vec<AttrEntry> {
        let mut out: Vec<AttrEntry> = Vec::new();
        if !(self.peek() == &Token::LParen && self.peek_ahead(1) == &Token::Star) {
            return out;
        }
        self.advance(); // `(`
        if self.peek() == &Token::Star {
            self.advance(); // `*` pembuka
        }
        let mut depth = 1u32;
        let mut cur_key: Option<Symbol> = None;
        // Guard anti-stuck (sama dengan skip_attribute).
        let mut last_pos = self.pos.get();
        let mut stuck = 0u32;
        loop {
            if self.pos.get() == last_pos {
                stuck += 1;
                if stuck > 5_000 {
                    if let Some(k) = cur_key.take() {
                        out.push(AttrEntry {
                            key: k,
                            value: None,
                        });
                    }
                    return out;
                }
            } else {
                stuck = 0;
                last_pos = self.pos.get();
            }
            match self.peek().clone() {
                Token::Eof => {
                    if let Some(k) = cur_key.take() {
                        out.push(AttrEntry {
                            key: k,
                            value: None,
                        });
                    }
                    return out;
                }
                Token::Star if self.peek_ahead(1) == &Token::RParen => {
                    self.advance(); // `*`
                    self.advance(); // `)`
                    if let Some(k) = cur_key.take() {
                        out.push(AttrEntry {
                            key: k,
                            value: None,
                        });
                    }
                    depth -= 1;
                    if depth == 0 {
                        return out;
                    }
                }
                Token::LParen if self.peek_ahead(1) == &Token::Star => {
                    depth += 1;
                    self.advance(); // `(` — `*` berikutnya jatuh ke default
                }
                Token::Ident(k) => {
                    // Nama atribut. Key sebelumnya tanpa nilai → push dulu.
                    if let Some(prev) = cur_key.take() {
                        out.push(AttrEntry {
                            key: prev,
                            value: None,
                        });
                    }
                    cur_key = Some(k);
                    self.advance();
                }
                // `=` = BlockingAssign (Eq di lexer adalah `==`).
                Token::Eq | Token::BlockingAssign => {
                    self.advance();
                    // Nilai opsional setelah `=`.
                    let val = match self.peek().clone() {
                        Token::StringLit(s) => Some(s.as_str().to_string()),
                        Token::Number { value, .. } | Token::RealNum(value) => {
                            Some(value.as_str().to_string())
                        }
                        Token::Ident(v) => Some(v.as_str().to_string()),
                        _ => None,
                    };
                    if let Some(k) = cur_key.take() {
                        out.push(AttrEntry { key: k, value: val });
                    }
                }
                Token::Comma => {
                    if let Some(k) = cur_key.take() {
                        out.push(AttrEntry {
                            key: k,
                            value: None,
                        });
                    }
                    self.advance();
                }
                _ => self.advance(),
            }
        }
    }

    pub(crate) fn skip_attribute(&mut self) {
        // Called when peek = `(*` — caller hasn't advanced past `(` yet.
        // Advance past `(`, then track depth for nested `(*...*)`.
        let mut depth = 1u32;
        self.advance(); // consume the initial `(`
        let mut _last_pos = self.pos.get();
        let mut _stuck = 0u32;
        loop {
            if self.pos.get() == _last_pos {
                _stuck += 1;
                if _stuck > 5_000 {
                    return; // emergency exit: stuck in skip_attribute
                }
            } else {
                _stuck = 0;
                _last_pos = self.pos.get();
            }
            match self.peek() {
                Token::Eof => return,
                _ => {
                    if self.peek() == &Token::Star && self.peek_ahead(1) == &Token::RParen {
                        self.advance(); // `*`
                        self.advance(); // `)`
                        depth -= 1;
                        if depth == 0 {
                            return;
                        }
                    } else if self.peek() == &Token::LParen && self.peek_ahead(1) == &Token::Star {
                        depth += 1;
                        self.advance(); // `(`
                    } else {
                        self.advance();
                    }
                }
            }
        }
    }
}
