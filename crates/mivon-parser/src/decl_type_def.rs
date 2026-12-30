use super::*;

impl Parser {
    pub(crate) fn type_keyword_to_symbol(&mut self) -> Result<Symbol, SimError> {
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

}
