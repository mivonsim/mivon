use super::*;

impl Parser {
    pub(crate) fn parse_struct_body_impl(&mut self) -> Result<Vec<StructMember>, SimError> {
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
}
