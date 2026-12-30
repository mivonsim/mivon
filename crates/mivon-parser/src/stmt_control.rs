use super::*;

impl Parser {
    pub(crate) fn parse_procedural_localparam(&mut self) -> Result<Stmt, SimError> {
        self.advance(); // consume localparam/parameter/param
        let mut dtype = DataType::Logic;
        let mut kind = DeclKind::Logic;
        // Optional type keyword
        match self.peek() {
            Token::Int => {
                self.advance();
                dtype = DataType::Int;
                kind = DeclKind::Int;
            }
            Token::Integer => {
                self.advance();
                dtype = DataType::Integer;
                kind = DeclKind::Integer;
            }
            Token::Logic => {
                self.advance();
                dtype = DataType::Logic;
                kind = DeclKind::Logic;
            }
            Token::Bit => {
                self.advance();
                dtype = DataType::Bit;
            }
            Token::Byte => {
                self.advance();
                dtype = DataType::Byte;
            }
            Token::Shortint => {
                self.advance();
                dtype = DataType::Shortint;
            }
            Token::Longint => {
                self.advance();
                dtype = DataType::Longint;
            }
            Token::Time => {
                self.advance();
                dtype = DataType::Time;
            }
            Token::Reg => {
                self.advance();
                kind = DeclKind::Reg;
            }
            Token::Signed | Token::Unsigned => {
                self.advance();
            }
            _ => {}
        }
        // Konsumsi `signed`/`unsigned` modifier setelah type keyword jika belum
        // dikonsumsi di atas (mis. `localparam int unsigned` — `int` dikonsumsi
        // di arm Token::Int di atas, lalu `unsigned` tersisa).
        if matches!(self.peek(), Token::Signed | Token::Unsigned) {
            self.advance();
        }
        // Optional packed range [msb:lsb]
        let mut expr_range = None;
        if self.peek() == &Token::LBrack {
            self.advance();
            let msb = self.parse_expr(0)?;
            self.expect(Token::Colon)?;
            let lsb = self.parse_expr(0)?;
            self.expect(Token::RBrack)?;
            expr_range = Some(ExprRange { msb, lsb });
        }
        // Parameter name(s) with optional default
        let mut names = Vec::new();
        loop {
            let vline = self.peek_line();
            let vcol = self.peek_col();
            let name = self.expect_ident()?;
            let mut expr = None;
            if self.peek() == &Token::BlockingAssign {
                self.advance();
                expr = Some(self.parse_expr(0)?);
            }
            names.push(DeclVar {
                name,
                line: vline,
                col: vcol,
                range: None,
                expr_range: expr_range.clone(),
                array_range: None,
                array_size_expr: None,
                extra_unpacked_dims: vec![],
                extra_packed_dims: vec![],
                is_dynamic: false,
                is_queue: false,
                is_associative: false,
                assoc_key_type: None,
                is_rand: false,
                is_const: true,
                is_static: false,
                expr,
            });
            if self.peek() == &Token::Comma {
                self.advance();
            } else {
                break;
            }
        }
        self.skip_semi();
        Ok(Stmt::NamedBlock {
            name: Symbol::EMPTY,
            stmts: vec![],
            decls: vec![Decl { dtype, kind, names }],
        })
    }

    pub(crate) fn parse_if_stmt(&mut self) -> Result<Stmt, SimError> {
        self.advance();
        self.expect(Token::LParen)?;
        let cond = self.parse_expr(0)?;
        self.expect(Token::RParen)?;
        let true_branch = self.parse_stmt_block()?;
        let true_stmt = if true_branch.len() == 1 {
            true_branch.into_iter().next().unwrap()
        } else {
            Stmt::Block { stmts: true_branch }
        };
        let false_branch = if self.peek() == &Token::Else {
            self.advance();
            let fb = self.parse_stmt_block()?;
            Some(Box::new(if fb.len() == 1 {
                fb.into_iter().next().unwrap()
            } else {
                Stmt::Block { stmts: fb }
            }))
        } else {
            None
        };
        Ok(Stmt::IfElse {
            cond,
            true_branch: Box::new(true_stmt),
            false_branch,
        })
    }

    /// Ekspresi level transition bin covergroup: `[lo:hi]` (range) atau
    /// ekspresi biasa. Range direpresentasikan sbg RangeSelect dengan base 0
    /// (pola sama dengan label case-inside) — consumer mengenali pola ini.
    /// Contoh: `bins t = (0 => [1:15]);` (aes_cov_if).
    pub(crate) fn parse_bin_level_expr(&mut self) -> Result<Expr, SimError> {
        if self.peek() == &Token::LBrack {
            self.advance();
            let lo = self.parse_expr(0)?;
            self.expect(Token::Colon)?;
            let hi = self.parse_expr(0)?;
            self.expect(Token::RBrack)?;
            Ok(Expr::RangeSelect {
                expr: Box::new(Expr::Value(Value::Decimal(0))),
                msb: Box::new(hi),
                lsb: Box::new(lo),
            })
        } else {
            self.parse_expr(0)
        }
    }

    /// Konsumsi label statement `name :` bila ada (legal SV — label opsional
    /// di depan statement). Return true bila label dikonsumsi. Guard `::`
    /// agar `pkg::func()` call-statement tidak dianggap label.
    pub(crate) fn consume_stmt_label(&mut self) -> bool {
        if let Token::Ident(_) = self.peek() {
            if self.peek_ahead(1) == &Token::Colon && self.peek_ahead(2) != &Token::Scope {
                self.advance(); // label
                self.advance(); // ':'
                return true;
            }
        }
        false
    }

    pub(crate) fn parse_case_stmt(&mut self) -> Result<Stmt, SimError> {
        let is_casex = self.peek() == &Token::CaseX;
        let is_casez = self.peek() == &Token::CaseZ;
        // `inside` dapat muncul dalam dua bentuk:
        //   `case (x) inside`            — keyword setelah `(expr)`
        //   `unique/priority case (x) inside` — dipanggil setelah qualifier
        // Deteksi di depan `case` hanya menangkap bentuk tanpa qualifier;
        // deteksi setelah `(expr)` menangkap SEMUA bentuk termasuk yang
        // di-qualifier `unique`/`priority` (mis. dm_csrs OpenTitan).
        let mut is_case_inside = if self.peek() == &Token::Case {
            let saved = self.pos.get();
            self.advance();
            let is_inside = self.peek() == &Token::Inside;
            self.pos.set(saved);
            is_inside
        } else {
            false
        };
        self.advance();
        self.expect(Token::LParen)?;
        let expr = self.parse_expr(0)?;
        self.expect(Token::RParen)?;
        // Bentuk `case (x) inside` dan `unique case (x) inside`: token `inside`
        // muncul tepat setelah `(expr)` — konsumsi di sini.
        if !is_case_inside && self.peek() == &Token::Inside {
            self.advance();
            is_case_inside = true;
        }
        let mut items = Vec::new();
        let mut default = None;
        loop {
            if self.peek() == &Token::Endcase || self.peek() == &Token::Eof {
                break;
            }
            if self.peek() == &Token::Default {
                self.advance();
                // Bentuk `default;` (pemisah `;` tanpa kolon) valid di SV:
                // berarti default dengan statement kosong.
                if self.peek() == &Token::Semi {
                    self.advance();
                    default = Some(Box::new(Stmt::Block { stmts: Vec::new() }));
                } else {
                    self.expect(Token::Colon)?;
                    let stmts = self.parse_stmt_block()?;
                    default = Some(Box::new(Stmt::Block { stmts }));
                }
            } else {
                let mut labels = Vec::new();
                loop {
                    if is_case_inside && self.peek() == &Token::LBrack {
                        // Label range dalam case-inside: `[lo:hi]` (bukan bit-select).
                        // Representasikan sebagai RangeSelect dengan base 0 —
                        // elaborator CaseInside mengenali pola ini dan mengubahnya
                        // menjadi IrExpr::InsideRange.
                        self.advance();
                        let lo = self.parse_expr(0)?;
                        self.expect(Token::Colon)?;
                        let hi = self.parse_expr(0)?;
                        self.expect(Token::RBrack)?;
                        labels.push(Expr::RangeSelect {
                            expr: Box::new(Expr::Value(Value::Decimal(0))),
                            msb: Box::new(lo),
                            lsb: Box::new(hi),
                        });
                    } else {
                        labels.push(self.parse_expr(0)?);
                    }
                    if self.peek() == &Token::Comma {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(Token::Colon)?;
                let stmts = self.parse_stmt_block()?;
                items.push(CaseItem {
                    labels,
                    stmt: Box::new(Stmt::Block { stmts }),
                });
            }
        }
        self.expect(Token::Endcase)?;
        if is_case_inside {
            Ok(Stmt::CaseInside {
                expr,
                items,
                default,
            })
        } else if is_casex {
            Ok(Stmt::CaseX {
                expr,
                items,
                default,
            })
        } else if is_casez {
            Ok(Stmt::CaseZ {
                expr,
                items,
                default,
            })
        } else {
            Ok(Stmt::Case {
                expr,
                items,
                default,
            })
        }
    }

    pub(crate) fn parse_for_stmt(&mut self) -> Result<Stmt, SimError> {
        self.advance();
        self.expect(Token::LParen)?;
        let init = if self.peek() != &Token::Semi {
            // For-init typed decl: `int i = 0;` / `Type var = expr;` /
            // `flash_tgt_prefix_e j = TgtRd;`. User-defined type = peek=Ident
            // diikuti Ident (var name) — vs `for (var = expr; ...)` varname
            // diikuti `=`, atau `for (f(a); ...)` diikuti `(`.
            let is_for_type = matches!(
                self.peek(),
                Token::Int
                    | Token::Integer
                    | Token::Bit
                    | Token::Logic
                    | Token::Reg
                    | Token::Longint
                    | Token::Shortint
                    | Token::Byte
                    | Token::Time
            ) || matches!(self.peek(), Token::Ident(s) if s == "uint" || s == "sint")
                || (matches!(self.peek(), Token::Ident(_))
                    && matches!(self.peek_ahead(1), Token::Ident(_)));
            if is_for_type {
                self.advance();
                if self.peek() == &Token::Signed {
                    self.advance();
                }
                if self.peek() == &Token::Unsigned {
                    self.advance();
                }
                // Packed dimensions belong to the declaration type:
                // `for (bit [31:0] i = 0; ...)`.
                while self.peek() == &Token::LBrack {
                    self.advance();
                    let _ = self.parse_expr(0)?;
                    if self.peek() == &Token::Colon {
                        self.advance();
                        let _ = self.parse_expr(0)?;
                    }
                    self.expect(Token::RBrack)?;
                }
                let var = self.expect_ident()?;
                let init_val = if self.peek() == &Token::BlockingAssign {
                    self.advance();
                    Some(self.parse_expr(0)?)
                } else {
                    None
                };
                let stmt = if let Some(val) = init_val {
                    Stmt::BlockingAssign {
                        lhs: Expr::Ident {
                            name: var,
                            line: 0,
                            col: 0,
                        },
                        rhs: val,
                        delay: None,
                    }
                } else {
                    Stmt::Null
                };
                Some(Box::new(stmt))
            } else {
                let expr = self.parse_expr(0)?;
                let init_stmt = match self.peek() {
                    Token::BlockingAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        Stmt::BlockingAssign {
                            lhs: expr,
                            rhs,
                            delay: None,
                        }
                    }
                    _ => Stmt::Null,
                };
                Some(Box::new(init_stmt))
            }
        } else {
            None
        };
        // Multi-var init `int i = 0, j = 10;` (IEEE §12.8) — item lanjutan
        // dipisah koma. Bangun assignment utk tiap var (dulu hanya di-skip →
        // var ke-2 tak terdeklarasi: "signal 'j' not found"; probe x03).
        let mut extra_inits: Vec<Stmt> = Vec::new();
        while self.peek() == &Token::Comma {
            self.advance();
            while matches!(
                self.peek(),
                Token::Int
                    | Token::Integer
                    | Token::Bit
                    | Token::Logic
                    | Token::Reg
                    | Token::Longint
                    | Token::Shortint
                    | Token::Byte
                    | Token::Time
                    | Token::Signed
                    | Token::Unsigned
            ) {
                self.advance();
            }
            if self.peek() == &Token::LBrack {
                self.advance();
                let _ = self.parse_expr(0)?;
                self.expect(Token::Colon)?;
                let _ = self.parse_expr(0)?;
                self.expect(Token::RBrack)?;
            }
            // tipe user-defined `, StateEnumT t = ...`
            if matches!(self.peek(), Token::Ident(_))
                && matches!(self.peek_ahead(1), Token::Ident(_))
            {
                self.advance();
            }
            let vname = self.expect_ident()?;
            let vrhs = if self.peek() == &Token::BlockingAssign {
                self.advance();
                self.parse_expr(0)?
            } else {
                Expr::Value(Value::Decimal(0))
            };
            extra_inits.push(Stmt::BlockingAssign {
                lhs: Expr::Ident {
                    name: vname,
                    line: 0,
                    col: 0,
                },
                rhs: vrhs,
                delay: None,
            });
        }
        let init = if extra_inits.is_empty() {
            init
        } else {
            let mut all: Vec<Stmt> = Vec::new();
            if let Some(first) = init {
                all.push(*first);
            }
            all.extend(extra_inits);
            Some(Box::new(Stmt::Block { stmts: all }))
        };
        self.expect(Token::Semi)?;
        let cond = if self.peek() != &Token::Semi {
            Some(self.parse_expr(0)?)
        } else {
            None
        };
        self.expect(Token::Semi)?;
        let step = if self.peek() != &Token::RParen {
            // `parse_expr` consumes postfix `++`/`--` into a BinaryOp, which
            // would otherwise leave no assignment step and make the loop
            // condition repeat forever. Handle the common identifier form
            // before expression parsing so the loop variable is updated.
            if let Token::Ident(var) = self.peek().clone() {
                if matches!(self.peek_ahead(1), Token::Increment | Token::Decrement) {
                    let is_inc = matches!(self.peek_ahead(1), Token::Increment);
                    self.advance();
                    self.advance();
                    let op = if is_inc { BinaryOp::Add } else { BinaryOp::Sub };
                    Some(Box::new(Stmt::BlockingAssign {
                        lhs: Expr::Ident {
                            name: var,
                            line: 0,
                            col: 0,
                        },
                        rhs: Expr::BinaryOp {
                            op,
                            lhs: Box::new(Expr::Ident {
                                name: var,
                                line: 0,
                                col: 0,
                            }),
                            rhs: Box::new(Expr::Value(Value::Decimal(1))),
                        },
                        delay: None,
                    }))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let step = if step.is_some() {
            step
        } else if self.peek() != &Token::RParen {
            let expr = self.parse_expr(0)?;
            if self.peek() == &Token::Increment {
                self.advance();
                if let Expr::Ident { name: var, .. } = expr {
                    Some(Box::new(Stmt::BlockingAssign {
                        lhs: Expr::Ident {
                            name: var,
                            line: 0,
                            col: 0,
                        },
                        rhs: Expr::BinaryOp {
                            op: BinaryOp::Add,
                            lhs: Box::new(Expr::Ident {
                                name: var,
                                line: 0,
                                col: 0,
                            }),
                            rhs: Box::new(Expr::Value(Value::Decimal(1))),
                        },
                        delay: None,
                    }))
                } else {
                    None
                }
            } else if self.peek() == &Token::Decrement {
                self.advance();
                if let Expr::Ident { name: var, .. } = expr {
                    Some(Box::new(Stmt::BlockingAssign {
                        lhs: Expr::Ident {
                            name: var,
                            line: 0,
                            col: 0,
                        },
                        rhs: Expr::BinaryOp {
                            op: BinaryOp::Sub,
                            lhs: Box::new(Expr::Ident {
                                name: var,
                                line: 0,
                                col: 0,
                            }),
                            rhs: Box::new(Expr::Value(Value::Decimal(1))),
                        },
                        delay: None,
                    }))
                } else {
                    None
                }
            } else {
                let step_stmt = match self.peek() {
                    Token::BlockingAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        Stmt::BlockingAssign {
                            lhs: expr,
                            rhs,
                            delay: None,
                        }
                    }
                    Token::PlusAssign | Token::MinusAssign => {
                        let is_plus = self.peek() == &Token::PlusAssign;
                        let op = if is_plus {
                            BinaryOp::Add
                        } else {
                            BinaryOp::Sub
                        };
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        match expr {
                            Expr::Ident { name, .. } => Stmt::BlockingAssign {
                                lhs: Expr::Ident {
                                    name,
                                    line: 0,
                                    col: 0,
                                },
                                rhs: Expr::BinaryOp {
                                    op,
                                    lhs: Box::new(Expr::Ident {
                                        name,
                                        line: 0,
                                        col: 0,
                                    }),
                                    rhs: Box::new(rhs),
                                },
                                delay: None,
                            },
                            other => {
                                // Compound assign ke non-ident jarang di for-step.
                                drop(other);
                                Stmt::Null
                            }
                        }
                    }
                    _ => Stmt::Null,
                };
                Some(Box::new(step_stmt))
            }
        } else {
            None
        };
        // Multi-step `i++, j--` / `i += 1, t = t.next()` (IEEE §12.8) — sisa
        // step dipisah koma. Bangun statement (dulu hanya di-konsumsi/dibuang
        // → `j--` hilang; probe x03).
        let mut extra_steps: Vec<Stmt> = Vec::new();
        while self.peek() == &Token::Comma {
            self.advance();
            if let Token::Ident(var) = self.peek().clone() {
                self.advance();
                match self.peek() {
                    Token::Increment | Token::Decrement => {
                        let is_inc = self.peek() == &Token::Increment;
                        self.advance();
                        let op = if is_inc { BinaryOp::Add } else { BinaryOp::Sub };
                        extra_steps.push(Stmt::BlockingAssign {
                            lhs: Expr::Ident {
                                name: var,
                                line: 0,
                                col: 0,
                            },
                            rhs: Expr::BinaryOp {
                                op,
                                lhs: Box::new(Expr::Ident {
                                    name: var,
                                    line: 0,
                                    col: 0,
                                }),
                                rhs: Box::new(Expr::Value(Value::Decimal(1))),
                            },
                            delay: None,
                        });
                    }
                    Token::BlockingAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        extra_steps.push(Stmt::BlockingAssign {
                            lhs: Expr::Ident {
                                name: var,
                                line: 0,
                                col: 0,
                            },
                            rhs,
                            delay: None,
                        });
                    }
                    Token::PlusAssign | Token::MinusAssign => {
                        let op = if self.peek() == &Token::PlusAssign {
                            BinaryOp::Add
                        } else {
                            BinaryOp::Sub
                        };
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        extra_steps.push(Stmt::BlockingAssign {
                            lhs: Expr::Ident {
                                name: var,
                                line: 0,
                                col: 0,
                            },
                            rhs: Expr::BinaryOp {
                                op,
                                lhs: Box::new(Expr::Ident {
                                    name: var,
                                    line: 0,
                                    col: 0,
                                }),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        });
                    }
                    _ => {}
                }
            } else {
                let _ = self.parse_expr(0)?;
            }
        }
        let step = if extra_steps.is_empty() {
            step
        } else {
            let mut all: Vec<Stmt> = Vec::new();
            if let Some(first) = step {
                all.push(*first);
            }
            all.extend(extra_steps);
            Some(Box::new(Stmt::Block { stmts: all }))
        };
        self.expect(Token::RParen)?;
        let stmts = self.parse_stmt_block()?;
        Ok(Stmt::LoopFor {
            init,
            cond,
            step,
            stmts,
        })
    }

    pub(crate) fn parse_foreach_stmt(&mut self) -> Result<Stmt, SimError> {
        // Posisi keyword `foreach` (1-based) — diagnostic elaborator.
        let fline = self.peek_line();
        let fcol = self.peek_col();
        self.advance();
        self.expect(Token::LParen)?;
        let mut array_var = String::new();
        // Leading identifier
        array_var.push_str(self.expect_ident()?.as_str());
        loop {
            match self.peek() {
                Token::Scope => {
                    // Package-qualified arrays are valid foreach targets,
                    // e.g. `foreach (riscv_instr_pkg::supported_isa[i])`.
                    self.advance();
                    array_var.push_str("::");
                    array_var.push_str(self.expect_ident()?.as_str());
                }
                Token::Dot => {
                    self.advance();
                    array_var.push('.');
                    array_var.push_str(self.expect_ident()?.as_str());
                }
                Token::LBrack => {
                    // Determine if this bracket group is the LOOP-VAR group:
                    // contains only identifiers/commas and is immediately
                    // followed by `)`. Example:
                    //   `foreach(xbar_hosts[i].valid_devices[j])` — `[i]` is a
                    //   path-index (has expr), `[j]` is the loop-var group.
                    let save = self.pos.get();
                    self.advance(); // '['
                    let mut loop_group = true;
                    let mut depth = 1usize;
                    let mut n = 0usize;
                    let mut closed = false;
                    while depth > 0 {
                        match self.peek_ahead(n) {
                            Token::Ident(_) | Token::Comma => {
                                n += 1;
                            }
                            Token::RBrack => {
                                depth -= 1;
                                n += 1;
                                if depth == 0 {
                                    closed = true;
                                }
                            }
                            Token::LBrack => {
                                depth += 1;
                                n += 1;
                            }
                            _ => {
                                loop_group = false;
                                break;
                            }
                        }
                    }
                    if loop_group && closed && matches!(self.peek_ahead(n), Token::RParen) {
                        // Loop-var group terakhir.
                        self.pos.set(save);
                        self.advance(); // '['
                        let mut index_vars = Vec::new();
                        if self.peek() == &Token::Comma {
                            // Associative-array foreach syntax may omit the
                            // first key: `foreach (array[, value])`.
                            self.advance();
                        }
                        loop {
                            index_vars.push(self.expect_ident()?);
                            if self.peek() == &Token::Comma {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                        self.expect(Token::RBrack)?;
                        self.expect(Token::RParen)?;
                        let stmts = self.parse_stmt_block()?;
                        return Ok(Stmt::ForeachLoop {
                            array_var: Symbol::intern(&array_var),
                            index_vars,
                            stmts,
                            line: fline,
                            col: fcol,
                        });
                    }
                    // Path index group: `xbar_hosts[i]` — salin teks `[...]`.
                    self.pos.set(save);
                    self.advance(); // '['
                    array_var.push('[');
                    let mut depth = 1usize;
                    while depth > 0 && self.peek() != &Token::Eof {
                        match self.peek() {
                            Token::RBrack => {
                                depth -= 1;
                                self.advance();
                                array_var.push(']');
                            }
                            Token::LBrack => {
                                depth += 1;
                                self.advance();
                                array_var.push('[');
                            }
                            t => {
                                array_var.push_str(&format!("{}", t));
                                self.advance();
                            }
                        }
                    }
                }
                _ => break,
            }
        }
        // Fallback: tidak ada loop-var group eksplisit.
        self.expect(Token::RParen)?;
        let stmts = self.parse_stmt_block()?;
        Ok(Stmt::ForeachLoop {
            array_var: Symbol::intern(&array_var),
            index_vars: vec![],
            stmts,
            line: fline,
            col: fcol,
        })
    }

    pub(crate) fn parse_while_stmt(&mut self) -> Result<Stmt, SimError> {
        self.advance();
        self.expect(Token::LParen)?;
        let cond = self.parse_expr(0)?;
        self.expect(Token::RParen)?;
        let stmts = self.parse_stmt_block()?;
        Ok(Stmt::LoopWhile { cond, stmts })
    }

    pub(crate) fn parse_forever_stmt(&mut self) -> Result<Stmt, SimError> {
        self.advance();
        let stmts = self.parse_stmt_block()?;
        Ok(Stmt::LoopForever { stmts })
    }

    pub(crate) fn parse_repeat_stmt(&mut self) -> Result<Stmt, SimError> {
        self.advance();
        self.expect(Token::LParen)?;
        let count = self.parse_expr(0)?;
        self.expect(Token::RParen)?;
        let stmts = self.parse_stmt_block()?;
        Ok(Stmt::Repeat { count, stmts })
    }

    pub(crate) fn parse_fork_join(&mut self) -> Result<Stmt, SimError> {
        self.advance();
        // Named fork `fork : workers ... join_any` — label DIPERTAHANKAN via
        // NamedBlock (seperti `begin : foo`). Sebelumnya dibuang → `disable
        // workers` jatuh ke fallback kill-current dan join_any gantung
        // (temuan fuzz seed 51 vs iverilog yang lanjut).
        let mut fork_label: Option<Symbol> = None;
        if self.peek() == &Token::Colon {
            self.advance(); // consume ':'
            if let Token::Ident(name) = self.peek().clone() {
                fork_label = Some(name);
                self.advance(); // consume label name
            }
        }
        let mut processes = Vec::new();
        loop {
            match self.peek() {
                Token::Join => {
                    self.advance();
                    // Named join: `join : label_name` — skip label
                    if self.peek() == &Token::Colon {
                        self.advance();
                        if matches!(self.peek(), Token::Ident(_)) {
                            self.advance();
                        }
                    }
                    return Ok(Stmt::Fork {
                        processes,
                        join_type: JoinType::Join,
                        label: fork_label,
                    });
                }
                Token::JoinAny => {
                    self.advance();
                    // Named join_any: `join_any : label_name` — skip label
                    if self.peek() == &Token::Colon {
                        self.advance();
                        if matches!(self.peek(), Token::Ident(_)) {
                            self.advance();
                        }
                    }
                    return Ok(Stmt::Fork {
                        processes,
                        join_type: JoinType::JoinAny,
                        label: fork_label,
                    });
                }
                Token::JoinNone => {
                    self.advance();
                    // Named join_none: `join_none : label_name` — skip label
                    if self.peek() == &Token::Colon {
                        self.advance();
                        if matches!(self.peek(), Token::Ident(_)) {
                            self.advance();
                        }
                    }
                    return Ok(Stmt::Fork {
                        processes,
                        join_type: JoinType::JoinNone,
                        label: fork_label,
                    });
                }
                Token::Eof => {
                    return Err(
                        self.err_with_code(DiagCode::ExpectedToken, "unexpected EOF in fork block")
                    )
                }
                // DV style (macro wait/SPINWAIT): `fork ... end join` /
                // `... end join_any` — `end` sebelum join menutup block ENCLOSING
                // (fork tanpa begin di dalam begin luar). Toleransi: konsumsi
                // `end` bila join menyusul.
                Token::End
                    if matches!(
                        self.peek_ahead(1),
                        Token::Join | Token::JoinAny | Token::JoinNone
                    ) =>
                {
                    self.advance();
                }
                _ => {
                    processes.push(self.parse_stmt()?);
                }
            }
        }
    }

}
