use super::*;

impl Parser {
    pub(crate) fn parse_decl_names(
        &mut self,
        decl_expr_range: Option<ExprRange>,
        extra_packed_dims: Vec<(ExprRange, Option<Range>)>,
    ) -> Result<Vec<DeclVar>, SimError> {
        let mut names = Vec::new();
        loop {
            let name_tok = self.peek().clone();
            // Posisi nama variabel (1-based) — dicek sebelum dimensi/parse
            // lanjutan menggeser peek (untuk diagnostic elaborator).
            let vline = self.peek_line();
            let vcol = self.peek_col();
            match &name_tok {
                Token::Ident(_) | Token::None | Token::Some_ => {
                    // `none`/`some` adalah keyword SV namun valid sebagai nama
                    // variabel/field (cva6: `logic none, load, ...`). Terima di
                    // sini selain `Ident` biasa (simetris dengan expect_ident).
                    let name = match &name_tok {
                        Token::Ident(s) => *s,
                        Token::None => Symbol::intern("none"),
                        Token::Some_ => Symbol::intern("some"),
                        _ => unreachable!(),
                    };
                    self.advance();
                    let mut is_dynamic = false;
                    let mut is_queue = false;
                    let mut is_associative = false;
                    let mut assoc_key_type: Option<DataType> = None;
                    // `[]` langsung setelah nama walaupun TANPA decl_expr_range
                    // (mis. `typedef logic state_t[];` — patung DV). Sebelumnya
                    // hanya diproses bila decl_expr_range Some → parse_decl
                    // tersandung di `[` ("expected wire/reg/...").
                    if decl_expr_range.is_none()
                        && self.peek() == &Token::LBrack
                        && self.peek_ahead(1) == &Token::RBrack
                    {
                        self.advance();
                        self.advance();
                        is_dynamic = true;
                    }
                    if decl_expr_range.is_none()
                        && self.peek() == &Token::LBrack
                        && self.peek_ahead(1) == &Token::Star
                        && self.peek_ahead(2) == &Token::RBrack
                    {
                        self.advance();
                        self.advance();
                        self.advance();
                        is_associative = true;
                        assoc_key_type = Some(DataType::Int);
                    }
                    let (var_expr_range, array_range, array_size_expr) = if decl_expr_range
                        .is_some()
                    {
                        let ar = if self.peek() == &Token::LBrack {
                            if self.peek_ahead(1) == &Token::RBrack {
                                self.advance();
                                self.advance();
                                is_dynamic = true;
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Dollar
                                && self.peek_ahead(2) == &Token::RBrack
                            {
                                self.advance();
                                self.advance();
                                self.advance();
                                is_queue = true;
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Int {
                                // int-key associative array
                                self.advance(); // [
                                self.advance(); // int
                                if self.peek() == &Token::Unsigned {
                                    self.advance();
                                }
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Int);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::String {
                                // string-key associative array
                                self.advance(); // [
                                self.advance(); // string
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::String);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Star
                                && self.peek_ahead(2) == &Token::RBrack
                            {
                                self.advance();
                                self.advance();
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Int);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Bit {
                                // bit-key associative array
                                self.advance();
                                self.advance();
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Bit);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Logic {
                                // logic-key associative array
                                self.advance();
                                self.advance();
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Logic);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Byte {
                                // byte-key associative array
                                self.advance();
                                self.advance();
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Byte);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Shortint {
                                // shortint-key associative array
                                self.advance();
                                self.advance();
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Shortint);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Longint {
                                // longint-key associative array
                                self.advance();
                                self.advance();
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Longint);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Star
                                && self.peek_ahead(2) == &Token::RBrack
                            {
                                // wildcard [*] associative array
                                self.advance();
                                self.advance();
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Int);
                                (None, None)
                            } else if self.peek_ahead(1) == &Token::Colon
                                || self.peek_ahead(2) == &Token::Colon
                                || self.peek_bracket_has_range_colon()
                            {
                                // `[msb:lsb]` unpacked — bukan size-expr.
                                let er = self.parse_range()?;
                                let r = er.as_ref().and_then(|er| {
                                    if let (Ok(m), Ok(l)) =
                                        (const_eval_simple(&er.msb), const_eval_simple(&er.lsb))
                                    {
                                        Some(Range {
                                            msb: m as usize,
                                            lsb: l as usize,
                                        })
                                    } else {
                                        None
                                    }
                                });
                                // Range tak bisa di-resolve saat parse (bound
                                // pakai enum member / parameter, mis.
                                // `[PmEnLastPos-1:0]`): simpan ukuran
                                // `|msb-lsb|+1` sebagai size-expr agar
                                // elaborator bisa menyelesaikannya jadi
                                // `array_range`. WAJIB simetris — dulu hanya
                                // `(msb-lsb)+1` yang salah untuk rentang
                                // terbalik `[0:N-1]` (picorv32 `cpuregs`,
                                // hasil negatif → sinyal diam-diam flat).
                                let sz_expr = match (er.as_ref(), &r) {
                                    (Some(er), None) => {
                                        let span = |a: &Expr, b: &Expr| Expr::BinaryOp {
                                            op: BinaryOp::Sub,
                                            lhs: Box::new(a.clone()),
                                            rhs: Box::new(b.clone()),
                                        };
                                        let plus_one = |e: Expr| Expr::BinaryOp {
                                            op: BinaryOp::Add,
                                            lhs: Box::new(e),
                                            rhs: Box::new(Expr::Value(Value::Decimal(1))),
                                        };
                                        Some(Expr::TernaryOp {
                                            cond: Box::new(Expr::BinaryOp {
                                                op: BinaryOp::Ge,
                                                lhs: Box::new(er.msb.clone()),
                                                rhs: Box::new(er.lsb.clone()),
                                            }),
                                            true_expr: Box::new(plus_one(span(&er.msb, &er.lsb))),
                                            false_expr: Box::new(plus_one(span(&er.lsb, &er.msb))),
                                        })
                                    }
                                    _ => None,
                                };
                                (r, sz_expr)
                            } else {
                                // `[N]` / `[Width]`: unpacked array size. Resolve
                                // literal sekarang; simpan ekspresi untuk parameter.
                                self.advance(); // [
                                let sz = self.parse_expr(0)?;
                                self.expect(Token::RBrack)?;
                                match const_eval_simple(&sz) {
                                    Ok(n) if n > 0 => (
                                        Some(Range {
                                            msb: (n - 1) as usize,
                                            lsb: 0,
                                        }),
                                        None,
                                    ),
                                    _ => (None, Some(sz)),
                                }
                            }
                        } else {
                            (None, None)
                        };
                        (decl_expr_range.clone(), ar.0, ar.1)
                    } else {
                        if self.peek() == &Token::LBrack {
                            if self.peek_ahead(1) == &Token::RBrack {
                                self.advance();
                                self.advance();
                                is_dynamic = true;
                                (None, None, None)
                            } else if self.peek_ahead(1) == &Token::Dollar
                                && self.peek_ahead(2) == &Token::RBrack
                            {
                                self.advance();
                                self.advance();
                                self.advance();
                                is_queue = true;
                                (None, None, None)
                            } else if self.peek_ahead(1) == &Token::Star
                                && self.peek_ahead(2) == &Token::RBrack
                            {
                                // wildcard [*] associative array (tanpa packed range)
                                self.advance(); // [
                                self.advance(); // *
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Int);
                                (None, None, None)
                            } else if self.peek_ahead(1) == &Token::Int {
                                // int-key associative array (tanpa packed range)
                                self.advance(); // [
                                self.advance(); // int
                                if self.peek() == &Token::Unsigned {
                                    self.advance();
                                }
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::Int);
                                (None, None, None)
                            } else if self.peek_ahead(1) == &Token::String {
                                // string-key associative array (tanpa packed range)
                                self.advance(); // [
                                self.advance(); // string
                                self.expect(Token::RBrack)?;
                                is_associative = true;
                                assoc_key_type = Some(DataType::String);
                                (None, None, None)
                            } else if self.peek_ahead(1) != &Token::Colon
                                && !self.peek_bracket_has_range_colon()
                            {
                                // `[N]` / `[Width]`: unpacked array size.
                                self.advance(); // [
                                let sz = self.parse_expr(0)?;
                                self.expect(Token::RBrack)?;
                                match const_eval_simple(&sz) {
                                    Ok(n) if n > 0 => (
                                        None,
                                        Some(Range {
                                            msb: (n - 1) as usize,
                                            lsb: 0,
                                        }),
                                        None,
                                    ),
                                    _ => (None, None, Some(sz)),
                                }
                            } else {
                                // `[msb:lsb]` SETELAH nama TANPA packed-range =
                                // UNPACKED ARRAY (SV: packed hanya sebelum nama).
                                // Fix Bug-1: `logic f5 [0:N-1]` kini array 0..N-1
                                // (bukan packed 128-bit) → elemen 1-bit index ok.
                                let er = self.parse_range()?;
                                match er {
                                    Some(er) => {
                                        if let (Ok(m), Ok(l)) =
                                            (const_eval_simple(&er.msb), const_eval_simple(&er.lsb))
                                        {
                                            (
                                                None,
                                                Some(Range {
                                                    msb: m as usize,
                                                    lsb: l as usize,
                                                }),
                                                None,
                                            )
                                        } else {
                                            // Range dgn bound param — size-expr
                                            // |msb-lsb|+1 (ternary utk arah).
                                            let span = |a: &Expr, b: &Expr| Expr::BinaryOp {
                                                op: BinaryOp::Sub,
                                                lhs: Box::new(a.clone()),
                                                rhs: Box::new(b.clone()),
                                            };
                                            let plus_one = |e: Expr| Expr::BinaryOp {
                                                op: BinaryOp::Add,
                                                lhs: Box::new(e),
                                                rhs: Box::new(Expr::Value(Value::Decimal(1))),
                                            };
                                            let sz_expr = Some(Expr::TernaryOp {
                                                cond: Box::new(Expr::BinaryOp {
                                                    op: BinaryOp::Ge,
                                                    lhs: Box::new(er.msb.clone()),
                                                    rhs: Box::new(er.lsb.clone()),
                                                }),
                                                true_expr: Box::new(plus_one(span(
                                                    &er.msb, &er.lsb,
                                                ))),
                                                false_expr: Box::new(plus_one(span(
                                                    &er.lsb, &er.msb,
                                                ))),
                                            });
                                            (None, None, sz_expr)
                                        }
                                    }
                                    None => (None, None, None),
                                }
                            }
                        } else {
                            (None, None, None)
                        }
                    };
                    // Dimensi unpacked LANJUTAN `[..][..]` (mis. `bit a[4][8]`,
                    // `logic [7:0] mat [0:1][0:1]`) — tiap `[` berikutnya
                    // di-parse sebagai range `[msb:lsb]` / size `[N]` dan
                    // disimpan ke `extra_unpacked_dims` (F39). Sebelumnya
                    // di-skip buta → array multi-dim jadi flat single-dim
                    // (bug: `mat[0][0]` = 0, lebar total salah).
                    // Bentuk eksotik (`[string]`, `[$]`, `[*]`, key type
                    // `[addr_data_t]`) tetap di-skip buta (perilaku lama).
                    let mut extra_unpacked_dims: Vec<(Option<Range>, Option<Expr>)> = Vec::new();
                    while self.peek() == &Token::LBrack {
                        let ahead = self.peek_ahead(1);
                        // Hanya fixed dim: `[N]` / `[msb:lsb]` (bukan dynamic/
                        // queue/assoc/key-type, yang tidak valid di dim lanjutan).
                        let fixed = !matches!(
                            ahead,
                            Token::RBrack
                                | Token::Dollar
                                | Token::Star
                                | Token::String
                                | Token::Int
                                | Token::Unsigned
                                | Token::Bit
                                | Token::Logic
                                | Token::Byte
                                | Token::Shortint
                                | Token::Longint
                        );
                        if !fixed {
                            // Blind-skip bracket ini (dan sisanya) — perilaku lama.
                            self.advance(); // '['
                            let mut bdepth = 0i32;
                            loop {
                                match self.peek() {
                                    Token::Eof => break,
                                    Token::LParen | Token::LBrace | Token::LBrack => {
                                        bdepth += 1;
                                        self.advance();
                                    }
                                    Token::RParen | Token::RBrace => {
                                        bdepth = bdepth.saturating_sub(1);
                                        self.advance();
                                    }
                                    Token::RBrack => {
                                        if bdepth <= 0 {
                                            self.advance();
                                            break;
                                        }
                                        bdepth -= 1;
                                        self.advance();
                                    }
                                    _ => {
                                        self.advance();
                                    }
                                }
                            }
                            // Sisa bracket berikutnya pun ikut di-skip buta.
                            while self.peek() == &Token::LBrack {
                                self.advance(); // '['
                                let mut bdepth = 0i32;
                                loop {
                                    match self.peek() {
                                        Token::Eof => break,
                                        Token::LParen | Token::LBrace | Token::LBrack => {
                                            bdepth += 1;
                                            self.advance();
                                        }
                                        Token::RParen | Token::RBrace => {
                                            bdepth = bdepth.saturating_sub(1);
                                            self.advance();
                                        }
                                        Token::RBrack => {
                                            if bdepth <= 0 {
                                                self.advance();
                                                break;
                                            }
                                            bdepth -= 1;
                                            self.advance();
                                        }
                                        _ => {
                                            self.advance();
                                        }
                                    }
                                }
                            }
                            break;
                        }
                        // Fixed dim: coba parse range/size.
                        // CATATAN: `parse_range` mengkonsumsi `[msb:lsb]`
                        // SENDIRI (expect LBrack di dalamnya) — jangan
                        // `advance()` `[` lebih dulu (bug: semua dim lanjutan
                        // jatuh ke Err → blind-skip). Deteksi range lewat
                        // `peek_bracket_has_range_colon` (peek masih `[`).
                        if self.peek_bracket_has_range_colon()
                            || self.peek_ahead(1) == &Token::Colon
                        {
                            match self.parse_range() {
                                Ok(Some(er)) => {
                                    if let (Ok(m), Ok(l)) =
                                        (const_eval_simple(&er.msb), const_eval_simple(&er.lsb))
                                    {
                                        extra_unpacked_dims.push((
                                            Some(Range {
                                                msb: m as usize,
                                                lsb: l as usize,
                                            }),
                                            None,
                                        ));
                                    } else {
                                        // `|msb-lsb|+1` sebagai size-expr (pola
                                        // simetris dgn dim pertama) — elaborator
                                        // resolve via const_eval_params.
                                        let span = |a: &Expr, b: &Expr| Expr::BinaryOp {
                                            op: BinaryOp::Sub,
                                            lhs: Box::new(a.clone()),
                                            rhs: Box::new(b.clone()),
                                        };
                                        let plus_one = |e: Expr| Expr::BinaryOp {
                                            op: BinaryOp::Add,
                                            lhs: Box::new(e),
                                            rhs: Box::new(Expr::Value(Value::Decimal(1))),
                                        };
                                        let sz_expr = Expr::TernaryOp {
                                            cond: Box::new(Expr::BinaryOp {
                                                op: BinaryOp::Ge,
                                                lhs: Box::new(er.msb.clone()),
                                                rhs: Box::new(er.lsb.clone()),
                                            }),
                                            true_expr: Box::new(plus_one(span(&er.msb, &er.lsb))),
                                            false_expr: Box::new(plus_one(span(&er.lsb, &er.msb))),
                                        };
                                        extra_unpacked_dims.push((None, Some(sz_expr)));
                                    }
                                }
                                Ok(None) | Err(_) => {
                                    // Blind-skip bracket ini.
                                    let mut bdepth = 0i32;
                                    loop {
                                        match self.peek() {
                                            Token::Eof => break,
                                            Token::LParen | Token::LBrace | Token::LBrack => {
                                                bdepth += 1;
                                                self.advance();
                                            }
                                            Token::RParen | Token::RBrace => {
                                                bdepth = bdepth.saturating_sub(1);
                                                self.advance();
                                            }
                                            Token::RBrack => {
                                                if bdepth <= 0 {
                                                    self.advance();
                                                    break;
                                                }
                                                bdepth -= 1;
                                                self.advance();
                                            }
                                            _ => {
                                                self.advance();
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            // `[N]` / `[Width]` — size-expr.
                            // Const-eval dulu; gagal → (None, Some(sz)).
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
                                    // Blind-skip bracket ini (isi bukan ekspresi).
                                    let mut bdepth = 0i32;
                                    loop {
                                        match self.peek() {
                                            Token::Eof => break,
                                            Token::LParen | Token::LBrace | Token::LBrack => {
                                                bdepth += 1;
                                                self.advance();
                                            }
                                            Token::RParen | Token::RBrace => {
                                                bdepth = bdepth.saturating_sub(1);
                                                self.advance();
                                            }
                                            Token::RBrack => {
                                                if bdepth <= 0 {
                                                    self.advance();
                                                    break;
                                                }
                                                bdepth -= 1;
                                                self.advance();
                                            }
                                            _ => {
                                                self.advance();
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let var_range = var_expr_range.as_ref().and_then(|er| {
                        if let (Ok(m), Ok(l)) =
                            (const_eval_simple(&er.msb), const_eval_simple(&er.lsb))
                        {
                            Some(Range {
                                msb: m as usize,
                                lsb: l as usize,
                            })
                        } else {
                            None
                        }
                    });
                    let init_expr = if self.peek() == &Token::BlockingAssign {
                        self.advance();
                        Some(self.parse_expr(0)?)
                    } else {
                        None
                    };
                    names.push(DeclVar {
                        name,
                        line: vline,
                        col: vcol,
                        range: var_range,
                        expr_range: var_expr_range,
                        array_range,
                        array_size_expr,
                        extra_unpacked_dims,
                        extra_packed_dims: extra_packed_dims.clone(),
                        is_dynamic,
                        is_queue,
                        is_associative,
                        assoc_key_type,
                        is_rand: false,
                        is_const: false,
                        is_static: false,
                        expr: init_expr,
                    });
                }
                _ => break,
            }

            if self.peek() == &Token::Comma {
                self.advance();
            } else {
                break;
            }
        }
        Ok(names)
    }

    pub(crate) fn parse_enum_members(&mut self) -> Result<Vec<(Symbol, Option<Expr>)>, SimError> {
        self.expect(Token::LBrace)?;
        let mut members = Vec::new();
        loop {
            match self.peek() {
                Token::Ident(name) => {
                    let name = *name;
                    self.advance();
                    let range: Option<(i64, Option<i64>)> = if self.peek() == &Token::LBrack {
                        self.advance();
                        let lo = self.parse_enum_range_literal()?;
                        let hi = if self.peek() == &Token::Colon {
                            self.advance();
                            Some(self.parse_enum_range_literal()?)
                        } else {
                            None
                        };
                        self.expect(Token::RBrack)?;
                        Some((lo, hi))
                    } else {
                        None
                    };
                    let val = if matches!(self.peek(), Token::Eq | Token::BlockingAssign) {
                        self.advance();
                        Some(self.parse_expr(0)?)
                    } else {
                        None
                    };
                    match range {
                        None => members.push((name, val)),
                        Some((lo, hi)) => {
                            let indices: Vec<i64> = match hi {
                                // name[N] -> name0 .. nameN-1
                                None => (0..lo).collect(),
                                // name[N:M] -> nameN .. nameM (inclusive, direction follows N->M)
                                Some(m) => {
                                    if lo <= m {
                                        (lo..=m).collect()
                                    } else {
                                        (m..=lo).rev().collect()
                                    }
                                }
                            };
                            for (k, idx) in indices.into_iter().enumerate() {
                                let member_val = if k == 0 { val.clone() } else { None };
                                let member_name =
                                    Symbol::intern(&format!("{}{}", name.as_str(), idx));
                                members.push((member_name, member_val));
                            }
                        }
                    }
                }
                _ => {
                    return Err(
                        self.err_with_code(DiagCode::ExpectedToken, "expected identifier in enum")
                    )
                }
            }
            if self.peek() == &Token::Comma {
                self.advance();
                continue;
            }
            break;
        }
        self.expect(Token::RBrace)?;
        Ok(members)
    }

    /// Parse integer literal untuk enum range (hanya literal konstan per LRM).
    pub(crate) fn parse_enum_range_literal(&mut self) -> Result<i64, SimError> {
        match self.peek().clone() {
            Token::Number { value, base, .. } => {
                let s = value.as_str().to_string();
                self.advance();
                let n = match base {
                    None => s.parse::<i64>(),
                    Some(10) => s.parse::<i64>(),
                    Some(b) => i64::from_str_radix(&s, b as u32),
                }
                .map_err(|_| {
                    self.err_with_code(
                        DiagCode::InvalidSyntax,
                        "invalid integer literal in enum range",
                    )
                })?;
                Ok(n)
            }
            _ => Err(self.err_with_code(
                DiagCode::ExpectedToken,
                "expected integer literal in enum range",
            )),
        }
    }

    pub(crate) fn parse_struct_body(&mut self) -> Result<Vec<StructMember>, SimError> {
        self.push_depth()?;
        let result = self.parse_struct_body_impl();
        self.pop_depth();
        result
    }

}
