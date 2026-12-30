use super::*;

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

}
