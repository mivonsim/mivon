// Parser submodule: declaration parsing
// Tanggung jawab: parse_decl, parse_decl_names, parse_enum_members, parse_struct_body,
// parse_typedef, parse_scoped_type_name, parse_type_expr, parse_param_list, parse_range

use super::Parser;
use crate::lexer::*;
use mivon_ast::types::const_eval_simple;
use mivon_ast::*;
use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;

impl Parser {
    pub(crate) fn parse_scoped_type_name(&mut self) -> Option<DataType> {
        // Check if the next tokens are Ident(::Ident)? — a user-defined type name
        // that should be treated as the type of a declaration (e.g., wire pkg::type varname)
        if let Token::Ident(s) = self.peek() {
            let s = *s;
            let ahead = self.peek_ahead(1).clone();
            if ahead == Token::Scope {
                let pkg = s;
                self.advance(); // consume package name
                self.advance(); // consume ::
                if let Token::Ident(t) = self.peek() {
                    let type_name = *t;
                    self.advance();
                    Some(DataType::UserDefined(Symbol::intern(&format!(
                        "{}::{}",
                        pkg, type_name
                    ))))
                } else {
                    None
                }
            } else if matches!(ahead, Token::Ident(_)) {
                self.advance();
                Some(DataType::UserDefined(s))
            } else {
                None
            }
        } else {
            None
        }
    }

    pub(crate) fn parse_decl(&mut self) -> Result<Decl, SimError> {
        let is_const = self.peek() == &Token::Const;
        if is_const {
            self.advance(); // consume 'const'
        }
        // Skip optional 'var' keyword
        if self.peek() == &Token::Var {
            self.advance(); // consume 'var'
        }
        // `virtual <iface_type>[.<modport>] <name> [= init];`
        // Virtual interface variable di dalam task/function body, class body,
        // atau module body. Tipe dipetakan ke UserDefined; semantik simulasi
        // tidak berbeda (VIF tidak diexecute oleh engine).
        if self.peek() == &Token::Virtual {
            self.advance(); // consume 'virtual'
            if let Token::Ident(iface_type) = self.peek().clone() {
                let iface_sym = iface_type;
                self.advance();
                // Skip optional parametric: `virtual force_if#(.P(1),...)`
                if self.peek() == &Token::Hash {
                    let _ = self.parse_param_block();
                }
                // Skip optional modport `.modport_name`
                if self.peek() == &Token::Dot {
                    self.advance();
                    let _ = self.expect_ident();
                }
                let names = self.parse_decl_names(None, vec![])?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::UserDefined(iface_sym),
                    kind: DeclKind::Logic,
                    names,
                });
            }
            return Err(self.err_with_code(
                DiagCode::ExpectedToken,
                "expected interface type after virtual",
            ));
        }
        let kind = match self.peek() {
            Token::Wire => DeclKind::Wire,
            Token::Wand => DeclKind::Wand,
            Token::Wor => DeclKind::Wor,
            Token::Tri => DeclKind::Tri,
            Token::Tri0 => DeclKind::Tri0,
            Token::Tri1 => DeclKind::Tri1,
            Token::TriAnd => DeclKind::TriAnd,
            Token::TriOr => DeclKind::TriOr,
            Token::Supply0 => DeclKind::Supply0,
            Token::Supply1 => DeclKind::Supply1,
            Token::Reg => DeclKind::Reg,
            Token::Logic => DeclKind::Logic,
            Token::Int => DeclKind::Int,
            Token::Integer => DeclKind::Integer,
            Token::Bit | Token::Byte | Token::Shortint | Token::Longint | Token::Time => {
                let dt = match self.peek() {
                    Token::Bit => DataType::Bit,
                    Token::Byte => DataType::Byte,
                    Token::Shortint => DataType::Shortint,
                    _ => DataType::Longint,
                };
                self.advance();
                let mut dtype = dt;
                if self.peek() == &Token::Signed {
                    self.advance();
                    dtype = DataType::Signed(Box::new(dtype));
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                // A wildcard unpacked dimension belongs to the declarator:
                // `spi_data_t storage[*]`.  Do not parse `[*]` as a packed
                // type range, because `*` is not an expression bound.
                let decl_expr_range =
                    if self.peek() == &Token::LBrack && self.peek_ahead(1) != &Token::Star {
                        self.parse_range()?
                    } else {
                        None
                    };
                let mut extra_packed: Vec<(ExprRange, Option<Range>)> = Vec::new();
                while self.peek_is_packed_dim() {
                    if let Some(er) = self.parse_range()? {
                        extra_packed.push((er, None));
                    }
                }
                let names = self.parse_decl_names(decl_expr_range, extra_packed)?;
                self.skip_semi();
                return Ok(Decl {
                    dtype,
                    kind: DeclKind::Logic,
                    names,
                });
            }
            Token::Enum => {
                self.advance();
                let base = match self.peek() {
                    Token::Bit
                    | Token::Logic
                    | Token::Int
                    | Token::Integer
                    | Token::Byte
                    | Token::Shortint
                    | Token::Longint
                    | Token::Time => {
                        let dt = match self.peek() {
                            Token::Bit => DataType::Bit,
                            Token::Logic => DataType::Logic,
                            Token::Int => DataType::Int,
                            Token::Integer => DataType::Integer,
                            Token::Byte => DataType::Byte,
                            Token::Shortint => DataType::Shortint,
                            _ => DataType::Longint,
                        };
                        self.advance();
                        let dt = if self.peek() == &Token::Signed {
                            self.advance();
                            DataType::Signed(Box::new(dt))
                        } else {
                            dt
                        };
                        Some(Box::new(dt))
                    }
                    _ => None,
                };
                let decl_expr_range = if base.is_some() && self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let members = self.parse_enum_members()?;
                let mut extra_packed: Vec<(ExprRange, Option<Range>)> = Vec::new();
                while self.peek_is_packed_dim() {
                    if let Some(er) = self.parse_range()? {
                        extra_packed.push((er, None));
                    }
                }
                let names = self.parse_decl_names(decl_expr_range, extra_packed)?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::EnumType { base, members },
                    kind: DeclKind::Logic,
                    names,
                });
            }
            Token::Struct => {
                self.advance();
                if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                    self.advance();
                }
                let members = self.parse_struct_body()?;
                // LRM §7.2: `struct packed {...} [packed_dim] name [unpacked]`
                // (cva6: `} [NUM_RULES-1:0] rules [NUM_SLAVE]`,
                // `} [TLB_ENTRIES-1:0] tags_q, tags_n`). Tanpa ini `[PARAM]`
                // jatuh ke E1005 sesat. Pola sama dgn cabang logic/enum.
                let decl_expr_range =
                    if self.peek() == &Token::LBrack && self.peek_ahead(1) != &Token::Star {
                        self.parse_range()?
                    } else {
                        None
                    };
                let mut extra_packed: Vec<(ExprRange, Option<Range>)> = Vec::new();
                while self.peek_is_packed_dim() {
                    if let Some(er) = self.parse_range()? {
                        extra_packed.push((er, None));
                    }
                }
                let names = self.parse_decl_names(decl_expr_range, extra_packed)?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::StructType { members },
                    kind: DeclKind::Logic,
                    names,
                });
            }
            Token::Union => {
                self.advance();
                if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                    self.advance();
                }
                let members = self.parse_struct_body()?;
                // Sama dgn struct: packed-dim setelah body (cva6 union).
                let decl_expr_range =
                    if self.peek() == &Token::LBrack && self.peek_ahead(1) != &Token::Star {
                        self.parse_range()?
                    } else {
                        None
                    };
                let mut extra_packed: Vec<(ExprRange, Option<Range>)> = Vec::new();
                while self.peek_is_packed_dim() {
                    if let Some(er) = self.parse_range()? {
                        extra_packed.push((er, None));
                    }
                }
                let names = self.parse_decl_names(decl_expr_range, extra_packed)?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::UnionType { members },
                    kind: DeclKind::Logic,
                    names,
                });
            }
            Token::String => {
                self.advance();
                let names = self.parse_decl_names(None, vec![])?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::String,
                    kind: DeclKind::Reg,
                    names,
                });
            }
            Token::Real => {
                self.advance();
                let names = self.parse_decl_names(None, vec![])?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::Real,
                    kind: DeclKind::Reg,
                    names,
                });
            }
            Token::WReal => {
                self.advance();
                let names = self.parse_decl_names(None, vec![])?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::Real,
                    kind: DeclKind::Wire,
                    names,
                });
            }
            Token::RealTime => {
                self.advance();
                let names = self.parse_decl_names(None, vec![])?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::Realtime,
                    kind: DeclKind::Reg,
                    names,
                });
            }
            Token::Mailbox => {
                self.advance();
                let names = self.parse_decl_names(None, vec![])?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::UserDefined(Symbol::intern("__mailbox")),
                    kind: DeclKind::Reg,
                    names,
                });
            }
            Token::Semaphore => {
                self.advance();
                let names = self.parse_decl_names(None, vec![])?;
                self.skip_semi();
                return Ok(Decl {
                    dtype: DataType::UserDefined(Symbol::intern("__semaphore")),
                    kind: DeclKind::Reg,
                    names,
                });
            }
            Token::Ident(_) => {
                let name = self.expect_ident()?;
                let mut dtype = DataType::UserDefined(name);
                // Handle scoped type: pkg::type
                if self.peek() == &Token::Scope {
                    self.advance();
                    let type_name = self.expect_ident()?;
                    dtype = DataType::UserDefined(Symbol::intern(&format!(
                        "{}::{}",
                        match &dtype {
                            DataType::UserDefined(s) => s.as_str(),
                            _ => "",
                        },
                        type_name
                    )));
                }
                // Skip optional type parameter override `#(.P(v), ...)` that may
                // appear BETWEEN the type name and the variable name, e.g.
                // `automatic instr_trace_item #(.CVA6Cfg(CVA6Cfg), ...) iti =
                // new (...)`. Parameter values diabaikan untuk
                // DataType::UserDefined (sama seperti typedef parametrik di
                // bawah). Tanpa ini parser salah masuk ke parse ekspresi dan
                // gagal "expected expression, found Dot" (cva6 instr_tracer.sv).
                if self.peek() == &Token::Hash {
                    self.advance(); // '#'
                    if self.peek() == &Token::LParen {
                        self.skip_balanced_paren_light()?;
                    }
                }
                let decl_expr_range =
                    if self.peek() == &Token::LBrack && self.peek_ahead(1) != &Token::Star {
                        self.parse_range()?
                    } else {
                        None
                    };
                let mut extra_packed: Vec<(ExprRange, Option<Range>)> = Vec::new();
                while self.peek_is_packed_dim() {
                    if let Some(er) = self.parse_range()? {
                        extra_packed.push((er, None));
                    }
                }
                let names = self.parse_decl_names(decl_expr_range, extra_packed)?;
                self.skip_semi();
                return Ok(Decl {
                    dtype,
                    kind: DeclKind::Logic,
                    names,
                });
            }
            _ => {
                return Err(self.err_with_code(DiagCode::ExpectedToken,
                    "expected wire/reg/logic/int/byte/shortint/longint/enum/struct/union/wand/wor/tri",
                ));
            }
        };
        self.advance();

        let mut dtype = match kind {
            DeclKind::Logic => DataType::Logic,
            DeclKind::Int => DataType::Int,
            DeclKind::Integer => DataType::Integer,
            _ => DataType::Logic,
        };

        if self.peek() == &Token::Signed {
            self.advance();
            dtype = DataType::Signed(Box::new(dtype));
        }
        if self.peek() == &Token::Unsigned {
            self.advance();
            // unsigned = default, no-op
        }

        let decl_expr_range = if self.peek() == &Token::LBrack && self.peek_ahead(1) != &Token::Star
        {
            self.parse_range()?
        } else {
            None
        };

        // Handle scoped type name after wire/reg/logic: wire pkg::type varname
        // Only try when no range precedes (to avoid misinterpreting "wire [7:0] arr")
        // or when we see :: which is unambiguous scoped type
        let scoped_dtype = if matches!(self.peek(), Token::Ident(_))
            && (decl_expr_range.is_none() || self.peek_ahead(1) == &Token::Scope)
        {
            self.parse_scoped_type_name()
        } else {
            None
        };
        let effective_dtype = scoped_dtype.unwrap_or(dtype);

        let mut extra_packed: Vec<(ExprRange, Option<Range>)> = Vec::new();
        while self.peek_is_packed_dim()
            && !(self.peek() == &Token::LBrack && self.peek_ahead(1) == &Token::Star)
        {
            if let Some(er) = self.parse_range()? {
                extra_packed.push((er, None));
            }
        }

        let names = self.parse_decl_names(decl_expr_range, extra_packed)?;
        // LRM 1800 §7.3: `list_of_variable_decl_assignments` wajib punya
        // ≥ 1 elemen. Kalau tidak ada nama yang ter-parse, deklarasi ini
        // TIDAK valid — biasanya karena dimension unpacked diletakkan
        // sebelum nama (`logic [7:0] [4] fa`) yang hanya sah setelah nama
        // (`logic [7:0] fa [0:3]`). Sebelumnya deklarasi kosong diterima
        // diam-diam → sinyal tak pernah dideklarasikan, tanpa diagnostic.
        if names.is_empty() {
            return Err(self.err(
                "deklarasi tanpa nama variabel (LRM 1800 §7.3) — dimensi \
                 unpacked harus SETELAH nama: 'logic [7:0] m [0:3]'",
            ));
        }
        if self.peek() == &Token::Semi {
            self.advance();
        } else if !matches!(self.peek(), Token::Eof | Token::Endmodule) {
            // `logic c = 1` tanpa ';' (dilanjutkan `logic d;` di baris
            // berikut) ditelan diam-diam oleh skip_semi lama → kode rusak
            // dianggap valid (E-probe e01). Laporkan di lokasi MASALAH
            // (ujung token terakhir deklarasi — bukan token berikutnya,
            // yang menunjuk baris/module salah ke user) + fix-it sisip ';'
            // di titik yang sama (infra push_warning_code_at tanpa konsumsi
            // token: item berikutnya tetap ter-parse normal).
            let (line, col) = self.missing_semi_loc();
            self.push_warning_code_at(
                DiagCode::ExpectedSemi,
                "expected ';' after declaration — missing semicolon".to_string(),
                line,
                col,
            );
        }

        Ok(Decl {
            dtype: effective_dtype,
            kind,
            names,
        })
    }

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
    fn parse_enum_range_literal(&mut self) -> Result<i64, SimError> {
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

    fn parse_struct_body_impl(&mut self) -> Result<Vec<StructMember>, SimError> {
        self.expect(Token::LBrace)?;
        let mut members = Vec::new();
        loop {
            if self.peek() == &Token::RBrace {
                self.advance();
                return Ok(members);
            }
            // `rand`/`randc` modifier sebelum tipe field (pola DV umum:
            // `rand bit [7:0] len;` di struct env pkg). Rand tidak bermakna
            // untuk struct non-class; skip.
            if matches!(self.peek(), Token::Rand | Token::RandC) {
                self.advance();
            }
            // `static`/`local` modifier (jarang di struct) — skip aman.
            if matches!(self.peek(), Token::Static) {
                self.advance();
            }
            let member_type = match self.peek() {
                Token::Logic => {
                    self.advance();
                    DataType::Logic
                }
                Token::Int => {
                    self.advance();
                    DataType::Int
                }
                Token::Integer => {
                    self.advance();
                    DataType::Integer
                }
                Token::Bit => {
                    self.advance();
                    DataType::Bit
                }
                Token::Byte => {
                    self.advance();
                    DataType::Byte
                }
                Token::Shortint => {
                    self.advance();
                    DataType::Shortint
                }
                Token::Longint => {
                    self.advance();
                    DataType::Longint
                }
                Token::Time => {
                    self.advance();
                    DataType::Time
                }
                Token::Reg => {
                    self.advance();
                    DataType::Logic
                }
                Token::String => {
                    self.advance();
                    DataType::String
                }
                Token::Signed => {
                    self.advance();
                    let inner = match self.peek() {
                        Token::Bit => {
                            self.advance();
                            DataType::Bit
                        }
                        Token::Logic => {
                            self.advance();
                            DataType::Logic
                        }
                        Token::Int => {
                            self.advance();
                            DataType::Int
                        }
                        Token::Integer => {
                            self.advance();
                            DataType::Integer
                        }
                        Token::Byte => {
                            self.advance();
                            DataType::Byte
                        }
                        Token::Shortint => {
                            self.advance();
                            DataType::Shortint
                        }
                        Token::Longint => {
                            self.advance();
                            DataType::Longint
                        }
                        Token::Time => {
                            self.advance();
                            DataType::Time
                        }
                        _ => DataType::Logic,
                    };
                    DataType::Signed(Box::new(inner))
                }
                Token::Struct => {
                    self.advance();
                    if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                        self.advance();
                    }
                    DataType::StructType {
                        members: self.parse_struct_body()?,
                    }
                }
                Token::Ident(name) => {
                    let name = *name;
                    self.advance();
                    // Handle scoped type: pkg::type
                    if self.peek() == &Token::Scope {
                        self.advance();
                        let type_name = self.expect_ident()?;
                        DataType::UserDefined(Symbol::intern(&format!("{}::{}", name, type_name)))
                    } else {
                        DataType::UserDefined(name)
                    }
                }
                _ => {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected type in struct/union member",
                    ))
                }
            };
            // Modifier signed/unsigned SETELAH tipe dasar: `int unsigned id;`
            // (umum di struct OpenTitan). unsigned = no-op; signed dibungkus.
            let member_type = if self.peek() == &Token::Signed {
                self.advance();
                DataType::Signed(Box::new(member_type))
            } else if self.peek() == &Token::Unsigned {
                self.advance();
                member_type
            } else {
                member_type
            };
            let (range, expr_range) = if self.peek() == &Token::LBrack {
                let er = self.parse_range()?;
                let resolved = er.as_ref().and_then(|er| {
                    if let (Ok(m), Ok(l)) = (const_eval_simple(&er.msb), const_eval_simple(&er.lsb))
                    {
                        Some(Range {
                            msb: m as usize,
                            lsb: l as usize,
                        })
                    } else {
                        None
                    }
                });
                (resolved, er)
            } else {
                (None, None)
            };
            self.skip_extra_packed_dims()?;
            let name = self.expect_ident()?;
            // Unpacked array dims setelah nama: `bit [3:0] [31:0] plain_text[4]`
            // (struktur data OpenTitan). Bisa beberapa dims: `name[4][8]`,
            // dynamic `name[]`, queue `name[$]`.
            while self.peek() == &Token::LBrack {
                if self.peek_is_packed_dim() {
                    let _ = self.parse_range()?;
                } else if self.peek_ahead(1) == &Token::RBrack {
                    // `[]` — dynamic array member (tipe argumen DV dgn
                    // data dinamis; pola `arg_t arg[]` di struct).
                    self.advance();
                    self.advance();
                } else if self.peek_ahead(1) == &Token::Dollar
                    && self.peek_ahead(2) == &Token::RBrack
                {
                    // `[$]` — queue member.
                    self.advance();
                    self.advance();
                    self.advance();
                } else {
                    self.advance(); // '['
                    let _ = self.parse_expr(0)?;
                    self.expect(Token::RBrack)?;
                }
            }
            members.push(StructMember {
                name,
                dtype: Box::new(member_type.clone()),
                range: range.clone(),
                expr_range: expr_range.clone(),
            });
            // Nama member ber-koma berbagi tipe SAMA (`logic a, b, c;` — valid
            // di body struct/union per LRM 1800 §7.2). Tanpa ini `logic none,
            // load, store, ...` di cva6 issue_read_operands.sv gagal "expected
            // type in struct/union member" (parser hanya mengharap 1 nama per
            // tipe). Tiap nama berikutnya didaftarkan sebagai member tersendiri
            // dgn tipe/range/dims yang sama.
            while self.peek() == &Token::Comma {
                self.advance(); // ','
                let extra_name = self.expect_ident()?;
                while self.peek() == &Token::LBrack {
                    if self.peek_is_packed_dim() {
                        let _ = self.parse_range()?;
                    } else if self.peek_ahead(1) == &Token::RBrack {
                        self.advance();
                        self.advance();
                    } else if self.peek_ahead(1) == &Token::Dollar
                        && self.peek_ahead(2) == &Token::RBrack
                    {
                        self.advance();
                        self.advance();
                        self.advance();
                    } else {
                        self.advance();
                        let _ = self.parse_expr(0)?;
                        self.expect(Token::RBrack)?;
                    }
                }
                members.push(StructMember {
                    name: extra_name,
                    dtype: Box::new(member_type.clone()),
                    range: range.clone(),
                    expr_range: expr_range.clone(),
                });
            }
            self.skip_semi();
        }
    }

    /// LANG-40: `let name[(params)] = expr;` (IEEE 1800-2017 §11.12.2).
    /// Mengonsumsi token `let` lalu memparse nama, parameter opsional, `=`,
    /// ekspresi body, dan semicolon.
    pub(crate) fn parse_let_decl(&mut self) -> Result<LetDecl, SimError> {
        self.advance(); // consume 'let'
        let lname = self.expect_ident()?;
        let mut params = Vec::new();
        if self.peek() == &Token::LParen {
            self.advance();
            if self.peek() != &Token::RParen {
                loop {
                    params.push(self.expect_ident()?);
                    if self.peek() == &Token::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
            }
            self.expect(Token::RParen)?;
        }
        self.expect(Token::BlockingAssign)?;
        let lexpr = self.parse_expr(0)?;
        self.skip_semi();
        Ok(LetDecl {
            name: lname,
            params,
            expr: lexpr,
        })
    }

    /// ELAB-09: `defparam <hier-path>.<param> = <expr>;` (IEEE 1800-2017
    /// §23.11, warisan Verilog-2001). Path = rantai ident dengan opsi indeks
    /// array `[N]` per segmen; segmen terakhir = nama parameter.
    /// Dipakai di compilation-unit scope dan module body.
    pub(crate) fn parse_defparam(&mut self) -> Result<DefParamDecl, SimError> {
        let line = self.peek_line();
        let col = self.peek_col();
        self.advance(); // consume 'defparam'
        let mut path = Vec::new();
        loop {
            let seg = self.expect_ident()?;
            // Indeks instance array: `u_a[0]` — simpan sebagai teks satu
            // segmen agar cocok persis dgn nama instance hasil ekspansi
            // flatten (`format!("{}[{}]", name, idx)`).
            let mut text = String::from(seg.as_str());
            if self.peek() == &Token::LBrack {
                self.advance();
                let mut idx = String::new();
                while self.peek() != &Token::RBrack && self.peek() != &Token::Eof {
                    // Ekstrak nilai number LANGSUNG — Display Token::Number
                    // jatuh ke arm Debug (`Number { value: "1", ... }`), bukan
                    // teks literal `1` → path array tak akan match nama
                    // instance `u_a[1]` hasil ekspansi.
                    match self.peek() {
                        Token::Number { value, .. } => idx.push_str(value.as_str()),
                        Token::Ident(s) => idx.push_str(s.as_str()),
                        other => idx.push_str(&format!("{}", other)),
                    }
                    self.advance();
                }
                self.expect(Token::RBrack)?;
                text.push('[');
                text.push_str(idx.trim());
                text.push(']');
            }
            path.push(Symbol::intern(&text));
            if self.peek() == &Token::Dot {
                self.advance();
                continue;
            }
            break;
        }
        let param = path.pop().ok_or_else(|| {
            self.err_with_code(
                DiagCode::ExpectedToken,
                "expected parameter name after hierarchical path",
            )
        })?;
        self.expect(Token::BlockingAssign)?;
        let value = self.parse_expr(0)?;
        self.skip_semi();
        Ok(DefParamDecl {
            path,
            param,
            value,
            line,
            col,
        })
    }

    /// LANG-41: `nettype <base> [range] <name> [with ...];` (IEEE 1800-2017
    /// §6.10). Dipakai baik di module scope maupun compilation-unit scope.
    pub(crate) fn parse_nettype_decl(&mut self) -> Result<NettypeDecl, SimError> {
        // parse_type_expr MEMBUANG range `[7:0]` — nettype butuh range untuk
        // lebar tipe, jadi base + range diparse manual.
        self.advance(); // consume 'nettype'
        let base = match self.peek() {
            Token::Bit => {
                self.advance();
                DataType::Bit
            }
            Token::Logic => {
                self.advance();
                DataType::Logic
            }
            Token::Int => {
                self.advance();
                DataType::Int
            }
            Token::Integer => {
                self.advance();
                DataType::Integer
            }
            Token::Byte => {
                self.advance();
                DataType::Byte
            }
            Token::Shortint => {
                self.advance();
                DataType::Shortint
            }
            Token::Longint => {
                self.advance();
                DataType::Longint
            }
            Token::Real => {
                self.advance();
                DataType::Real
            }
            Token::Ident(name) => {
                let name = *name;
                self.advance();
                DataType::UserDefined(name)
            }
            _ => {
                return Err(
                    self.err_with_code(DiagCode::ExpectedToken, "expected base type after nettype")
                )
            }
        };
        let range = if self.peek() == &Token::LBrack {
            self.parse_range()?
        } else {
            None
        };
        let name = self.expect_ident()?;
        if matches!(self.peek(), Token::Ident(s) if s.as_str() == "with") {
            self.advance();
            while !matches!(self.peek(), Token::Semi | Token::Eof) {
                self.advance();
            }
        }
        self.skip_semi();
        self.module_type_params.insert(name);
        Ok(NettypeDecl { name, base, range })
    }

    /// LANG-41: `checker <name> (<ports>); <items> endchecker` (IEEE
    /// 1800-2017 §17.8). Dipakai di module scope maupun compilation-unit scope.
    ///
    /// Port kini ditangkap lengkap: arah (input/output/inout) dan tipe,
    /// bukan sekadar nama (LANG-10 penuh).
    pub(crate) fn parse_checker_decl(&mut self) -> Result<CheckerDecl, SimError> {
        self.advance(); // consume 'checker'
        let name = self.expect_ident()?;
        let mut ports: Vec<CheckerPort> = Vec::new();
        if self.peek() == &Token::LParen {
            self.advance();
            while self.peek() != &Token::RParen && self.peek() != &Token::Eof {
                let line = self.peek_line();
                let col = self.peek_col();
                // Arah port (default Input bila tidak ditulis).
                let direction = match self.peek() {
                    Token::Input => {
                        self.advance();
                        PortDirection::Input
                    }
                    Token::Output => {
                        self.advance();
                        PortDirection::Output
                    }
                    Token::Inout => {
                        self.advance();
                        PortDirection::Inout
                    }
                    _ => PortDirection::Input,
                };
                // Tipe ekspresi (logic/reg/wire/int/dll/dll parameter).
                // Lookahead: `input x` → x adalah nama port (tanpa tipe);
                // `input logic x` / `input T x` → logika/T adalah tipe, x nama port.
                let mut dtype_name = None;
                let is_type_keyword = matches!(
                    self.peek(),
                    Token::Wire
                        | Token::Reg
                        | Token::Logic
                        | Token::Bit
                        | Token::Byte
                        | Token::Shortint
                        | Token::Longint
                        | Token::Time
                        | Token::Int
                        | Token::Integer
                );
                if is_type_keyword {
                    dtype_name = Some(self.type_keyword_to_symbol()?);
                } else if let Token::Ident(s) = self.peek() {
                    // Boleh jadi nama port TANPA tipe (`input x`) ATAU referensi
                    // tipe parameter diikuti nama port (`T x`). Bedakan via lookahead:
                    // jika berikutnya `,` atau `)` → ini nama port (dtype None);
                    // jika berikutnya Ident/[ → ini tipe parameter, ekspektasi nama port setelahnya.
                    let ahead = self.peek_ahead(1);
                    if matches!(ahead, Token::Comma | Token::RParen) {
                        // Nama port langsung (tanpa tipe).
                        let port_name = *s;
                        self.advance();
                        ports.push(CheckerPort {
                            name: port_name,
                            direction,
                            dtype_name: None,
                            packed_range: None,
                            line,
                            col,
                        });
                        if self.peek() == &Token::Comma {
                            self.advance();
                        }
                        continue;
                    }
                    // Referensi tipe parameter: konsumsi sebagai dtype, lalu nama port.
                    dtype_name = Some(*s);
                    self.advance();
                }
                // Packed range `[msb:lsb]` sebelum nama port (mis. `logic [3:0] d`).
                let packed_range = if self.peek() == &Token::LBrack {
                    self.parse_range()?.map(|er| {
                        if let (Ok(m), Ok(l)) =
                            (const_eval_simple(&er.msb), const_eval_simple(&er.lsb))
                        {
                            Range {
                                msb: m as usize,
                                lsb: l as usize,
                            }
                        } else {
                            Range { msb: 0, lsb: 0 }
                        }
                    })
                } else {
                    None
                };
                // Nama port wajib.
                let port_name = match self.peek() {
                    Token::Ident(s) => {
                        let n = *s;
                        self.advance();
                        n
                    }
                    _ => {
                        return Err(self.err_with_code(
                            DiagCode::ExpectedToken,
                            format!(
                                "expected port name in checker '{}' declaration, found {:?}",
                                name.as_str(),
                                self.peek()
                            ),
                        ));
                    }
                };
                ports.push(CheckerPort {
                    name: port_name,
                    direction,
                    dtype_name,
                    packed_range,
                    line,
                    col,
                });
                if self.peek() == &Token::Comma {
                    self.advance();
                }
            }
            if self.peek() == &Token::RParen {
                self.advance();
            }
        }
        self.skip_semi();
        let mut items: Vec<ModuleItem> = Vec::new();
        loop {
            if matches!(self.peek(), Token::EndChecker | Token::Eof) {
                self.advance();
                break;
            }
            if let Some(item) = self.parse_module_item()? {
                items.push(item)
            }
        }
        Ok(CheckerDecl { name, ports, items })
    }

    /// Konversi token tipe keyword (unit variant, tanpa data Symbol) menjadi
    /// `Symbol` nama tipe, digunakan untuk `dtype_name` port checker.
    fn type_keyword_to_symbol(&mut self) -> Result<Symbol, SimError> {
        let name = match self.peek().clone() {
            Token::Wire => "wire",
            Token::Reg => "reg",
            Token::Logic => "logic",
            Token::Bit => "bit",
            Token::Byte => "byte",
            Token::Shortint => "shortint",
            Token::Longint => "longint",
            Token::Time => "time",
            Token::Int => "int",
            Token::Integer => "integer",
            other => {
                return Err(self.err_with_code(
                    DiagCode::ExpectedToken,
                    format!("expected type keyword, found {:?}", other),
                ))
            }
        };
        self.advance();
        Ok(Symbol::intern(name))
    }

    pub(crate) fn parse_typedef(&mut self) -> Result<TypedefDecl, SimError> {
        self.advance(); // consume typedef
                        // Queue typedef yang `[$]`-nya dikonsumsi inline di cabang user-defined.
        let mut typedef_is_queue = false;
        let (name, dtype, range, extra_packed_dims) = match self.peek() {
            // Forward class declaration: `typedef class foo;` (LRM 1800 §6.18).
            Token::Class => {
                self.advance();
                let name = self.expect_ident()?;
                self.skip_semi();
                (name, DataType::UserDefined(name), None, Vec::new())
            }
            Token::Enum => {
                self.advance();
                let base = match self.peek() {
                    Token::Bit
                    | Token::Logic
                    | Token::Int
                    | Token::Integer
                    | Token::Byte
                    | Token::Shortint
                    | Token::Longint
                    | Token::Time => {
                        let dt = match self.peek() {
                            Token::Bit => DataType::Bit,
                            Token::Logic => DataType::Logic,
                            Token::Int => DataType::Int,
                            Token::Integer => DataType::Integer,
                            Token::Byte => DataType::Byte,
                            Token::Shortint => DataType::Shortint,
                            _ => DataType::Longint,
                        };
                        self.advance();
                        let dt = if self.peek() == &Token::Signed {
                            self.advance();
                            DataType::Signed(Box::new(dt))
                        } else {
                            dt
                        };
                        if self.peek() == &Token::Unsigned {
                            self.advance();
                        }
                        Some(Box::new(dt))
                    }
                    // User-defined base type: typedef enum lc_state_t {...} or
                    // typedef enum pkg::type {...}
                    Token::Ident(name) => {
                        let name = *name;
                        self.advance();
                        let dtype = if self.peek() == &Token::Scope {
                            self.advance();
                            let type_name = self.expect_ident()?;
                            DataType::UserDefined(Symbol::intern(&format!(
                                "{}::{}",
                                name, type_name
                            )))
                        } else {
                            DataType::UserDefined(name)
                        };
                        Some(Box::new(dtype))
                    }
                    _ => None,
                };
                if base.is_some() && self.peek() == &Token::LBrack {
                    let er = self.parse_range()?;
                    let members = self.parse_enum_members()?;
                    if let Token::Ident(name) = self.peek() {
                        let name = *name;
                        self.advance();
                        (name, DataType::EnumType { base, members }, er, Vec::new())
                    } else {
                        return Err(self.err_with_code(
                            DiagCode::ExpectedToken,
                            "expected name after typedef enum",
                        ));
                    }
                } else {
                    let members = self.parse_enum_members()?;
                    if let Token::Ident(name) = self.peek() {
                        let name = *name;
                        self.advance();
                        (name, DataType::EnumType { base, members }, None, Vec::new())
                    } else {
                        return Err(self.err_with_code(
                            DiagCode::ExpectedToken,
                            "expected name after typedef enum",
                        ));
                    }
                }
            }
            Token::Bit => {
                self.advance();
                let mut dtype = DataType::Bit;
                if self.peek() == &Token::Signed {
                    self.advance();
                    dtype = DataType::Signed(Box::new(dtype));
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef bit",
                    ));
                }
            }
            Token::Byte => {
                self.advance();
                let mut dtype = DataType::Byte;
                if self.peek() == &Token::Signed {
                    self.advance();
                    dtype = DataType::Signed(Box::new(dtype));
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef byte",
                    ));
                }
            }
            Token::Shortint => {
                self.advance();
                let mut dtype = DataType::Shortint;
                if self.peek() == &Token::Signed {
                    self.advance();
                    dtype = DataType::Signed(Box::new(dtype));
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef shortint",
                    ));
                }
            }
            Token::Longint => {
                self.advance();
                let mut dtype = DataType::Longint;
                if self.peek() == &Token::Signed {
                    self.advance();
                    dtype = DataType::Signed(Box::new(dtype));
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef longint",
                    ));
                }
            }
            Token::Time => {
                self.advance();
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, DataType::Time, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef time",
                    ));
                }
            }
            Token::Int => {
                self.advance();
                let mut dtype = DataType::Int;
                if self.peek() == &Token::Signed {
                    self.advance();
                    dtype = DataType::Signed(Box::new(dtype));
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef int",
                    ));
                }
            }
            Token::Integer => {
                self.advance();
                let mut dtype = DataType::Integer;
                if self.peek() == &Token::Signed {
                    self.advance();
                    dtype = DataType::Signed(Box::new(dtype));
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef integer",
                    ));
                }
            }
            Token::Logic => {
                self.advance();
                let mut dtype = DataType::Logic;
                if self.peek() == &Token::Signed {
                    self.advance();
                    dtype = DataType::Signed(Box::new(dtype));
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef logic",
                    ));
                }
            }
            Token::Reg => {
                self.advance();
                let dtype = DataType::Logic;
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef reg",
                    ));
                }
            }
            Token::Struct => {
                self.advance();
                if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                    self.advance();
                }
                let members = self.parse_struct_body()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, DataType::StructType { members }, None, Vec::new())
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef struct",
                    ));
                }
            }
            Token::Union => {
                self.advance();
                if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                    self.advance();
                }
                let members = self.parse_struct_body()?;
                if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    (name, DataType::UnionType { members }, None, Vec::new())
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef union",
                    ));
                }
            }
            // User-defined base type: typedef some_type_t name; or
            // typedef some_type_t [range] name; or typedef pkg::type name;
            Token::Ident(_) => {
                let type_name = self.expect_ident()?;
                let mut dtype = DataType::UserDefined(type_name);
                if self.peek() == &Token::Scope {
                    self.advance();
                    let t = self.expect_ident()?;
                    dtype = DataType::UserDefined(Symbol::intern(&format!(
                        "{}::{}",
                        match &dtype {
                            DataType::UserDefined(s) => s.as_str(),
                            _ => "",
                        },
                        t
                    )));
                }
                // Class parameterization: typedef some_class #(.P(...), ...) name;
                // Parameter values diabaikan untuk DataType::UserDefined.
                if self.peek() == &Token::Hash {
                    self.advance();
                    if self.peek() == &Token::LParen {
                        self.skip_balanced_paren_light()?;
                    }
                }
                let range = if self.peek() == &Token::LBrack {
                    self.parse_range()?
                } else {
                    None
                };
                let extra_packed_dims = self.parse_extra_packed_dims()?;
                if matches!(self.peek(), Token::Semi) {
                    // `typedef name;` — alias ke NAMA SENDIRI (LRM 1800 §6.18:
                    // "identical alias"). Muncul di package yang di-include
                    // dua kali via guard berbeda (otbn_model_agent_pkg:
                    // `typedef otbn_model_item;` dengan tipe belum tersedia
                    // saat parse file tunggal). Registrasi no-op — JANGAN
                    // error; typedef lengkap sesungguhnya yang menang.
                    (type_name, dtype, None, Vec::new())
                } else if let Token::Ident(name) = self.peek() {
                    let name = *name;
                    self.advance();
                    // Queue typedef: `name [$]` / `name [$:N]` (unbounded /
                    // bounded queue). Ditandai `typedef_is_queue` agar var/port
                    // bertipe ini dimodelkan sebagai queue (bukan skalar) —
                    // pola umum DV OpenTitan (`typedef spi_data_t q_t [$];`).
                    while self.peek() == &Token::LBrack
                        && matches!(self.peek_ahead(1), Token::Dollar)
                    {
                        typedef_is_queue = true;
                        self.advance(); // [
                        self.advance(); // $
                        if self.peek() == &Token::Colon {
                            self.advance();
                            let _ = self.parse_expr(0);
                        }
                        self.expect(Token::RBrack)?;
                    }
                    (name, dtype, range, extra_packed_dims)
                } else {
                    return Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected name after typedef type",
                    ));
                }
            }
            _ => {
                return Err(
                    self.err_with_code(DiagCode::ExpectedToken, "expected type after typedef")
                )
            }
        };
        // Unpacked dims SETELAH nama typedef (`[]`, `[$]`, `[type]`, `[N]`)
        // — konsumsi untuk semua branch (logic/bit/int/enum/struct/user-defined).
        let (td_queue, td_dynamic) = self.skip_typedef_unpacked_dims()?;
        self.skip_semi();
        Ok(TypedefDecl {
            name,
            dtype,
            range,
            extra_packed_dims,
            is_queue: typedef_is_queue || td_queue,
            is_dynamic: td_dynamic,
        })
    }

    pub(crate) fn parse_type_expr(&mut self) -> Result<DataType, SimError> {
        let (dt, _range) = self.parse_type_expr_with_range()?;
        Ok(dt)
    }

    /// Sama seperti `parse_type_expr`, tapi range packed PERTAMA (`logic [7:0]`)
    /// dikembalikan (bukan dibuang) — dipakai default `parameter type T`.
    /// `DataType` tidak punya variant range, jadi range hidup di `ParamDecl.range`.
    /// Range lanjutan (`[a:b][c:d]`) tetap dibuang (perilaku lama).
    pub(crate) fn parse_type_expr_with_range(
        &mut self,
    ) -> Result<(DataType, Option<(Expr, Expr)>), SimError> {
        // `virtual <iface_type>` — tipe virtual interface (param class UVM,
        // mis. `uvm_config_db#(virtual alert_esc_if)::get(...)`). Marker
        // `virtual` dibuang; tipe interface diterjemahkan sbg UserDefined.
        if self.peek() == &Token::Virtual {
            self.advance();
            if let Token::Ident(name) = self.peek() {
                let name = *name;
                self.advance();
                // Type virtual interface parametrik: `virtual force_if#(.P(1),...)`
                // (param class UVM, mis. `uvm_config_db#(virtual force_if#(...))`).
                // Parametrik dibuang — tipe dipetakan ke UserDefined.
                if self.peek() == &Token::Hash {
                    let _ = self.parse_param_block()?;
                }
                return Ok((DataType::UserDefined(name), None));
            }
            return Err(self.err_with_code(
                DiagCode::ExpectedToken,
                "expected interface type after virtual",
            ));
        }
        let dt = match self.peek() {
            Token::Struct => {
                self.advance();
                if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                    self.advance();
                }
                DataType::StructType {
                    members: self.parse_struct_body()?,
                }
            }
            Token::Union => {
                self.advance();
                if matches!(self.peek(), Token::Ident(s) if s == "packed") {
                    self.advance();
                }
                DataType::UnionType {
                    members: self.parse_struct_body()?,
                }
            }
            Token::Bit => {
                self.advance();
                DataType::Bit
            }
            Token::Logic => {
                self.advance();
                DataType::Logic
            }
            Token::Int => {
                self.advance();
                DataType::Int
            }
            Token::Integer => {
                self.advance();
                DataType::Integer
            }
            Token::Byte => {
                self.advance();
                DataType::Byte
            }
            Token::Shortint => {
                self.advance();
                DataType::Shortint
            }
            Token::Longint => {
                self.advance();
                DataType::Longint
            }
            Token::Time => {
                self.advance();
                DataType::Time
            }
            Token::Reg => {
                self.advance();
                DataType::Logic
            }
            Token::Real => {
                self.advance();
                DataType::Real
            }
            Token::RealTime => {
                self.advance();
                DataType::Realtime
            }
            Token::String => {
                self.advance();
                DataType::String
            }
            Token::Ident(_) => {
                // PARSER-10: user-defined type, possibly scoped (pkg::type_name)
                let name = self.expect_ident()?;
                if self.peek() == &Token::Scope {
                    self.advance(); // ::
                    let _inner = self.expect_ident()?;
                    DataType::UserDefined(_inner)
                } else {
                    // Type parametrik `force_if#(.P(1),...)` — param dibuang,
                    // tipe dipetakan ke UserDefined (mis. `#(virtual x_if#(...))`).
                    if self.peek() == &Token::Hash {
                        let _ = self.parse_param_block()?;
                    }
                    DataType::UserDefined(name)
                }
            }
            _ => return Err(self.err_with_code(DiagCode::ExpectedToken, "expected type")),
        };
        // `.T ( logic [7:0] )` — arg type-param dgn packed range
        // (axi_cdc_dst.sv cva6: `logic [$bits(aw_chan_t)-1:0]`). DataType
        // tidak punya variant range — range PERTAMA dikembalikan ke pemanggil
        // (lebar default `parameter type`), sisanya dibuang seperti discards
        // parametrik `#(...)` di atas. Elaborator pakai range utk lebar
        // (WR0102 bila salah). Stopgap korpus, bukan semantik penuh.
        let mut first_range: Option<(Expr, Expr)> = None;
        if self.peek() == &Token::LBrack {
            if let Some(er) = self.parse_range()? {
                first_range = Some((er.msb, er.lsb));
            }
            while self.peek() == &Token::LBrack {
                let _ = self.parse_range()?;
            }
        }
        let base = if self.peek() == &Token::Signed {
            self.advance();
            DataType::Signed(Box::new(dt))
        } else if self.peek() == &Token::Unsigned {
            // `int unsigned` — unsigned = default, no-op.
            self.advance();
            dt
        } else {
            dt
        };
        Ok((base, first_range))
    }

    pub(crate) fn parse_param_list(&mut self, params: &mut Vec<ParamDecl>) -> Result<(), SimError> {
        let mut is_localparam = false;
        loop {
            match self.peek() {
                Token::Param | Token::Parameter => {
                    is_localparam = false;
                    self.advance();
                }
                Token::LocalParam => {
                    is_localparam = true;
                    self.advance();
                }
                _ => {}
            }

            // Skip optional type keyword (integer, int, reg, logic, bit, string, ...).
            // `signed`/`unsigned` di sini adalah MODIFIER (dikonsumsi di bawah,
            // bukan bagian list) agar `parameter signed int W` tidak salah-
            // parse: dulu `signed` dikonsumsi sbg "tipe" lalu `int` dianggap
            // NAMA → E1002 'expected RParen, found SW' (probe p18).
            let mut lead_sign: Option<bool> = None;
            if matches!(self.peek(), Token::Signed | Token::Unsigned) {
                lead_sign = Some(self.peek() == &Token::Signed);
                self.advance();
            }
            let mut type_ident = None;
            // ELAB-13 (6)/(13): rekam tipe keyword header ke `dtype` (dulu
            // dibuang). Tanpa ini `parameter int P` ber-dtype None sehingga
            // lebar override instance salah menyempitkannya (int harus tetap
            // 32 bit). `int`/`integer` hasilnya sama (32), tapi `byte`/
            // `shortint`/`logic` kini benar (8/16/1) bukan lebar literal default.
            let mut dtype: Option<DataType> = None;
            match self.peek() {
                Token::Integer => {
                    self.advance();
                    dtype = Some(DataType::Integer);
                }
                Token::Int => {
                    self.advance();
                    dtype = Some(DataType::Int);
                }
                Token::Reg | Token::Logic => {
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
                Token::String | Token::Real | Token::RealTime => {
                    self.advance();
                }
                Token::Ident(_)
                    if matches!(
                        self.peek_ahead(1),
                        Token::Ident(_) | Token::LBrack | Token::Scope
                    ) =>
                {
                    // User-defined type: ident followed by name, range, or ::
                    if let Token::Ident(s) = self.peek() {
                        type_ident = Some(*s);
                        self.advance();
                        // Handle scoped type: pkg::type
                        if self.peek() == &Token::Scope {
                            self.advance();
                            let _ = self.expect_ident();
                        }
                    }
                }
                _ => {}
            }

            // Modifier signed/unsigned SETELAH tipe (`int signed`, `logic unsigned`).
            let mut trail_sign: Option<bool> = None;
            if self.peek() == &Token::Signed {
                self.advance();
                trail_sign = Some(true);
            }
            if self.peek() == &Token::Unsigned {
                self.advance();
                trail_sign = Some(false);
            }

            // Parse optional range(s): [msb:lsb] or [msb:lsb][msb:lsb]...
            let mut range = None;
            if self.peek() == &Token::LBrack {
                self.advance();
                let msb = self.parse_expr(0)?;
                self.expect(Token::Colon)?;
                let lsb = self.parse_expr(0)?;
                self.expect(Token::RBrack)?;
                range = Some((msb, lsb));
                // Skip additional packed dimensions [a:b] (used in packed arrays like logic [3:0][1:0])
                while self.peek() == &Token::LBrack {
                    self.advance();
                    self.parse_expr(0)?;
                    self.expect(Token::Colon)?;
                    self.parse_expr(0)?;
                    self.expect(Token::RBrack)?;
                }
            }

            let tok = self.peek().clone();
            match tok {
                Token::Ident(_) | Token::Int | Token::Integer | Token::Type | Token::LBrack => {}
                _ => break,
            }

            let is_type_param = self.peek() == &Token::Type;
            if is_type_param {
                self.advance(); // consume 'type'
            }

            let name_tok = self.peek().clone();
            let name = match &name_tok {
                Token::Ident(s) => {
                    self.advance();
                    s.as_str().to_string()
                }
                Token::Int => {
                    self.advance();
                    "int".to_string()
                }
                Token::Integer => {
                    self.advance();
                    "integer".to_string()
                }
                _ => break,
            };

            // Type param dari header (module m #(parameter type T = int))
            // juga harus terdaftar agar `T x;` di body diparse sebagai deklarasi.
            if is_type_param {
                self.module_type_params.insert(Symbol::intern(&name));
            }

            // ELAB-13 (11): tanda pada param TANPA tipe eksplisit disimpan
            // terpisah (bukan Signed(Int)) agar lebar mengikuti nilai default.
            let mut implicit_sign: Option<bool> = None;
            if self.peek() == &Token::Signed {
                self.advance();
                implicit_sign = Some(true);
            }
            if self.peek() == &Token::Unsigned {
                self.advance();
                implicit_sign = Some(false);
            }

            // Skip unpacked array dimension(s) after name:
            // name [N] atau name [msb:lsb] (multi-dimensi diperbolehkan)
            while self.peek() == &Token::LBrack {
                self.advance(); // [
                let _ = self.parse_expr(0);
                if self.peek() == &Token::Colon {
                    self.advance();
                    let _ = self.parse_expr(0);
                }
                self.expect(Token::RBrack)?;
            }

            // Type default untuk `parameter type T = <type>` (mis. `T = int`,
            // `T = logic`). Dipakai elaborator untuk menghitung lebar deklarasi
            // `T x;` (int→32, logic→1, byte→8, dst) — sebelumnya selalu None
            // sehingga `T x;` jatuh ke fallback lebar 1.
            let mut type_default: Option<DataType> = None;
            let default = if self.peek() == &Token::BlockingAssign {
                self.advance();
                if is_type_param {
                    // Default type expression: logic [7:0], bit, int, dsb.
                    // Range packed (`[7:0]`) disimpan ke `ParamDecl.range`
                    // (field yang sama utk `parameter [7:0] W`) agar elaborator
                    // menghitung lebar `T` dari range — bukan fallback 1-bit.
                    // `parse_type_expr` biasa MEMBUANG range, jadi pakai varian
                    // yang mengembalikannya.
                    let (td, td_range) = self.parse_type_expr_with_range()?;
                    type_default = Some(td);
                    if range.is_none() {
                        range = td_range;
                    }
                    // For MVP, store dummy expression; width resolved in elaborator
                    Some(Expr::Value(Value::Decimal(0)))
                } else {
                    Some(self.parse_expr(0)?)
                }
            } else {
                None
            };

            // Use type_ident as UserDefined dtype if set. Tipe keyword
            // eksplisit di jalur header ini masih dibuang (ELAB-13 butir (6)).
            let resolved_dtype =
                dtype.or_else(|| type_ident.as_ref().map(|t| DataType::UserDefined(*t)));
            // Terapkan modifier signed/unsigned (lead/trail). Tipe keyword di
            // header masih dibuang (butir (6)), jadi `signed` hanya bisa
            // menjadi `implicit_sign` atau membungkus dtype user-defined.
            // `unsigned` tidak butuh pembungkus: signedness dtype
            // user-defined sudah false (`is_signed_type`).
            let resolved_dtype = match (resolved_dtype, lead_sign.or(trail_sign)) {
                (None, Some(sig)) => {
                    implicit_sign = Some(sig);
                    None
                }
                (Some(dt), Some(true)) => Some(DataType::Signed(Box::new(dt))),
                (Some(dt), Some(false)) => {
                    // DataType tak punya varian unsigned — catat di implicit_sign.
                    implicit_sign = Some(false);
                    Some(dt)
                }
                (dt, _) => dt,
            };

            params.push(ParamDecl {
                name: Symbol::intern(&name),
                dtype: resolved_dtype,
                range,
                default,
                is_localparam,
                is_type_param,
                type_default,
                implicit_sign,
            });

            if self.peek() == &Token::Comma {
                self.advance();
            } else {
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn parse_range(&mut self) -> Result<Option<ExprRange>, SimError> {
        self.expect(Token::LBrack)?;
        let msb = self.parse_expr(0)?;
        if self.peek() != &Token::Colon {
            // `[N]` — size-only, bukan `[msb:lsb]`. Normalkan ke `[N-1:0]`.
            self.expect(Token::RBrack)?;
            return Ok(Some(ExprRange {
                msb: Expr::BinaryOp {
                    op: BinaryOp::Sub,
                    lhs: Box::new(msb),
                    rhs: Box::new(Expr::Value(Value::Decimal(1))),
                },
                lsb: Expr::Value(Value::Decimal(0)),
            }));
        }
        self.expect(Token::Colon)?;
        let lsb = self.parse_expr(0)?;
        self.expect(Token::RBrack)?;
        Ok(Some(ExprRange { msb, lsb }))
    }

    /// Skip packed dimensions tambahan `[msb:lsb][msb:lsb]...` setelah range pertama.
    /// Dipakai di typedef agar `typedef logic [W-1:0][N-1:0] name;` tidak gagal parse.
    pub(crate) fn skip_extra_packed_dims(&mut self) -> Result<(), SimError> {
        let _ = self.parse_extra_packed_dims()?;
        Ok(())
    }

    /// Consume UNPACKED dimensions setelah nama typedef — `[]` (dynamic),
    /// `[$]` / `[$:N]` (queue), `[type_t]` / `[type_t:type_t]` (associative),
    /// `[N]` (fixed unpacked). Bentuk `typedef logic state_t[];`,
    /// `typedef logic [7:0] fq_t[$];`, `typedef data_t mem_t[addr_t];`
    /// (umum di DV OpenTitan). Isi bracket dilewati balance-aware terhadap
    /// bracket bersarang dan kurung ekspresi.
    /// Konsumsi dimensi unpacked SETELAH nama typedef (`[]`, `[$]`, `[type]`,
    /// `[N]`) dan kembalikan `(is_queue, is_dynamic)`: `[$]`/`[$:N]` → queue,
    /// `[]` → dynamic array. Sebelumnya bentuk queue/dynamic dibuang tanpa
    /// jejak sehingga `typedef logic [7:0] Q [$];` + `Q x;` dianggap skalar.
    pub(crate) fn skip_typedef_unpacked_dims(&mut self) -> Result<(bool, bool), SimError> {
        let mut is_queue = false;
        let mut is_dynamic = false;
        while self.peek() == &Token::LBrack {
            let first = self.peek_ahead(1).clone();
            if first == Token::Dollar {
                is_queue = true;
            } else if first == Token::RBrack {
                is_dynamic = true;
            }
            let mut depth: i64 = 0;
            loop {
                match self.peek() {
                    Token::Eof => {
                        return Err(self.err_with_code(
                            DiagCode::ExpectedToken,
                            "unexpected EOF in typedef unpacked dimension",
                        ))
                    }
                    Token::LBrack => {
                        depth += 1;
                        self.advance();
                    }
                    Token::RBrack => {
                        depth -= 1;
                        self.advance();
                        if depth <= 0 {
                            break;
                        }
                    }
                    _ => {
                        self.advance();
                    }
                }
            }
        }
        Ok((is_queue, is_dynamic))
    }

    /// Parse packed dimensions tambahan `[msb:lsb][msb:lsb]...` setelah range
    /// pertama dan kumpulkan sebagai `Vec<ExprRange>` — dipakai di `parse_typedef`
    /// agar width typedef multidimensi (`[4:0][4:0][W-1:0]`) bisa dihitung penuh.
    pub(crate) fn parse_extra_packed_dims(&mut self) -> Result<Vec<ExprRange>, SimError> {
        let mut dims = Vec::new();
        while self.peek() == &Token::LBrack {
            if self.peek_is_packed_dim() {
                if let Some(r) = self.parse_range()? {
                    dims.push(r);
                }
            } else {
                // Posisi ini adalah packed_dimension (SEBELUM nama variabel),
                // dan LRM 1800 §7.2.1 hanya mengizinkan `constant_range`
                // bertanda `[msb:lsb]`. Bentuk `[N]` / `[$]` / `[int]` di
                // sini adalah dimension UNPACKED yang salah tempat, bukan
                // packed. Sebelumnya bentuk itu "konsumsi dan buang" — hasil
                // diam-diam: lebar salah / tipu yang tak ketahuan (silent
                // miscompilation). Sekarang ditolak eksplisit; penulisan
                // yang benar menaruh dimension unpacked SETELAH nama:
                // `logic [7:0] m [0:3]`, bukan `logic [7:0] [3] m`.
                return Err(self.err(
                    "dimensi unpacked harus SETELAH nama variabel (LRM 1800 §7.3). \
                     contoh: 'logic [7:0] m [0:3]' — bukan 'logic [7:0] [3] m'",
                ));
            }
        }
        Ok(dims)
    }

    /// True jika token saat ini adalah packed dimension `[msb:lsb]` (bukan
    /// unpacked `[N]`, dynamic `[$]`, atau associative `[int]`).
    pub(crate) fn peek_is_packed_dim(&self) -> bool {
        if self.peek() != &Token::LBrack {
            return false;
        }
        let mut depth = 0usize;
        let mut i = 0usize;
        loop {
            match self.peek_ahead(i) {
                Token::LBrack => depth += 1,
                Token::RBrack => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return false;
                    }
                }
                Token::Colon if depth == 1 => return true,
                Token::Eof => return false,
                _ => {}
            }
            i += 1;
        }
    }

    /// True jika token saat ini adalah `[` yang berisi colon `:` pada
    /// kedalaman 1 (di luar kurung / bracket bersarang) — menandakan unpacked
    /// RANGE `[msb:lsb]` (mis. `[Width-1:0]`, `[Last:0]`, `[3:0]`), bukan
    /// size-expr `[N]`/`[Width]`, dynamic `[$]`, atau associative `[int]`.
    /// Scan token maju tanpa konsumsi (teknik sama dengan `peek_is_packed_dim`).
    ///
    /// Dipakai untuk memutuskan range-vs-size saat bound memakai ident
    /// (parameter / enum member) sehingga colon-nya tidak terlihat di posisi
    /// 1/2 — mis. `p1::lc_tx_t [PmEnLastPos-1:0] pinmux_hw_debug_en;` di rv_dm.
    pub(crate) fn peek_bracket_has_range_colon(&self) -> bool {
        if self.peek() != &Token::LBrack {
            return false;
        }
        let mut depth = 0usize;
        let mut i = 0usize;
        loop {
            match self.peek_ahead(i) {
                Token::LBrack | Token::LParen | Token::LBrace => depth += 1,
                Token::RBrack | Token::RParen | Token::RBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && i > 0 {
                        return false;
                    }
                }
                Token::Colon if depth == 1 => return true,
                Token::Eof => return false,
                _ => {}
            }
            i += 1;
        }
    }

    /// Deteksi pola tipe user-defined dgn packed range diikuti nama port:
    /// `foo_t [7:0] name` (peek saat ini = `foo_t`, peek_ahead(1) = `[`).
    /// Bracket berisi colon (range `[7:0]`) dan SETELAH `]` ada ident
    /// (nama port). Ini membedakan dari unpacked dim (`mat_a [8]` — tidak
    /// ada colon, setelah `]` adalah koma/`)`) sehingga ident pertama tidak
    /// salah dimakan sebagai nama port oleh inner loop.
    pub(crate) fn peek_packed_range_followed_by_ident(&self) -> bool {
        let mut depth = 0usize;
        let mut i = 1usize;
        let mut saw_colon = false;
        loop {
            match self.peek_ahead(i) {
                Token::LBrack | Token::LParen | Token::LBrace => depth += 1,
                Token::RBrack | Token::RParen | Token::RBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return saw_colon && matches!(self.peek_ahead(i + 1), Token::Ident(_));
                    }
                }
                Token::Colon if depth == 1 => saw_colon = true,
                Token::Eof => return false,
                _ => {}
            }
            i += 1;
        }
    }
}

#[cfg(test)]
mod tmp_decl_tests {
    fn lex_for_test(src: &str) -> Vec<(crate::lexer::Token, usize, usize)> {
        let mut lx = crate::lexer::Lexer::new(src);
        let mut out = Vec::new();
        loop {
            let (t, l, c) = lx.next_token();
            let done = matches!(t, crate::lexer::Token::Eof);
            out.push((t, l, c));
            if done {
                break;
            }
        }
        out
    }
    #[test]
    fn tmp_dump_user_defined_array_decl() {
        let src = "typedef struct packed { logic [3:0] a; } P;\nmodule tb;\n  P p_range [0:1];\n  P p_size [2];\n  P p_single;\n  logic [3:0] l_range [0:1];\nendmodule\n";
        // dump juga: parser Elaboration? tidak — hanya AST.
        let toks = lex_for_test(src);
        let mut p = crate::Parser::new(toks, "t.sv");
        let d = p.parse_design().expect("parse");
        let m = d.modules.first().expect("module");
        for it in &m.decls {
            for v in &it.names {
                eprintln!(
                    "TMPDECL name={} dtype={:?} array_range={:?} array_size={:?} range={:?} expr_range={:?} extra_packed={:?}",
                    v.name.as_str(), it.dtype, v.array_range, v.array_size_expr, v.range, v.expr_range, v.extra_packed_dims
                );
            }
        }
    }

    #[cfg(test)]
    mod checker_port_tests {
        use mivon_ast::types::{CheckerDecl, ModuleItem, PortDirection, Range};

        fn parse_checker(src: &str) -> CheckerDecl {
            let mut lx = crate::lexer::Lexer::new(src);
            let mut toks = Vec::new();
            loop {
                let (t, l, c) = lx.next_token();
                let done = matches!(t, crate::lexer::Token::Eof);
                toks.push((t, l, c));
                if done {
                    break;
                }
            }
            let mut p = crate::Parser::new(toks, "t.sv");
            let d = p.parse_design().expect("parse design");
            let m = d.modules.first().expect("has module");
            let cd = m
                .items
                .iter()
                .find_map(|it| match it {
                    ModuleItem::Checker(cd) => Some(cd.clone()),
                    _ => None,
                })
                .expect("expected ModuleItem::Checker in module items");
            cd
        }

        #[test]
        fn test_checker_ports_capture_direction_and_type() {
            let src = "module m;\n  checker chk(input logic a, output reg b, inout wire c, int d);\n    assert property (@(posedge a) b);\n  endchecker\nendmodule\n";
            let cd = parse_checker(src);
            assert_eq!(cd.name.as_str(), "chk");
            assert_eq!(cd.ports.len(), 4);

            // input logic a
            let p0 = &cd.ports[0];
            assert_eq!(p0.name.as_str(), "a");
            assert_eq!(p0.direction, PortDirection::Input);
            assert_eq!(p0.dtype_name.as_ref().map(|s| s.as_str()), Some("logic"));

            // output reg b
            let p1 = &cd.ports[1];
            assert_eq!(p1.name.as_str(), "b");
            assert_eq!(p1.direction, PortDirection::Output);
            assert_eq!(p1.dtype_name.as_ref().map(|s| s.as_str()), Some("reg"));

            // inout wire c
            let p2 = &cd.ports[2];
            assert_eq!(p2.name.as_str(), "c");
            assert_eq!(p2.direction, PortDirection::Inout);
            assert_eq!(p2.dtype_name.as_ref().map(|s| s.as_str()), Some("wire"));

            // int d (no explicit net type; 'int' is the type keyword itself)
            let p3 = &cd.ports[3];
            assert_eq!(p3.name.as_str(), "d");
            assert_eq!(p3.direction, PortDirection::Input); // default
            assert_eq!(p3.dtype_name.as_ref().map(|s| s.as_str()), Some("int"));
        }

        #[test]
        fn test_checker_ports_default_direction_input() {
            let src = "module m;\n  checker chk(a, b);\n  endchecker\nendmodule\n";
            let cd = parse_checker(src);
            assert_eq!(cd.ports.len(), 2);
            for p in &cd.ports {
                assert_eq!(p.direction, PortDirection::Input);
                assert_eq!(p.dtype_name, None);
            }
            assert_eq!(cd.ports[0].name.as_str(), "a");
            assert_eq!(cd.ports[1].name.as_str(), "b");
        }

        #[test]
        fn test_checker_ports_no_ports() {
            let src =
                "module m;\n  checker chk;\n    assert property (1'b1);\n  endchecker\nendmodule\n";
            let cd = parse_checker(src);
            assert!(cd.ports.is_empty());
            assert_eq!(cd.name.as_str(), "chk");
        }

        #[test]
        fn test_checker_ports_packed_range() {
            let src = "module m;\n  checker chk(logic [3:0] d, input [7:0] v);\n  endchecker\nendmodule\n";
            let cd = parse_checker(src);
            assert_eq!(cd.ports.len(), 2);
            let p0 = &cd.ports[0];
            assert_eq!(p0.name.as_str(), "d");
            assert_eq!(p0.direction, PortDirection::Input);
            assert_eq!(p0.dtype_name.as_ref().map(|s| s.as_str()), Some("logic"));
            assert_eq!(p0.packed_range, Some(Range { msb: 3, lsb: 0 }));
            let p1 = &cd.ports[1];
            assert_eq!(p1.name.as_str(), "v");
            assert_eq!(p1.direction, PortDirection::Input);
            assert_eq!(p1.dtype_name, None);
            assert_eq!(p1.packed_range, Some(Range { msb: 7, lsb: 0 }));
        }
    }
}
