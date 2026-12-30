use super::*;

impl Parser {
    pub fn parse_design(&mut self) -> Result<Design, SimError> {
        // PARSER-11 bug fix: `Token::Error` dari lexer (mis. karakter
        // non-ASCII/Unicode di luar string/komentar, base literal salah)
        // SELAMA ini di-skip parser → `reg café` diterima diam-diam sebagai
        // `reg caf` + token error yang dibuang (sim berjalan dgn ident
        // terpotong). Identifier SV hanya ASCII [a-zA-Z_][a-zA-Z0-9_$]* —
        // token error harus membuat parse GAGAL, bukan diabaikan.
        for (i, (tok, line, col)) in self.tokens.iter().enumerate() {
            // BUG FIX (PARSER-11): token `Token::Error` dari lexer (karakter
            // non-ASCII di luar string/komentar, base literal salah) SELAMA ini
            // di-skip parser → `reg café` diterima diam-diam sebagai `reg caf`
            // + token error dibuang (sim jalan dgn ident terpotong). Identifier
            // SV hanya ASCII — token error harus membuat parse GAGAL. pos di-set
            // ke token error agar lokasi source snippet benar.
            let _ = (line, col);
            if let Token::Error(msg) = tok {
                self.pos.set(i);
                return Err(self.err_with_code(DiagCode::InvalidSyntax, format!(
                    "lexical error: {} (SV identifier hanya ASCII; karakter non-ASCII harus di dalam string/komentar)",
                    msg
                )));
            }
        }
        self.class_names.clear();
        self.class_names.insert(Symbol::intern("process"));
        self.class_names.insert(Symbol::intern("uvm_object"));
        self.class_names.insert(Symbol::intern("uvm_component"));
        self.class_names.insert(Symbol::intern("uvm_sequence_item"));
        self.class_names.insert(Symbol::intern("uvm_sequence"));
        self.class_names.insert(Symbol::intern("uvm_sequencer"));
        self.class_names.insert(Symbol::intern("uvm_driver"));
        self.class_names.insert(Symbol::intern("uvm_monitor"));
        self.class_names.insert(Symbol::intern("uvm_scoreboard"));
        self.class_names.insert(Symbol::intern("uvm_analysis_port"));
        self.class_names.insert(Symbol::intern("uvm_analysis_imp"));
        self.class_names.insert(Symbol::intern("uvm_test"));
        self.class_names.insert(Symbol::intern("uvm_config_db"));
        self.class_names.insert(Symbol::intern("uvm_report_object"));
        self.class_names.insert(Symbol::intern("uvm_factory"));
        self.class_names.insert(Symbol::intern("uvm_resource_db"));
        // Re-seed nama class & typedef GLOBAL (lintas file) yang di-clear di
        // atas. Tanpa ini, `ClassType var;` dari file lain (mis. class UVM di
        // file terpisah) salah di-parse sebagai instance module.
        self.class_names
            .extend(self.global_class_names.iter().copied());
        self.typedef_names
            .extend(self.global_typedef_names.iter().copied());
        let mut modules = Vec::with_capacity(64);
        let mut classes = Vec::with_capacity(32);
        let mut packages = Vec::with_capacity(16);
        let mut interfaces = Vec::with_capacity(16);
        let mut unit_imports = Vec::new();
        let mut unit_funcs: Vec<FunctionDecl> = Vec::new();
        let mut unit_tasks: Vec<TaskDecl> = Vec::new();
        let mut unit_typedefs: Vec<TypedefDecl> = Vec::new();
        let mut unit_params: Vec<ParamDecl> = Vec::new();
        // LANG-41: item compilation-unit scope (nettype/checker/let/sequence/
        // property) — di-seed ke setiap module oleh elaborator.
        let mut unit_items: Vec<ModuleItem> = Vec::new();
        let mut binds = Vec::new();
        let mut clocking_blocks = Vec::new();
        let mut configs = Vec::new();
        let mut udp_defs = Vec::new();
        // Reset safety counters for this parse_design() call
        self.parse_steps = 0;
        self.peek_count.set(0);
        // First pass: collect all class names — with error recovery
        // If parsing fails, error is saved and we skip to next construct
        let saved_pos = self.pos.get();
        let mut _last_pos = self.pos.get();
        let mut _stuck = 0u32;
        while self.peek() != &Token::Eof {
            // Step limit guard: prevent infinite loops
            if self.parse_steps > self.step_limit() {
                return Err(self.err_with_code(
                    DiagCode::InvalidSyntax,
                    "parser exceeded maximum step limit (possible infinite loop)",
                ));
            }
            // Stuck detection: if pos hasn't changed for too many iterations, abort
            if self.pos.get() == _last_pos {
                _stuck += 1;
                if _stuck > 10_000 {
                    let line = self.peek_line();
                    let col = self.peek_col();
                    self.push_warning_at(
                        "parser stuck (no progress) during class discovery pass — skipping"
                            .to_string(),
                        line,
                        col,
                    );
                    break;
                }
            } else {
                _stuck = 0;
                _last_pos = self.pos.get();
            }
            if self.peek() == &Token::Class {
                match self.parse_class_fast() {
                    Ok(_) => {}
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        self.skip_to_next_top_level();
                        continue;
                    }
                }
            } else if self.peek() == &Token::Module {
                match self.parse_module_fast() {
                    Ok(_) => {}
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        self.skip_to_next_top_level();
                        continue;
                    }
                }
            } else if self.peek() == &Token::Interface {
                // skip interface in first pass (no class deps needed)
                match self.parse_interface_fast() {
                    Ok(_) => {}
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        self.skip_to_next_top_level();
                        continue;
                    }
                }
            } else if self.peek() == &Token::Program {
                // skip program in first pass
                match self.parse_program_fast() {
                    Ok(_) => {}
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        self.skip_to_next_top_level();
                        continue;
                    }
                }
            } else if self.peek() == &Token::Package {
                // Skip package in first pass — full parse only in pass 2
                self.advance(); // consume 'package'
                let _ = self.expect_ident();
                // Skip to endpackage or EOF
                while self.peek() != &Token::EndPackage && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::EndPackage {
                    self.advance();
                    // Consume optional 'endpackage : name'
                    if self.peek() == &Token::Colon {
                        self.advance();
                        if matches!(self.peek(), Token::Ident(_)) {
                            self.advance();
                        }
                    }
                }
            } else if self.peek() == &Token::Import {
                // Skip import statements in first pass
                self.advance();
                while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::Semi {
                    self.advance();
                }
            } else if self.peek() == &Token::Constraint {
                // Eksternal constraint `constraint C::name { ... }` di level
                // top (bukan dalam class body) — IEEE 1800 §18.4. Skip bersih
                // di first pass (sebelumnya jatuh ke warning "skipping top-level
                // construct" → skip_to_next_top_level bisa salah lompat).
                self.advance(); // 'constraint'
                while matches!(self.peek(), Token::Ident(_) | Token::Scope | Token::Hash) {
                    self.advance();
                }
                match self.peek() {
                    Token::LBrace => {
                        self.advance(); // '{'
                        let mut depth = 1i32;
                        while depth > 0 && self.peek() != &Token::Eof {
                            match self.peek() {
                                Token::LBrace => depth += 1,
                                Token::RBrace => depth -= 1,
                                _ => {}
                            }
                            self.advance();
                        }
                    }
                    Token::Semi => {
                        self.advance();
                    }
                    _ => {}
                }
            } else if self.peek() == &Token::LParen && self.peek_ahead(1) == &Token::Star {
                // Skip (* ... *) attributes
                self.skip_attribute();
            } else if self.peek() == &Token::Virtual && self.peek_ahead(1) == &Token::Class {
                self.advance(); // consume virtual
                self.current_class_is_virtual = true; // LANG-57
                match self.parse_class_fast() {
                    Ok(_) => {}
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        self.skip_to_next_top_level();
                        continue;
                    }
                }
            } else if self.peek() == &Token::Covergroup {
                // Skip covergroup in first pass — collect name.
                // CATATAN: first pass juga bisa push diagnostik di sini, dan
                // karena pos di-reset ke `saved_pos` sebelum second pass,
                // konstruk yang sama diparse ULANG oleh second pass yang juga
                // push → satu error dilaporkan 2× (mis. "covergroup formal
                // arguments belum didukung" pada covergroup file-scope pola
                // DV). Dedup di akhir parse_design membuang kembaran itu.
                let cg = match self.parse_covergroup() {
                    Ok(cg) => cg,
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        self.skip_to_next_top_level();
                        continue;
                    }
                };
                self.class_names.insert(cg.name);
            } else if self.peek() == &Token::Bind {
                // Skip bind in first pass
                self.advance(); // consume 'bind'
                while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::Semi {
                    self.advance();
                }
            } else if self.peek() == &Token::Defparam {
                // ELAB-09: skip defparam in first pass (diparse penuh di
                // second pass) — tanpa ini jatuh ke warning "skipping
                // top-level construct" + skip_to_next_top_level.
                self.advance();
                while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::Semi {
                    self.advance();
                }
            } else if matches!(self.peek(), Token::Parameter | Token::LocalParam) {
                // ELAB-13 (11): param $unit DIDUKUNG (design.unit_params di
                // second pass) — jangan warning "skipping top-level
                // construct". Lewati sampai `;` di pass pemindaian ini.
                self.advance();
                let mut depth = 0usize;
                while self.peek() != &Token::Eof {
                    match self.peek() {
                        Token::LParen | Token::LBrack | Token::LBrace => depth += 1,
                        Token::RParen | Token::RBrack | Token::RBrace => {
                            depth = depth.saturating_sub(1)
                        }
                        Token::Semi if depth == 0 => {
                            self.advance();
                            break;
                        }
                        _ => {}
                    }
                    self.advance();
                }
            } else if self.peek() == &Token::Clocking {
                // Skip clocking block in first pass
                self.advance(); // consume 'clocking'
                while self.peek() != &Token::EndClocking && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::EndClocking {
                    self.advance();
                }
            } else if self.peek() == &Token::Config {
                // Skip config in first pass
                self.advance(); // consume 'config'
                while self.peek() != &Token::EndConfig && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::EndConfig {
                    self.advance();
                }
            } else if self.peek() == &Token::Primitive {
                // Skip UDP in first pass
                self.advance(); // consume 'primitive'
                while self.peek() != &Token::EndPrimitive && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::EndPrimitive {
                    self.advance();
                }
            } else if self.peek() == &Token::Sequence || self.peek() == &Token::Property {
                // LANG-42: deklarasi SVA bernama — dua bentuk:
                //   `sequence s = body;` / `property p = body;` (ringkas),
                //   `sequence s; body endsequence` (blok).
                // Bentuk ringkas TIDAK punya endsequence — loop lama
                // (skip sampai EndSequence) menelan seluruh file.
                let is_seq = self.peek() == &Token::Sequence;
                self.advance(); // consume 'sequence'/'property'
                if matches!(self.peek(), Token::Ident(_)) {
                    self.advance(); // nama
                }
                let mut shorthand = false;
                while !matches!(self.peek(), Token::Semi | Token::Eof) {
                    if self.peek() == &Token::BlockingAssign {
                        shorthand = true;
                    }
                    self.advance();
                }
                if self.peek() == &Token::Semi {
                    self.advance();
                }
                if !shorthand {
                    loop {
                        match self.peek() {
                            Token::Eof => break,
                            Token::EndSequence if is_seq => {
                                self.advance();
                                break;
                            }
                            Token::Ident(n) if !is_seq && n.as_str() == "endproperty" => {
                                self.advance();
                                break;
                            }
                            _ => {
                                self.advance();
                            }
                        }
                    }
                }
            } else if self.peek() == &Token::Checker {
                // LANG-41: checker di compilation-unit scope — body di-skip
                // di first pass (hanya mengumpulkan nama class), diparse
                // penuh di second pass.
                self.advance(); // consume 'checker'
                while self.peek() != &Token::EndChecker && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::EndChecker {
                    self.advance();
                }
            } else if self.peek() == &Token::Nettype {
                // LANG-41: `nettype` unit scope — skip sampai `;`.
                while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::Semi {
                    self.advance();
                }
            } else if self.peek() == &Token::Function {
                self.advance(); // consume 'function'
                while self.peek() != &Token::EndFunction && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::EndFunction {
                    self.advance();
                    // Consume optional 'endfunction : name'
                    if self.peek() == &Token::Colon {
                        self.advance();
                        if matches!(self.peek(), Token::Ident(_)) {
                            self.advance();
                        }
                    }
                }
            } else if self.peek() == &Token::Task {
                self.advance(); // consume 'task'
                while self.peek() != &Token::EndTask && self.peek() != &Token::Eof {
                    self.advance();
                }
                if self.peek() == &Token::EndTask {
                    self.advance();
                    // Consume optional 'endtask : name'
                    if self.peek() == &Token::Colon {
                        self.advance();
                        if matches!(self.peek(), Token::Ident(_)) {
                            self.advance();
                        }
                    }
                }
            } else if self.peek() == &Token::New {
                // 'new' at top level — likely from partially parsed class body
                self.advance(); // consume 'new'
                                // Skip balanced parens for new( ... )
                if self.peek() == &Token::LParen {
                    let _ = self.skip_balanced_paren_light();
                }
            } else {
                let line = self.peek_line();
                let col = self.peek_col();
                let tok = format!("{}", self.peek());
                let (_, _) = self.resolve_source_file(line);
                let summary = if tok.len() > 40 {
                    format!("{}...", &tok[..40])
                } else {
                    tok
                };

                self.push_warning_at(
                    format!("skipping top-level construct: {}", summary),
                    line,
                    col,
                );
                self.skip_to_next_top_level();
            }
        }
        // First pass done in {:?} — class_names={}, typedef_names={}
        self.pos.set(saved_pos);
        modules.clear();
        classes.clear();
        // Second pass: full parse with class names known — with error recovery
        // Jika parsing modul/class gagal, error disimpan dan lanjut ke konstruk berikutnya
        let mut _last_pos = self.pos.get();
        let mut _stuck = 0u32;
        let mut _n_module = 0u32;
        let mut _n_interface = 0u32;
        let mut _n_class = 0u32;
        let mut _n_package = 0u32;
        while self.peek() != &Token::Eof {
            // Step limit guard: prevent infinite loops
            if self.parse_steps > self.step_limit() {
                return Err(self.err_with_code(
                    DiagCode::InvalidSyntax,
                    "parser exceeded maximum step limit (possible infinite loop)",
                ));
            }
            // Stuck detection: if pos hasn't changed for too many iterations, abort
            if self.pos.get() == _last_pos {
                _stuck += 1;
                if _stuck > 10_000 {
                    let line = self.peek_line();
                    let col = self.peek_col();
                    self.push_warning_at(
                        "parser stuck (no progress) during second pass — skipping".to_string(),
                        line,
                        col,
                    );
                    break;
                }
            } else {
                _stuck = 0;
                _last_pos = self.pos.get();
            }
            let had_error = match self.peek() {
                Token::Module => {
                    _n_module += 1;
                    // LANG-42b: deklarasi SVA bersifat module-scoped.
                    let parsed = self.with_named_scope(|p| p.parse_module());
                    match parsed {
                        Ok(m) => {
                            modules.push(m);
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Interface => {
                    _n_interface += 1;
                    // LANG-42b: deklarasi SVA bersifat interface-scoped.
                    let parsed = self.with_named_scope(|p| p.parse_interface());
                    match parsed {
                        Ok(iface) => {
                            interfaces.push(iface);
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Class => {
                    _n_class += 1;
                    match self.parse_class() {
                        Ok(c) => {
                            classes.push(c);
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Package => {
                    _n_package += 1;
                    match self.parse_package_decl() {
                        Ok(p) => {
                            packages.push(p);
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Program => {
                    // LANG-42b: deklarasi SVA di program juga ter-scope.
                    let parsed = self.with_named_scope(|p| p.parse_module());
                    match parsed {
                        Ok(m) => {
                            modules.push(m);
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Import => {
                    self.advance();
                    // DPI-C import at file scope: `import "DPI-C" function ...;`
                    // — skip ke ';' (DPI body tidak dipars untuk simulasi).
                    if self.peek() == &Token::StringLit(Symbol::intern("DPI-C"))
                        || self.peek() == &Token::StringLit(Symbol::intern("DPI"))
                    {
                        while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                            self.advance();
                        }
                        self.skip_semi();
                        continue;
                    }
                    // Dukung import multi-item dipisah koma:
                    //   `import pkg::a, pkg::b;` / `import pkg::a, pkg2::b;`
                    // (pola umum DV — sejumlah top/gen pkg mengimpornya).
                    loop {
                        let pkg = match self.expect_ident() {
                            Ok(p) => p,
                            Err(e) => {
                                self.errors.push(e.to_diagnostic());
                                self.skip_to_next_top_level();
                                break;
                            }
                        };
                        if self.peek() != &Token::Scope {
                            let err = self.err_with_code(
                                DiagCode::ExpectedToken,
                                "expected '::' after package name",
                            );
                            self.errors.push(err.to_diagnostic());
                            self.skip_to_next_top_level();
                            break;
                        }
                        self.advance(); // consume ::
                        let item = if self.peek() == &Token::Star {
                            self.advance();
                            Symbol::intern("*")
                        } else {
                            match self.expect_ident() {
                                Ok(id) => id,
                                Err(e) => {
                                    self.errors.push(e.to_diagnostic());
                                    self.skip_to_next_top_level();
                                    break;
                                }
                            }
                        };
                        unit_imports.push((pkg, item));
                        if self.peek() == &Token::Comma {
                            self.advance();
                            continue;
                        }
                        break;
                    }
                    self.skip_semi();
                    false
                }
                Token::LParen if self.peek_ahead(1) == &Token::Star => {
                    self.skip_attribute();
                    false
                }
                Token::Virtual if self.peek_ahead(1) == &Token::Class => {
                    self.advance(); // consume 'virtual' so parse_class() sees 'class'
                    self.current_class_is_virtual = true; // LANG-57
                    match self.parse_class() {
                        Ok(c) => {
                            classes.push(c);
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Constraint => {
                    // External constraint definition di luar class body:
                    //   `constraint ClassName::constraint_name { ... }`
                    // (IEEE 1800 §18.4/§18.5 — body constraint yang di-deklarasikan
                    // `extern constraint` di dalam class). Body member/constraint
                    // sudah dikumpulkan saat class di-parse; eksternal hanya perlu
                    // di-parse & dibuang agar tidak desync ke konstruk berikut
                    // (sebelumnya "skipping top-level construct: constraint" → file
                    // DV seperti alert_esc_seq_item kemudian cascade error).
                    self.advance(); // 'constraint'
                                    // Header opsional: `Class::name` atau `name`.
                    while matches!(self.peek(), Token::Ident(_) | Token::Scope | Token::Hash) {
                        self.advance();
                    }
                    match self.peek() {
                        Token::LBrace => {
                            // Konsumsi `{` DULU (sama dgn arm package.rs —
                            // parse_constraint_items berterminasi di RBrace,
                            // mengharapkan peek di item pertama).
                            self.advance();
                            let _ = self.parse_constraint_items();
                            if self.peek() == &Token::RBrace {
                                self.advance();
                            }
                        }
                        Token::Semi => {
                            self.advance();
                        }
                        _ => {}
                    }
                    false
                }
                Token::Covergroup => match self.parse_covergroup() {
                    Ok(cg) => {
                        if let Some(m) = modules.first_mut() {
                            m.items.push(ModuleItem::Covergroup(cg));
                        }
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Bind => {
                    self.advance(); // consume 'bind'
                    let target = match self.expect_ident() {
                        Ok(t) => t,
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            self.skip_to_next_top_level();
                            continue;
                        }
                    };
                    match self.parse_instance() {
                        Ok(instance) => {
                            binds.push(BindDecl { target, instance });
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Clocking => match self.parse_clocking_block() {
                    Ok(cb) => {
                        clocking_blocks.push(cb);
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Export => {
                    self.advance();
                    if self.peek() == &Token::StringLit(Symbol::intern("DPI-C"))
                        || self.peek() == &Token::StringLit(Symbol::intern("DPI"))
                    {
                        match self.parse_dpi_import() {
                            Ok(_) => false,
                            Err(e) => {
                                self.errors.push(e.to_diagnostic());
                                true
                            }
                        }
                    } else {
                        match self.skip_until_semi_or_end() {
                            Ok(_) => false,
                            Err(e) => {
                                self.errors.push(e.to_diagnostic());
                                true
                            }
                        }
                    }
                }
                Token::Config => match self.parse_config_decl() {
                    Ok(cfg) => {
                        configs.push(cfg);
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Primitive => match self.parse_udp_declaration() {
                    Ok(udp) => {
                        udp_defs.push(udp);
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Function => match self.parse_function(false) {
                    Ok(func) => {
                        unit_funcs.push(func);
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Task => match self.parse_task(false) {
                    Ok(task) => {
                        unit_tasks.push(task);
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Typedef => match self.parse_typedef() {
                    Ok(td) => {
                        unit_typedefs.push(td);
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Let => {
                    // LANG-40/41: `let` di compilation-unit scope — disimpan
                    // sebagai unit item agar terlihat oleh setiap module
                    // (IEEE 1800-2017 §11.12.2).
                    match self.parse_let_decl() {
                        Ok(ld) => {
                            unit_items.push(ModuleItem::Let(ld));
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Nettype => match self.parse_nettype_decl() {
                    Ok(nt) => {
                        unit_items.push(ModuleItem::Nettype(nt));
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Checker => {
                    // LANG-42b: checker di unit scope punya scope SVA sendiri.
                    let parsed = self.with_named_scope(|p| p.parse_checker_decl());
                    match parsed {
                        Ok(cd) => {
                            unit_items.push(ModuleItem::Checker(cd));
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::Defparam => match self.parse_defparam() {
                    // ELAB-09: `defparam` di compilation-unit scope — path
                    // absolut dari top module (IEEE 1800-2017 §23.11).
                    Ok(dp) => {
                        unit_items.push(ModuleItem::DefParam(dp));
                        false
                    }
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Sequence => match self.parse_named_sva_decl(false) {
                    Ok(()) => false,
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Property => match self.parse_named_sva_decl(true) {
                    Ok(()) => false,
                    Err(e) => {
                        self.errors.push(e.to_diagnostic());
                        true
                    }
                },
                Token::Parameter | Token::LocalParam => {
                    let mut params = Vec::new();
                    match self.parse_param_list(&mut params) {
                        Ok(_) => {
                            // ELAB-13 (19): `localparam` di $unit DULU dibuang
                            // (`if !is_local`) sehingga `localparam int L = 7;`
                            // di luar module berujung E2001 "signal 'L' not
                            // found". Simpan semuanya — `ParamDecl.is_localparam`
                            // sudah membedakan (elaborator memakai nama/default
                            // saja, jadi localparam aman diperlakukan sama).
                            unit_params.extend(params);
                            // `parse_param_list` tidak mengonsumsi `;` —
                            // tanpa ini token `;` jatuh ke warning E1005
                            // "skipping top-level construct: Semi".
                            self.skip_semi();
                            false
                        }
                        Err(e) => {
                            self.errors.push(e.to_diagnostic());
                            true
                        }
                    }
                }
                Token::New => {
                    // 'new' at top level — skip past it and balanced parens
                    self.advance();
                    if self.peek() == &Token::LParen {
                        let _ = self.skip_balanced_paren_light();
                    }
                    false
                }
                Token::RBrace => {
                    // Stray '}' at top level — skip it
                    self.advance();
                    false
                }
                _ => {
                    // Error recovery: cek apakah ini deklarasi di luar module
                    if matches!(
                        self.peek(),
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
                            | Token::Enum
                            | Token::Struct
                            | Token::Union
                            | Token::Assign
                            | Token::For
                    ) {
                        // File bebas-module (fragmen `include, mis.
                        // `tb__xbar_connect.sv` / formal `mem.sv`): deklarasi
                        // level-unit = body module implisit. Bungkus sisa token
                        // ke module sintetik agar tidak error "declaration
                        // outside of module" (fragmen ini memang untuk di-
                        // include, bukan kompilasi mandiri).
                        let mod_name = self.implicit_unit_module_name();
                        if let Some(m) = self.parse_implicit_unit_module(mod_name) {
                            modules.push(m);
                        }
                    } else {
                        let line = self.peek_line();
                        let col = self.peek_col();
                        let tok = self.peek().clone();
                        let tok_str = format!("{}", tok);
                        let (_, _) = self.resolve_source_file(line);
                        let summary = if tok_str.len() > 40 {
                            format!("{}...", &tok_str[..40])
                        } else {
                            tok_str
                        };

                        self.push_warning_at(
                            format!("skipping top-level construct: {}", summary),
                            line,
                            col,
                        );
                        self.skip_to_next_top_level();
                    }
                    false
                }
            };
            // Skip past error boundary jika error terjadi
            if had_error {
                self.skip_to_next_top_level();
            }
        }
        // Second pass done in {:?}
        // ── Dedup diagnostik dua-pass (BUG #1) ──
        // Pass-1 (pengumpulan nama class/covergroup/module) dan pass-2 (parse
        // penuh) mem-parse konstruk yang SAMA: pass-1 mendorong error lalu
        // `pos` di-reset ke `saved_pos` → pass-2 mendorong error yang identik
        // (covergroup file-scope pola OpenTitan `*_cov.sv`: satu masalah nyata
        // terlapor 2-3×). Buang kembaran: kunci = level + kode + pesan +
        // lokasi (source_snippet file:line:col, fallback span). Diagnostik di
        // lokasi berbeda TETAP dipertahankan walau pesannya identik.
        if self.errors.len() > 1 {
            let mut seen = std::collections::HashSet::with_capacity(self.errors.len());
            self.errors.retain(|d| {
                let (file, line, col) = if let Some(ss) = &d.source_snippet {
                    (ss.file.clone(), ss.line, ss.col)
                } else if let Some(sp) = d.spans.first() {
                    (
                        sp.file.as_str().to_string(),
                        sp.start as usize,
                        sp.end as usize,
                    )
                } else {
                    (String::new(), 0usize, 0usize)
                };
                seen.insert((
                    d.level,
                    d.code.as_str(),
                    d.message.to_string(),
                    file,
                    line,
                    col,
                ))
            });
        }
        // Fragment-mode downgrade: files with NO module/interface/class/package
        // (DV/formal include snippets like compare_helper.sv, rv32zba_instr.sv)
        // produce parse errors inside an implicit module wrapper; these are NOT
        // real project errors — the file is meant to be `include-d, not compiled
        // standalone. Downgrade all error-level diagnostics to warnings so they
        // don't count towards simulation readiness (gate counts is_error only).
        let has_real_constructs = modules
            .iter()
            .any(|m| !m.name.as_str().starts_with("__unit__"))
            || !interfaces.is_empty()
            || !classes.is_empty()
            || !packages.is_empty();
        // Downgrade FRAGMENT hanya utk source yang memang TIDAK MENULIS konstruk
        // top-level. File dgn `module`/`interface`/`class`/`package` tapi GAGAL
        // parse (tak satupun masuk `modules` → terbungkus `__unit__`) adalah
        // error NYATA: tanpa guard ini semua error-nya jadi
        // `warning[Exxxx]: fragment: ...` — menyesatkan (file jelas punya
        // module dilabeli "fragment", severity salah utk kode E*) dan gate
        // kesiapan sim menghitung is_error saja → design gagal parse dianggap
        // siap sim.
        let source_writes_construct = self.source_lines.iter().any(|l| {
            let t = l.trim_start();
            ["module", "interface", "class", "package"]
                .iter()
                .any(|kw| {
                    t.strip_prefix(kw).is_some_and(|r| {
                        r.starts_with(char::is_whitespace)
                            || r.starts_with('#')
                            || r.starts_with('(')
                    })
                })
        });
        if !has_real_constructs && !source_writes_construct && !self.errors.is_empty() {
            for diag in self.errors.iter_mut() {
                if diag.level == DiagLevel::Error {
                    diag.level = DiagLevel::Warning;
                    diag.message = format!("fragment: {}", diag.message).into();
                }
            }
        }
        Ok(Design {
            modules,
            classes,
            packages,
            interfaces,
            binds,
            clocking_blocks,
            configs,
            udp_defs,
            top_module: None,
            unit_imports,
            unit_decls: Vec::new(),
            unit_funcs,
            unit_tasks,
            unit_typedefs,
            unit_params,
            unit_items,
            // F84: `timescale global` = satuan TERHALUS di design (basis tick
            // elaborator). Nilai per-module tetap menempel di tiap `Module`;
            // yang di sini cuma penentu basis. Mengambil TERAKHIR (seperti
            // `Preprocessor::timescale`) membuat module `1ns` ikut diskalakan
            // basis `1us` dan seluruh delay meleset 1000×.
            timescale: finest_timescale(&self.timescale_segments),
        })
    }

}
