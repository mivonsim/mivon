use super::*;

impl Parser {
    pub(crate) fn parse_module_item_body(&mut self) -> Result<Option<ModuleItem>, SimError> {
        match self.peek() {
            Token::Always | Token::AlwaysComb | Token::AlwaysFF | Token::AlwaysLatch => {
                let always = self.parse_always()?;
                Ok(Some(ModuleItem::Always(always)))
            }
            Token::Initial => {
                let initial = self.parse_initial()?;
                Ok(Some(ModuleItem::Initial(initial)))
            }
            Token::Final => {
                let final_block = self.parse_final()?;
                Ok(Some(ModuleItem::Final(final_block)))
            }
            Token::Assign => {
                let mut assigns = self.parse_assign()?;
                // `assign a=b, c=d;` → item pertama return, sisa antre.
                for extra in assigns.drain(1..) {
                    self.pending_assigns
                        .borrow_mut()
                        .push(ModuleItem::Assign(extra));
                }
                let first = assigns.into_iter().next().ok_or_else(|| {
                    self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected assignment after 'assign'",
                    )
                })?;
                Ok(Some(ModuleItem::Assign(first)))
            }
            Token::Dollar => {
                // System task call di level MODULE: `$fatal(...)`, `$error(...)`,
                // `$warning(...)` dll — body static assertion prim_assert
                // (`if (!(cond)) $fatal(2, "msg");` di generate-if). Sebelumnya
                // tidak ada arm Dollar → `$fatal(...)` jatuh ke parsing instance
                // → "expected instance name" dan modul terpotong. Tidak
                // dieksekusi engine; parse & buang (Ok(None)).
                self.parse_syscall()?;
                Ok(None)
            }
            // LANG-03 PSL: directive `default clock = posedge clk;` —
            // deklarasi clock default untuk assertion PSL (IEEE 1850).
            // Tidak ada efek runtime (klaim PSL kita selalu menyebut clock
            // eksplisit `@(posedge clk)`); parse & buang agar file PSL
            // tidak error di module body.
            Token::Default => {
                self.advance(); // 'default'
                                // `default clocking @(posedge clk); endclocking` inline —
                                // clocking default di dalam generate block (keymgr_if).
                                // `clocking` setelah `default` menandai bentuk ini.
                if self.peek() == &Token::Clocking {
                    self.advance(); // 'clocking'
                    if self.peek() == &Token::At {
                        self.advance();
                        if self.peek() == &Token::LParen {
                            self.skip_balanced_paren()?;
                        }
                    }
                    self.skip_semi();
                    if self.peek() == &Token::EndClocking {
                        self.advance();
                        if self.peek() == &Token::Colon {
                            self.advance();
                            if matches!(self.peek(), Token::Ident(_)) {
                                self.advance();
                            }
                        }
                    }
                    return Ok(None);
                }
                // `default disable iff <expr>;` — disable condition default
                // untuk assertion dalam scope ini (keymgr_if, desain formal).
                // Tanpa efek runtime (assertion clocking/disable kami per-item).
                if self.peek() == &Token::Disable {
                    self.advance(); // 'disable'
                                    // `iff` di-lex sbg Ident (tanpa token khusus).
                    if matches!(self.peek(), Token::Ident(s) if s.as_str() == "iff") {
                        self.advance(); // 'iff'
                    }
                    // Skip ekspresi balance-aware: kurung/bracket/brace bisa
                    // memuat `;` di dalamnya (jangan berhenti di situ).
                    while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                        match self.peek() {
                            Token::LParen | Token::LBrack | Token::LBrace => {
                                let open = self.peek().clone();
                                self.advance();
                                let close = match open {
                                    Token::LParen => Token::RParen,
                                    Token::LBrack => Token::RBrack,
                                    _ => Token::RBrace,
                                };
                                let mut depth = 1usize;
                                while depth > 0 && self.peek() != &Token::Eof {
                                    if self.peek() == &open {
                                        depth += 1;
                                    } else if self.peek() == &close {
                                        depth -= 1;
                                    }
                                    self.advance();
                                }
                            }
                            _ => {
                                self.advance();
                            }
                        }
                    }
                    self.skip_semi();
                    return Ok(None);
                }
                // `default clock = <event>;` — skip token sampai ';'
                while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                    self.advance();
                }
                self.skip_semi();
                Ok(None)
            }
            Token::Const => {
                self.advance(); // consume 'const'
                let mut decl = self.parse_decl()?;
                for n in &mut decl.names {
                    n.is_const = true;
                }
                Ok(Some(ModuleItem::Decl(decl)))
            }
            Token::Var => {
                self.advance();
                // var followed by type or identifier
                if matches!(
                    self.peek(),
                    Token::Wire
                        | Token::Reg
                        | Token::Logic
                        | Token::Int
                        | Token::Integer
                        | Token::Bit
                        | Token::Byte
                        | Token::Shortint
                        | Token::Longint
                        | Token::Time
                        | Token::String
                        | Token::Real
                        | Token::WReal
                        | Token::RealTime
                        | Token::Enum
                        | Token::Struct
                        | Token::Union
                ) {
                    Ok(Some(ModuleItem::Decl(self.parse_decl()?)))
                } else if let Token::Ident(_) = self.peek() {
                    // Implicit var with type inference (treated as logic)
                    let vline = self.peek_line();
                    let vcol = self.peek_col();
                    let vname = self.expect_ident()?;
                    let names = vec![DeclVar {
                        name: vname,
                        line: vline,
                        col: vcol,
                        range: None,
                        expr_range: None,
                        array_range: None,
                        array_size_expr: None,
                        extra_unpacked_dims: vec![],
                        extra_packed_dims: vec![],
                        is_dynamic: false,
                        is_queue: false,
                        is_associative: false,
                        assoc_key_type: None,
                        is_rand: false,
                        is_const: false,
                        is_static: false,
                        expr: None,
                    }];
                    self.skip_semi();
                    Ok(Some(ModuleItem::Decl(Decl {
                        dtype: DataType::Logic,
                        kind: DeclKind::Logic,
                        names,
                    })))
                } else {
                    Ok(None)
                }
            }
            Token::Wire
            | Token::Reg
            | Token::Logic
            | Token::Int
            | Token::Integer
            | Token::Bit
            | Token::Byte
            | Token::Shortint
            | Token::Longint
            | Token::Time
            | Token::String
            | Token::Real
            | Token::WReal
            | Token::RealTime
            | Token::Mailbox
            | Token::Semaphore
            | Token::Enum
            | Token::Struct
            | Token::Union
            | Token::Wand
            | Token::Wor
            | Token::Tri
            | Token::Tri0
            | Token::Tri1
            | Token::TriAnd
            | Token::TriOr
            | Token::Supply0
            | Token::Supply1 => {
                let decl = self.parse_decl()?;
                Ok(Some(ModuleItem::Decl(decl)))
            }
            Token::Bind => {
                // `bind target instance` di level module — verification-only,
                // parse & buang (engine tidak menelusuri bind; instance bind
                // di-materialisasi tools lain). Tanpa arm ini `bind` jatuh ke
                // fallback Ident → "expected instance name" dan modul terpotong.
                self.advance(); // 'bind'
                let _target = self.expect_ident()?;
                // Parse instance lalu buang. Instance bisa parametrik `#(...)`.
                let _ = self.parse_instance();
                self.skip_semi();
                Ok(None)
            }
            Token::Defparam => {
                // ELAB-09: `defparam` di module body — path relatif scope
                // module (atau absolut dari top). Disimpan sebagai item;
                // elaborator menerapkan saat flatten.
                let dp = self.parse_defparam()?;
                Ok(Some(ModuleItem::DefParam(dp)))
            }
            Token::Assert | Token::Assume | Token::Cover | Token::Restrict | Token::Expect => {
                // Concurrent assertion SVA module-level. Bentuk BOOLEAN
                // `assert property (@(posedge clk) expr)` di-parse penuh menjadi
                // ModuleItem::PropertyAssert (LANG-04/11/12/13) — elaborator
                // mengubahnya jadi always block ber-clock. Body yang mengandung
                // operator temporal (`##`, `|->`, `[*]`, `until`, dll) membuat
                // parse gagal → rollback pos + skip_assert_item (perilaku lama,
                // modul tetap utuh — assertion kompleks tidak di-elaborasi).
                let save_pos = self.pos.get();
                let save_errs = self.errors.len();
                let save_steps = self.parse_steps;
                let save_peek = self.peek_count.get();
                let (assert_line, assert_col) = self
                    .tokens
                    .get(save_pos)
                    .map(|(_, l, c)| (*l, *c))
                    .unwrap_or((0, 0));
                match self.parse_immediate_assertion() {
                    Ok(stmt) => Ok(Some(ModuleItem::PropertyAssert(Box::new(stmt)))),
                    Err(reason) => {
                        // Ambil pesan saja (tanpa prefix file:line:col) — posisi
                        // sudah dibawa span warning di bawah.
                        let reason_text = match &reason {
                            SimError::Diagnostic(d) => d.message.to_string(),
                            other => other.to_string(),
                        };
                        // Rollback: kembalikan posisi token + hapus error parsing
                        // yang ditambahkan oleh percobaan, lalu skip penuh.
                        self.pos.set(save_pos);
                        self.errors.truncate(save_errs);
                        self.parse_steps = save_steps;
                        self.peek_count.set(save_peek);
                        // Jangan buang diam-diam: assertion yang di-skip harus
                        // terlihat di diagnostik, kalau tidak user mengira
                        // assertion-nya aktif padahal tidak pernah disimulasikan.
                        self.push_warning_code_at(
                            DiagCode::UnsupportedAssertion,
                            format!("assertion skipped, not simulated: {}", reason_text),
                            assert_line,
                            assert_col,
                        );
                        self.skip_assert_item();
                        Ok(None)
                    }
                }
            }
            Token::Ident(name) => {
                // Macro NON-EXPAND di module body: bare `Ident(` (identifier
                // langsung diikuti `(`) di level module item TIDAK pernah instance
                // valid (instance = `Type instname (...)` — DUA ident). Ini selalu
                // macro/function call: prim_assert `ASSERT_KNOWN(...)`, DV uptake
                // `DV_FCOV_INSTANTIATE_CG(...)`, dll. Macro TIDAK terdefinisi di
                // preprocessor per-file (RTL OpenTitan meng-include global via
                // fusesoc). Buang utuh — makro assertion/verification tidak
                // dipakai engine simulasi. Tanpa ini parser mengira instance →
                // "expected instance name" & modul terpotong.
                if matches!(self.peek_ahead(1), Token::LParen)
                    && !self.class_names.contains(name)
                    && !self.typedef_names.contains(name)
                    && !self.module_type_params.contains(name)
                {
                    self.advance(); // ident macro-call
                    let mut depth = 0i64;
                    loop {
                        match self.peek() {
                            Token::Eof => break,
                            Token::LParen => {
                                depth += 1;
                                self.advance();
                            }
                            Token::RParen => {
                                depth -= 1;
                                self.advance();
                                if depth <= 0 {
                                    break;
                                }
                            }
                            _ => self.advance(),
                        }
                    }
                    return Ok(None);
                }
                // Bentuk berlabel: `SigintCheck0_A: assert property (...) else ...`
                // (dihasilkan macro `ASSERT`). LABEL TIDAK MEMBUANG assertion:
                // label di-consume lalu body assertion di-parse penuh sama
                // seperti bentuk tanpa label — elaborator (LANG-04) mengubahnya
                // jadi always block ber-clock, engine men-track attempts.
                // Bila body memakai konstruk yang belum bisa di-parse
                // (operator PSL dll), rollback ke posisi label + skip penuh
                // (perilaku lama dipertahankan sebagai fallback).
                if matches!(self.peek_ahead(1), Token::Colon)
                    && matches!(
                        self.peek_ahead(2),
                        Token::Assert
                            | Token::Assume
                            | Token::Cover
                            | Token::Restrict
                            | Token::Expect
                            | Token::Property
                    )
                {
                    let save_pos = self.pos.get();
                    let save_errs = self.errors.len();
                    let save_steps = self.parse_steps;
                    let save_peek = self.peek_count.get();
                    self.advance(); // label
                    self.advance(); // ':'
                    match self.parse_immediate_assertion() {
                        Ok(stmt) => return Ok(Some(ModuleItem::PropertyAssert(Box::new(stmt)))),
                        Err(reason) => {
                            // Rollback: kembalikan posisi token + hapus error
                            // parsing yang ditambahkan, lalu skip seluruh item.
                            self.pos.set(save_pos);
                            self.errors.truncate(save_errs);
                            self.parse_steps = save_steps;
                            self.peek_count.set(save_peek);
                            // `label: assert ...` yang tak bisa diparse TIDAK
                            // boleh hilang senyap. Di generate block jalur ini
                            // dulu ditelan skip_until_semi_or_end (tanpa diag).
                            // Bentuk `label: property ...` BUKAN assertion:
                            // di level module deklarasinya masih ter-parse via
                            // retry (loop module advance 1 token lalu arm
                            // Token::Property); di generate block deklarasi itu
                            // SUDAH rusak sebelum perubahan ini (pre-existing).
                            if matches!(
                                self.peek_ahead(2),
                                Token::Assert
                                    | Token::Assume
                                    | Token::Cover
                                    | Token::Restrict
                                    | Token::Expect
                            ) {
                                let (a_line, a_col) = self
                                    .tokens
                                    .get(save_pos + 2)
                                    .map(|(_, l, c)| (*l, *c))
                                    .unwrap_or((0, 0));
                                let reason_text = match &reason {
                                    SimError::Diagnostic(d) => d.message.to_string(),
                                    other => other.to_string(),
                                };
                                self.push_warning_code_at(
                                    DiagCode::UnsupportedAssertion,
                                    format!("assertion skipped, not simulated: {}", reason_text),
                                    a_line,
                                    a_col,
                                );
                                // Lewati label + ':' agar skip mulai dari
                                // keyword assertion (bukan no-op di label).
                                self.advance();
                                self.advance();
                                self.skip_assert_item();
                                return Ok(None);
                            }
                            self.skip_assert_item();
                            return Ok(None);
                        }
                    }
                }
                if std::env::var("MIVON_DEBUG_PARSE").is_ok() && name.as_str() == "my_class" {
                    eprintln!(
                        "[DBG-PARSE] decision: name={} in_class={} in_typedef={} in_mod_type_param={} ahead1={}",
                        name,
                        self.class_names.contains(name),
                        self.typedef_names.contains(name),
                        self.module_type_params.contains(name),
                        self.peek_ahead(1)
                    );
                }
                // `chandle` adalah built-in SV type untuk C pointer (DPI).
                // Tidak ada Token::Chandle sehingga harus dicek di sini sebelum
                // mencoba parse sebagai instance.
                if *name == Symbol::intern("chandle") {
                    let decl = self.parse_decl()?;
                    return Ok(Some(ModuleItem::Decl(decl)));
                }
                if matches!(self.peek_ahead(1), Token::Ident(_))
                    && self.peek_ahead(2) == &Token::LBrack
                    && self.peek_ahead(3) == &Token::Star
                    && self.peek_ahead(4) == &Token::RBrack
                {
                    let decl = self.parse_decl()?;
                    return Ok(Some(ModuleItem::Decl(decl)));
                }
                if self.class_names.contains(name)
                    || self.typedef_names.contains(name)
                    || self.module_type_params.contains(name)
                {
                    let dtype = DataType::UserDefined(*name);
                    // User-defined type with array dimension: `Type [1:0] varname`
                    // atau `Type [N] nama, nama2`. parse_decl menangani unpacked
                    // array dgn benar; branch manual di bawah hanya untuk polos.
                    let ahead_is_lbrack = matches!(self.peek_ahead(1), Token::LBrack);
                    if ahead_is_lbrack {
                        let decl = self.parse_decl();
                        if let Ok(decl) = decl {
                            return Ok(Some(ModuleItem::Decl(decl)));
                        }
                    }
                    self.advance();
                    // Handle parameterized class: Class #(type) varname — skip type args, use base class name
                    if self.peek() == &Token::Hash {
                        self.advance();
                        self.expect(Token::LParen)?;
                        while self.peek() != &Token::RParen && self.peek() != &Token::Eof {
                            self.advance();
                        }
                        let _ = self.expect(Token::RParen);
                    }
                    let mut names = Vec::new();
                    loop {
                        if let Token::Ident(n) = self.peek() {
                            let vline = self.peek_line();
                            let vcol = self.peek_col();
                            let vname = *n;
                            self.advance();
                            // Dimensi unpacked setelah nama: queue `name[$]`,
                            // dynamic `name[]`, size `name[N]`, associative
                            // `name[int KEY]`/`name[string KEY]`.
                            let mut is_dynamic = false;
                            let mut is_queue = false;
                            let mut is_associative = false;
                            let mut assoc_key_type: Option<DataType> = None;
                            let mut array_range: Option<Range> = None;
                            let mut array_size_expr: Option<Expr> = None;
                            if self.peek() == &Token::LBrack {
                                if self.peek_ahead(1) == &Token::Dollar
                                    && self.peek_ahead(2) == &Token::RBrack
                                {
                                    // `[$]` — unbounded queue
                                    self.advance();
                                    self.advance();
                                    self.advance();
                                    is_queue = true;
                                } else if self.peek_ahead(1) == &Token::RBrack {
                                    // `[]` — dynamic array
                                    self.advance();
                                    self.advance();
                                    is_dynamic = true;
                                } else if matches!(self.peek_ahead(1), Token::String) {
                                    // `[string]` — string-key associative
                                    self.advance();
                                    self.advance();
                                    self.expect(Token::RBrack)?;
                                    is_associative = true;
                                    assoc_key_type = Some(DataType::String);
                                } else if matches!(self.peek_ahead(1), Token::Int) {
                                    // `[int]` — int-key associative
                                    self.advance();
                                    self.advance();
                                    if self.peek() == &Token::Unsigned {
                                        self.advance();
                                    }
                                    self.expect(Token::RBrack)?;
                                    is_associative = true;
                                    assoc_key_type = Some(DataType::Int);
                                } else if self.peek_bracket_has_range_colon() {
                                    // `[msb:lsb]` — fixed unpacked range dimension
                                    // (NEW): sebelumnya hanya `[N]` yang didukung,
                                    // range `[msb:lsb]` gagal "expected RBrack,
                                    // found Colon" (cva6: hpdcache_mem_resp_r_t x [1:0]).
                                    match self.parse_range() {
                                        Ok(Some(er)) => {
                                            if let (Ok(m), Ok(l)) = (
                                                const_eval_simple(&er.msb),
                                                const_eval_simple(&er.lsb),
                                            ) {
                                                array_range = Some(Range {
                                                    msb: m as usize,
                                                    lsb: l as usize,
                                                });
                                            } else {
                                                // Range non-const — simpan ukuran
                                                // (|msb-lsb|+1) sebagai size expr.
                                                array_size_expr = Some(Expr::BinaryOp {
                                                    op: BinaryOp::Add,
                                                    lhs: Box::new(Expr::BinaryOp {
                                                        op: BinaryOp::Sub,
                                                        lhs: Box::new(er.msb.clone()),
                                                        rhs: Box::new(er.lsb.clone()),
                                                    }),
                                                    rhs: Box::new(Expr::Value(Value::Decimal(1))),
                                                });
                                            }
                                        }
                                        _ => {
                                            self.advance();
                                            let _ = self.parse_expr(0);
                                            let _ = self.expect(Token::RBrack);
                                        }
                                    }
                                } else {
                                    // `[N]` — unpacked array size
                                    self.advance();
                                    let sz = self.parse_expr(0)?;
                                    self.expect(Token::RBrack)?;
                                    match const_eval_simple(&sz) {
                                        Ok(n) if n > 0 => {
                                            array_range = Some(Range {
                                                msb: (n - 1) as usize,
                                                lsb: 0,
                                            });
                                        }
                                        _ => array_size_expr = Some(sz),
                                    }
                                }
                            }
                            // Dimensi unpacked LANJUTAN `[..][..]` (F39) —
                            // user-type multi-dim (`my_type mat [2][3]`).
                            let mut extra_unpacked_dims: Vec<(Option<Range>, Option<Expr>)> =
                                Vec::new();
                            while self.peek() == &Token::LBrack {
                                // Exotik (`[$]`, `[]`, key-type) di dim lanjutan
                                // tidak didukung — blind-skip (perilaku lama).
                                let exo = matches!(
                                    self.peek_ahead(1),
                                    Token::Dollar
                                        | Token::RBrack
                                        | Token::String
                                        | Token::Int
                                        | Token::Unsigned
                                        | Token::Star
                                        | Token::Bit
                                        | Token::Logic
                                        | Token::Byte
                                        | Token::Shortint
                                        | Token::Longint
                                );
                                if exo {
                                    self.skip_extra_unpacked_dims();
                                    break;
                                }
                                if self.peek_bracket_has_range_colon()
                                    || self.peek_ahead(1) == &Token::Colon
                                {
                                    // `parse_range` mengkonsumsi `[msb:lsb]`
                                    // sendiri — jangan advance `[` lebih dulu.
                                    match self.parse_range() {
                                        Ok(Some(er)) => {
                                            if let (Ok(m), Ok(l)) = (
                                                const_eval_simple(&er.msb),
                                                const_eval_simple(&er.lsb),
                                            ) {
                                                extra_unpacked_dims.push((
                                                    Some(Range {
                                                        msb: m as usize,
                                                        lsb: l as usize,
                                                    }),
                                                    None,
                                                ));
                                            } else {
                                                let sz_expr = Expr::TernaryOp {
                                                    cond: Box::new(Expr::BinaryOp {
                                                        op: BinaryOp::Ge,
                                                        lhs: Box::new(er.msb.clone()),
                                                        rhs: Box::new(er.lsb.clone()),
                                                    }),
                                                    true_expr: Box::new(Expr::BinaryOp {
                                                        op: BinaryOp::Add,
                                                        lhs: Box::new(Expr::BinaryOp {
                                                            op: BinaryOp::Sub,
                                                            lhs: Box::new(er.msb.clone()),
                                                            rhs: Box::new(er.lsb.clone()),
                                                        }),
                                                        rhs: Box::new(Expr::Value(Value::Decimal(
                                                            1,
                                                        ))),
                                                    }),
                                                    false_expr: Box::new(Expr::BinaryOp {
                                                        op: BinaryOp::Add,
                                                        lhs: Box::new(Expr::BinaryOp {
                                                            op: BinaryOp::Sub,
                                                            lhs: Box::new(er.lsb.clone()),
                                                            rhs: Box::new(er.msb.clone()),
                                                        }),
                                                        rhs: Box::new(Expr::Value(Value::Decimal(
                                                            1,
                                                        ))),
                                                    }),
                                                };
                                                extra_unpacked_dims.push((None, Some(sz_expr)));
                                            }
                                        }
                                        Ok(None) | Err(_) => {
                                            self.skip_extra_unpacked_dims();
                                            break;
                                        }
                                    }
                                } else {
                                    // `[N]` size-expr
                                    self.advance(); // '['
                                    match self.parse_expr(0) {
                                        Ok(sz) => {
                                            let _ = self.expect(Token::RBrack);
                                            match const_eval_simple(&sz) {
                                                Ok(n) if n > 0 => {
                                                    extra_unpacked_dims.push((
                                                        Some(Range {
                                                            msb: (n - 1) as usize,
                                                            lsb: 0,
                                                        }),
                                                        None,
                                                    ));
                                                }
                                                _ => {
                                                    extra_unpacked_dims.push((None, Some(sz)));
                                                }
                                            }
                                        }
                                        Err(_) => {
                                            self.skip_extra_unpacked_dims();
                                            break;
                                        }
                                    }
                                }
                            }
                            names.push(DeclVar {
                                name: vname,
                                line: vline,
                                col: vcol,
                                range: None,
                                expr_range: None,
                                array_range,
                                array_size_expr,
                                extra_unpacked_dims: extra_unpacked_dims.clone(),
                                extra_packed_dims: vec![],
                                is_dynamic,
                                is_queue,
                                is_associative,
                                assoc_key_type,
                                is_rand: false,
                                is_const: false,
                                is_static: false,
                                expr: None,
                            });
                        } else {
                            if self.peek() == &Token::BlockingAssign {
                                // = new() or = expr — skip and continue to skip_semi
                                self.skip_semi();
                                return Ok(Some(ModuleItem::Decl(Decl {
                                    dtype,
                                    kind: DeclKind::Logic,
                                    names,
                                })));
                            }
                            break;
                        }
                        if self.peek() == &Token::Comma {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.skip_semi();
                    Ok(Some(ModuleItem::Decl(Decl {
                        dtype,
                        kind: DeclKind::Logic,
                        names,
                    })))
                } else if self.peek_ahead(1) == &Token::Scope {
                    // Scoped type declaration: `pkg::type varname;` — parse_decl
                    // sudah mendukung `Ident :: Ident`. Contoh nyata OpenTitan:
                    // `tlul_pkg::tl_d2h_t tl_o_pre;` di body module.
                    let decl = self.parse_decl()?;
                    Ok(Some(ModuleItem::Decl(decl)))
                } else if matches!(self.peek_ahead(1), Token::Ident(_))
                    || self.peek_ahead(1) == &Token::Hash
                    || self.peek_ahead(1) == &Token::LParen
                    || self.peek_ahead(1) == &Token::LBrack
                {
                    // Ambiguitas: `Type name;` / `Type name[N];` bisa berupa
                    // deklarasi variabel bertipe user-defined (typedef/class dari
                    // file lain yang belum dikenal di file ini — mis.
                    // `t_Pmpcfg_ent pmpcfg_n_in[64];`), ATAU module instance
                    // `Module inst(...)`. Karena `Type name;` (tanpa paren)
                    // jauh lebih sering di kode DV/RTL (tipe custom), coba
                    // parse_decl DULU dengan backtracking posisi. Instance
                    // module dikenali via lookahead: `(` / `#` / `[N](` yang
                    // mengikuti nama (port list / parameter instance).
                    if matches!(self.peek_ahead(1), Token::Ident(_))
                        || self.peek_ahead(1) == &Token::LBrack
                    {
                        // Deteksi instance: scan maju dari token setelah `name`
                        // untuk `(`/`#` sebelum `;`/`,` pada depth bracket 0.
                        // Contoh instance: `mod u(.clk(clk));`, `mod u[3:0](...);`,
                        // `mod #(.P(1)) u(...);`. Contoh deklarasi (bukan
                        // instance): `Type arr[64];`, `Type a, b;`.
                        let mut is_instance = false;
                        let mut depth = 0i32;
                        let mut i = 2usize;
                        while i < 24 {
                            match self.peek_ahead(i) {
                                Token::LParen | Token::Hash if depth == 0 => {
                                    is_instance = true;
                                    break;
                                }
                                Token::LBrack => depth += 1,
                                Token::RBrack => depth = depth.saturating_sub(1),
                                Token::Semi | Token::Comma if depth == 0 => break,
                                Token::Eof => break,
                                _ => {}
                            }
                            i += 1;
                        }
                        if !is_instance {
                            let saved = self.pos.get();
                            if let Ok(decl) = self.parse_decl() {
                                return Ok(Some(ModuleItem::Decl(decl)));
                            }
                            self.pos.set(saved);
                        }
                    }
                    let instance = self.parse_instance()?;
                    Ok(Some(ModuleItem::Instance(instance)))
                } else if self.peek_ahead(1) == &Token::Colon {
                    let _ = self.skip_until_semi_or_end();
                    Ok(None)
                } else if self.peek_ahead(1) == &Token::BlockingAssign
                    || self.peek_ahead(1) == &Token::NonBlockingAssign
                    || self.peek_ahead(1) == &Token::Semi
                {
                    // Treat as implicit wire/reg declaration: `name;` or `name <= expr;` or `name = expr;`
                    let vline = self.peek_line();
                    let vcol = self.peek_col();
                    let vname = self.expect_ident()?;
                    let expr = if matches!(
                        self.peek(),
                        &Token::BlockingAssign | &Token::NonBlockingAssign
                    ) {
                        self.advance();
                        self.parse_expr(0).ok()
                    } else {
                        None
                    };
                    self.skip_semi();
                    let names = vec![DeclVar {
                        name: vname,
                        line: vline,
                        col: vcol,
                        range: None,
                        expr_range: None,
                        array_range: None,
                        array_size_expr: None,
                        extra_unpacked_dims: vec![],
                        extra_packed_dims: vec![],
                        is_dynamic: false,
                        is_queue: false,
                        is_associative: false,
                        assoc_key_type: None,
                        is_rand: false,
                        is_const: false,
                        is_static: false,
                        expr,
                    }];
                    Ok(Some(ModuleItem::Decl(Decl {
                        dtype: DataType::Logic,
                        kind: DeclKind::Wire,
                        names,
                    })))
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
                        format!("skipping unknown construct: {}", summary),
                        line,
                        col,
                    );
                    let _ = self.skip_until_semi_or_end();
                    Ok(None)
                }
            }
            Token::Property => {
                // LANG-42: `property name[(formals)] [@(clk)] body endproperty`
                // — didaftarkan agar `assert property (... name)` ter-resolve.
                self.parse_named_sva_decl(true)?;
                Ok(None)
            }
            Token::Sequence => {
                // LANG-42: `sequence name[(formals)] body endsequence`.
                self.parse_named_sva_decl(false)?;
                Ok(None)
            }
            Token::For | Token::If | Token::Case | Token::CaseX | Token::CaseZ => {
                let gen_item = self.parse_generate_item()?;
                Ok(Some(ModuleItem::Generate(GenerateBlock {
                    items: vec![gen_item],
                })))
            }
            Token::Generate => {
                let gen = self.parse_generate_block()?;
                Ok(Some(ModuleItem::Generate(gen)))
            }
            Token::GenVar => {
                let _ = self.skip_until_semi_or_end();
                Ok(None)
            }
            Token::Let => {
                // LANG-40: `let name[(params)] = expr;` (IEEE 1800-2017 §11.12.2).
                let ld = self.parse_let_decl()?;
                Ok(Some(ModuleItem::Let(ld)))
            }
            Token::Checker => {
                // LANG-10/41: `checker name (ports); items endchecker` —
                // deklarasi checker (module scope & compilation-unit scope).
                let cd = self.with_named_scope(|p| p.parse_checker_decl())?;
                Ok(Some(ModuleItem::Checker(cd)))
            }
            Token::Alias => {
                // LANG-08: `alias a = b = c;` (IEEE 1800-2017 §10.9) — semua
                // net dalam satu rantai jadi satu jaringan (short). Rantai
                // disimpan sebagai pasangan berurutan (a=b, b=c) agar
                // elaborator bisa menyatukan grup via union-find.
                self.advance(); // consume 'alias'
                let mut pairs: Vec<(Expr, Expr)> = Vec::new();
                let mut lhs = self.parse_primary_expr()?;
                while self.peek() == &Token::BlockingAssign {
                    self.advance();
                    let rhs = self.parse_primary_expr()?;
                    pairs.push((lhs.clone(), rhs.clone()));
                    lhs = rhs;
                }
                self.skip_semi();
                Ok(Some(ModuleItem::NetAlias(pairs)))
            }
            Token::Nettype => {
                // LANG-08/41: `nettype <type> <name>;` (IEEE 1800-2017 §6.10).
                let nt = self.parse_nettype_decl()?;
                Ok(Some(ModuleItem::Nettype(nt)))
            }
            Token::Param | Token::Parameter | Token::LocalParam => {
                let is_localparam = self.peek() == &Token::LocalParam;
                if std::env::var("DBG_GEN").is_ok() {
                    eprintln!("[DBG-PARSER] parse_module_item_body: found Param/LocalParam, is_localparam={}, depth={}", is_localparam, self.recursion_depth);
                }
                self.advance(); // consume param/localparam/parameter
                                // Handle 'parameter type T = type_expr'
                if self.peek() == &Token::Type {
                    self.advance();
                    let pname = self.expect_ident()?;
                    let type_default = if self.peek() == &Token::BlockingAssign {
                        self.advance();
                        Some(self.parse_type_expr()?)
                    } else {
                        None
                    };
                    // Daftarkan sebagai type param module agar `T x;` diparse
                    // sebagai deklarasi (UserDefined), bukan instance `T x(...)`.
                    self.module_type_params.insert(pname);
                    self.skip_semi();
                    return Ok(Some(ModuleItem::Param(ParamDecl {
                        name: pname,
                        dtype: None,
                        range: None,
                        default: None,
                        is_localparam,
                        is_type_param: true,
                        type_default,
                        implicit_sign: None,
                    })));
                }
                let mut dtype = None;
                // ELAB-13 (11): `parameter signed P` (tanpa tipe eksplisit)
                // menyimpan tanda di sini — bukan dtype Signed(Int) — agar
                // lebar mengikuti tipe nilai default, bukan dipaksa 32 bit.
                let mut implicit_sign: Option<bool> = None;
                // Leading signed/unsigned modifier: `localparam signed int X`
                // — dulu `signed` dikonsumsi lalu `int` (bukan Ident) mem-break
                // loop nama → `localparam` hilang, `int X = ...` jadi deklarasi
                // signal dgn init runtime (probe p12k B1=253). Konsumsi
                // modifier di depan, terapkan setelah tipe di-parse.
                let mut lead_sign: Option<bool> = None;
                if matches!(self.peek(), Token::Signed | Token::Unsigned) {
                    lead_sign = Some(self.peek() == &Token::Signed);
                    self.advance();
                }
                match self.peek() {
                    Token::Integer => {
                        self.advance();
                        dtype = Some(DataType::Integer);
                    }
                    Token::Int => {
                        self.advance();
                        dtype = Some(DataType::Int);
                    }
                    Token::Reg => {
                        self.advance();
                        dtype = Some(DataType::Logic);
                    }
                    Token::Logic => {
                        self.advance();
                        dtype = Some(DataType::Logic);
                    }
                    Token::Bit => {
                        self.advance();
                        dtype = Some(DataType::Bit);
                    }
                    Token::Byte => {
                        self.advance();
                        dtype = Some(DataType::Byte);
                    }
                    Token::Shortint => {
                        self.advance();
                        dtype = Some(DataType::Shortint);
                    }
                    Token::Longint => {
                        self.advance();
                        dtype = Some(DataType::Longint);
                    }
                    Token::Time => {
                        self.advance();
                        dtype = Some(DataType::Time);
                    }
                    _ => {}
                }
                // User-defined type: ident followed by name, range, or :: (e.g. pkg::type)
                if dtype.is_none() {
                    if let Token::Ident(s) = self.peek() {
                        let ahead = self.peek_ahead(1).clone();
                        if matches!(ahead, Token::Ident(_) | Token::LBrack | Token::Scope) {
                            let s_owned = *s;
                            self.advance();
                            let mut type_name = s_owned;
                            if self.peek() == &Token::Scope {
                                self.advance();
                                let t = self.expect_ident()?;
                                type_name = Symbol::intern(&format!("{}::{}", s_owned, t));
                            }
                            dtype = Some(DataType::UserDefined(type_name));
                        }
                    }
                }
                // Trailing modifier (`int signed`, `logic unsigned`).
                let mut trail_sign: Option<bool> = None;
                if self.peek() == &Token::Signed {
                    self.advance();
                    trail_sign = Some(true);
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                    trail_sign = Some(false);
                }
                if let Some(sig) = lead_sign.or(trail_sign) {
                    match dtype.take() {
                        None => implicit_sign = Some(sig),
                        Some(dt) => {
                            if sig {
                                dtype = Some(DataType::Signed(Box::new(dt)));
                            } else {
                                // ELAB-13 (18): `int unsigned` / `byte unsigned`
                                // — `DataType` tak punya varian unsigned, jadi
                                // signedness dicatat di `implicit_sign` (dibaca
                                // `param_decl_signed`) sementara dtype tetap
                                // memberi LEBAR (int 32, byte 8). Sebelumnya
                                // `apply_sign_mod` membuang modifier ini →
                                // `parameter int unsigned PU = -1` bernilai -1.
                                dtype = Some(dt);
                                implicit_sign = Some(false);
                            }
                        }
                    }
                }
                let mut range = None;
                // Packed dimensi bertingkat: `[NumCnt-1:0][Width-1:0] name = ...`.
                // Sebelumnya hanya 1 dim yang dikonsumsi → sisa `[Width-1:0]`
                // membuat `name` tak ter-parse → "signal 'name' not found".
                // Konsumsi semua dim berturut-turut; `range` = dim terakhir
                // (lebar elemen skalar, dipakai resolusi width param/array).
                while self.peek() == &Token::LBrack {
                    self.advance();
                    let msb = self.parse_expr(0)?;
                    self.expect(Token::Colon)?;
                    let lsb = self.parse_expr(0)?;
                    self.expect(Token::RBrack)?;
                    range = Some((msb, lsb));
                }
                let mut params = Vec::new();
                loop {
                    let pk = self.peek().clone();
                    let name = match &pk {
                        Token::Ident(s) => {
                            self.advance();
                            *s
                        }
                        _ => break,
                    };
                    // Skip unpacked array dimension(s) after name:
                    // name [] / name [N] / name [msb:lsb] (multi-dimensi diperbolehkan)
                    while self.peek() == &Token::LBrack {
                        self.advance();
                        if self.peek() != &Token::RBrack {
                            self.parse_expr(0)?;
                            if self.peek() == &Token::Colon {
                                self.advance();
                                self.parse_expr(0)?;
                            }
                        }
                        self.expect(Token::RBrack)?;
                    }
                    let default = if self.peek() == &Token::BlockingAssign {
                        self.advance();
                        Some(self.parse_expr(0)?)
                    } else {
                        None
                    };
                    params.push(ParamDecl {
                        name,
                        dtype: dtype.clone(),
                        range: range.clone(),
                        default,
                        is_localparam,
                        is_type_param: false,
                        type_default: None,
                        implicit_sign,
                    });
                    if self.peek() == &Token::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.skip_semi();
                if params.is_empty() {
                    Ok(None)
                } else if params.len() == 1 {
                    Ok(Some(ModuleItem::Param(params.into_iter().next().unwrap())))
                } else {
                    Ok(Some(ModuleItem::Generate(GenerateBlock {
                        items: vec![GenerateItem::Items(
                            params.into_iter().map(ModuleItem::Param).collect(),
                        )],
                    })))
                }
            }
            Token::Virtual => {
                // LANG-56: `virtual class ... endclass` (LRM 1800-2017 §8.3 —
                // abstract class; tak bisa di-instantiate, method virtual bisa
                // di-consumes pure与其 body kosong/pure virtual). Tanpa arm ini
                // `virtual` jatuh ke jalur virtual-interface → E1002
                // "expected identifier, found class".
                if self.peek_ahead(1) == &Token::Class {
                    self.advance(); // consume 'virtual'
                    self.current_class_is_virtual = true; // LANG-57
                    let c = self.parse_class()?;
                    return Ok(Some(ModuleItem::Class(c)));
                }
                // virtual <iface_type>[.<modport>] <vif_name>;
                self.advance(); // consume 'virtual'
                let iface_type = self.expect_ident()?;
                let mut modport = None;
                if self.peek() == &Token::Dot {
                    self.advance();
                    modport = Some(self.expect_ident()?);
                }
                let vif_name = self.expect_ident()?;
                self.skip_semi();
                Ok(Some(ModuleItem::VirtualInterface {
                    iface_type,
                    modport,
                    vif_name,
                }))
            }
            Token::Function => {
                let func = self.parse_function(false)?;
                Ok(Some(ModuleItem::Func(func)))
            }
            Token::Task => {
                let task = self.parse_task(false)?;
                // Treat tasks as functions for now (the engine can handle them)
                Ok(Some(ModuleItem::Func(FunctionDecl {
                    name: task.name,
                    range: None,
                    return_type: None,
                    ports: task.ports,
                    decls: task.decls,
                    stmts: task.stmts,
                    virtual_flag: task.virtual_flag,
                    is_static: task.is_static,
                })))
            }
            Token::And | Token::Or | Token::Nand | Token::Nor | Token::Xor | Token::Xnor => {
                let gate = self.parse_gate_primitive()?;
                Ok(Some(ModuleItem::Gate(gate)))
            }
            Token::Buf | Token::NotGate => {
                let gate = self.parse_gate_primitive()?;
                Ok(Some(ModuleItem::Gate(gate)))
            }

            Token::Typedef => {
                // Check for 'typedef class' (forward declaration)
                if matches!(self.peek_ahead(1), Token::Class | Token::Virtual) {
                    self.advance(); // consume 'typedef'
                    while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                        self.advance();
                    }
                    self.skip_semi();
                    return Ok(None);
                }
                let td = self.parse_typedef()?;
                self.typedef_names.insert(td.name);
                Ok(Some(ModuleItem::Typedef(td)))
            }
            Token::Import => {
                self.advance();
                // Check for DPI-C import or export
                if self.peek() == &Token::StringLit(Symbol::intern("DPI-C"))
                    || self.peek() == &Token::StringLit(Symbol::intern("DPI"))
                {
                    let result = self.parse_dpi_import()?;
                    return Ok(Some(ModuleItem::DpiImport(result)));
                }
                let pkg = self.expect_ident()?;
                self.expect(Token::Scope)?;
                let item = if self.peek() == &Token::Star {
                    self.advance();
                    Symbol::intern("*")
                } else {
                    self.expect_ident()?
                };
                // Register imported typedef names so subsequent declarations can use them
                if let Some(tdefs) = self.package_tdefs.get(&pkg) {
                    if item == "*" {
                        for name in tdefs {
                            self.typedef_names.insert(*name);
                        }
                    } else if tdefs.contains(&item) {
                        self.typedef_names.insert(item);
                    }
                }
                self.skip_semi();
                Ok(Some(ModuleItem::Import { package: pkg, item }))
            }
            Token::Covergroup => {
                let cg = self.parse_covergroup()?;
                Ok(Some(ModuleItem::Covergroup(cg)))
            }
            Token::Clocking => {
                let cb = self.parse_clocking_block()?;
                Ok(Some(ModuleItem::Clocking(cb)))
            }
            Token::Specify => {
                let sb = self.parse_specify_block()?;
                Ok(Some(ModuleItem::Specify(sb)))
            }
            Token::Export => {
                // export "DPI-C" function/task
                self.advance();
                if self.peek() == &Token::StringLit(Symbol::intern("DPI-C"))
                    || self.peek() == &Token::StringLit(Symbol::intern("DPI"))
                {
                    let result = self.parse_dpi_import()?;
                    Ok(Some(ModuleItem::DpiImport(result)))
                } else {
                    // Not a DPI export — skip to semicolon
                    self.skip_until_semi_or_end()?;
                    Ok(None)
                }
            }
            #[allow(unreachable_patterns)]
            Token::Assert | Token::Assume | Token::Cover => {
                // Fallback: assertion module-level sudah ditangani arm
                // Assert/Assume/Cover/Restrict/Expect di atas (parse + E1007
                // saat tidak didukung). Arm ini hanya jaring pengaman —
                // JANGAN menelan senyap.
                self.skip_until_semi_or_end()?;
                Ok(None)
            }
            Token::Void | Token::Auto | Token::Static => {
                // F37: `static task foo(); ...` / `automatic function ...` di
                // module level — parse sebagai task/function, bukan skip.
                if matches!(self.peek(), Token::Static | Token::Auto)
                    && matches!(self.peek_ahead(1), Token::Task | Token::Function)
                {
                    self.advance(); // static/automatic
                    if self.peek() == &Token::Function {
                        let func = self.parse_function(true)?;
                        Ok(Some(ModuleItem::Func(func)))
                    } else {
                        let task = self.parse_task(true)?;
                        Ok(Some(ModuleItem::Func(FunctionDecl {
                            name: task.name,
                            range: None,
                            return_type: None,
                            ports: task.ports,
                            decls: task.decls,
                            stmts: task.stmts,
                            virtual_flag: task.virtual_flag,
                            is_static: task.is_static,
                        })))
                    }
                } else {
                    self.skip_until_semi_or_end()?;
                    Ok(None)
                }
            }
            Token::Class => {
                // Class inside module — parse class declaration
                let class_decl = self.parse_class()?;
                Ok(Some(ModuleItem::Class(class_decl)))
            }
            Token::EndClass => Ok(None),
            _ => Ok(None),
        }
    }
}
