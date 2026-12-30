use super::*;

impl Parser {
    pub(crate) fn parse_stmt_impl(&mut self) -> Result<Stmt, SimError> {
        if self.peek() == &Token::LParen && self.peek_ahead(1) == &Token::Star {
            self.skip_attribute();
            return self.parse_stmt();
        }
        // Named statement: `label: begin ... end`, `label: if (...) ...`,
        // `error: begin ... end` di blok fork/join (DV alert_reset_vseq,
        // i2c_base_vseq `wait_for_fatal_alert: begin`). Legal SV
        // (IEEE 1800 §22.4) — label opsional di depan statement. Label
        // di-buang (nama tidak dipakai engine); statement setelahnya
        // di-parse normal via rekursi. Guard `::` agar `pkg::func()`
        // call-statement tidak dianggap label.
        if matches!(self.peek(), Token::Ident(_))
            && self.peek_ahead(1) == &Token::Colon
            && self.peek_ahead(2) != &Token::Scope
        {
            self.advance(); // label
            self.advance(); // ':'
            return self.parse_stmt();
        }
        // Procedural static/automatic variable declaration:
        // `static SomeType cfg = pkg::type_id::create("x");` — pola umum DV
        // UVM di dalam blok initial. Sebelumnya `static` jatuh ke fallthrough
        // parse_primary_expr → "expected expression, found Static" → blok
        // desync dan statement berikutnya (mis. `uvm_config_db::set`) salah
        // di-parse sebagai instance. Static/auto hanyalah modifier; deklarasi
        // sisanya di-parse via parse_decl (termasuk `Type v = expr`).
        if matches!(self.peek(), Token::Static | Token::Auto) {
            let is_static = matches!(self.peek(), Token::Static);
            self.advance();
            let mut decl = self.parse_decl()?;
            if is_static {
                for var in &mut decl.names {
                    var.is_static = true;
                }
            }
            return Ok(Stmt::NamedBlock {
                name: Symbol::EMPTY,
                stmts: vec![],
                decls: vec![decl],
            });
        }
        // A typedef may be declared inside a procedural block (commonly in
        // verification code).  It has no runtime statement representation,
        // but must be consumed as one declaration so following statements
        // remain synchronized.
        if self.peek() == &Token::Typedef {
            let _ = self.parse_typedef()?;
            return Ok(Stmt::Null);
        }
        // Declaration statement in procedural block (e.g. `int index_x1;` or
        // `logic unused;` inside an always/initial block). Sebelumnya dibuang
        // sebagai `Stmt::Null`, sehingga variabel lokal di dalam loop body yang
        // di-unroll tidak pernah terdaftar (error "signal 'x' not found").
        // Sekarang disimpan sebagai `Stmt::NamedBlock` dengan `decls`, dan
        // elaborator mengumpulkan decls tersebut ke signal_map (lihat
        // `collect_procedural_decls` di elaborator/mod.rs).
        if self.is_decl_stmt_start() {
            let decl = self.parse_decl()?;
            return Ok(Stmt::NamedBlock {
                name: Symbol::EMPTY,
                stmts: vec![],
                decls: vec![decl],
            });
        }
        // Procedural localparam (e.g. `localparam logic [4:0] X = ...;` inside a
        // block). Disimpan sebagai `Stmt::NamedBlock` dengan `decls` (bukan
        // dibuang) agar `collect_procedural_decls` di elaborator mendaftarkan
        // nama tersebut — tanpa ini referensi ke localparam block-scoped
        // (`NumRounds` di otp_ctrl_scrmbl, pola `localparam` di dalam for-loop
        // body) menjadi "signal not found" (E2001). Nilai const dievaluasi
        // elaborator ke param context.
        if matches!(
            self.peek(),
            Token::Param | Token::Parameter | Token::LocalParam
        ) {
            return self.parse_procedural_localparam();
        }
        // Named assertion di level STATEMENT: `label: assert (prop);` —
        // ASSERT_* macros (prim_assert.sv) memperluas ke bentuk ini di dalam
        // blok initial/always (mis. `ASSERT_I(accelerate_regulators_power_up_time,
        // dv_hook inside {[0:3]})` di rglts_pdm_3p3v). Tanpa ini parser error
        // "expected expression, found Colon" dan file RTL tidak ter-parse.
        // Label assertion dibuang (nama tidak dipakai engine); isi assertion
        // di-parse normal sebagai Stmt::Assert/Assume/Cover.
        if matches!(self.peek(), Token::Ident(_))
            && self.peek_ahead(1) == &Token::Colon
            && matches!(
                self.peek_ahead(2),
                Token::Assert | Token::Assume | Token::Cover | Token::Expect
            )
        {
            self.advance(); // label
            self.advance(); // ':'
            return self.parse_immediate_assertion();
        }
        // Macro NON-EXPAND sbg statement (blok initial/always): `Ident(...)`
        // yang body argumen berisi `;` / `{...}` (constraint/randomize body dari
        // dv_macros `DV_CHECK_*`/`DV_SPINWAIT_*`, atau operator SVA dari
        // prim_assert `ASSERT(...)`). Macro TIDAK terdefinisi di preprocessor
        // per-file (OpenTitan meng-include global via fusesoc). Expr parser
        // TIDAK handle argumen tak-ekspresi → cascade "expected RParen" /
        // "expected instance name". Buang utuh — assertion/verification macro
        // tidak dipakai engine simulasi.
        if matches!(self.peek(), Token::Ident(_))
            && self.peek_ahead(1) == &Token::LParen
            && (matches!(
                self.peek(),
                Token::Ident(s)
                    if s.as_str() == "ASSERT" || s.as_str().starts_with("ASSERT_")
            ) || self.is_macro_constraint_call())
        {
            self.advance(); // ident
            self.skip_balanced_call();
            return Ok(Stmt::Null);
        }
        match self.peek() {
            Token::Assert | Token::Assume | Token::Cover | Token::Expect => {
                self.parse_immediate_assertion()
            }
            Token::Unique | Token::Priority | Token::Unique0 => {
                let qualifier = self.peek().clone();
                self.advance();
                match self.peek() {
                    Token::Case | Token::CaseX | Token::CaseZ => {
                        let stmt = self.parse_case_stmt()?;
                        // Kind dipertahankan (qualifier & kind ortogonal,
                        // LRM 1800 §12.5) — sebelumnya kind dibuang sehingga
                        // `priority casez` hanya exact-match (bug).
                        let (expr, items, default, kind) = match stmt {
                            Stmt::Case {
                                expr,
                                items,
                                default,
                            } => (expr, items, default, CaseKind::Plain),
                            Stmt::CaseX {
                                expr,
                                items,
                                default,
                            } => (expr, items, default, CaseKind::X),
                            Stmt::CaseZ {
                                expr,
                                items,
                                default,
                            } => (expr, items, default, CaseKind::Z),
                            _ => return Ok(stmt),
                        };
                        if qualifier == Token::Unique0 {
                            Ok(Stmt::Unique0Case {
                                expr,
                                items,
                                default,
                                kind,
                            })
                        } else if qualifier == Token::Unique {
                            Ok(Stmt::UniqueCase {
                                expr,
                                items,
                                default,
                                kind,
                            })
                        } else {
                            Ok(Stmt::PriorityCase {
                                expr,
                                items,
                                default,
                                kind,
                            })
                        }
                    }
                    Token::If => {
                        let stmt = self.parse_if_stmt()?;
                        match stmt {
                            Stmt::IfElse {
                                cond,
                                true_branch,
                                false_branch,
                            } => Ok(Stmt::IfElse {
                                cond,
                                true_branch,
                                false_branch,
                            }),
                            _ => Ok(stmt),
                        }
                    }
                    _ => {
                        let stmt = self.parse_if_stmt()?;
                        Ok(Stmt::IfElse {
                            cond: Expr::Value(Value::Decimal(1)),
                            true_branch: Box::new(stmt),
                            false_branch: None,
                        })
                    }
                }
            }
            Token::If => self.parse_if_stmt(),
            Token::Case | Token::CaseX | Token::CaseZ => self.parse_case_stmt(),
            Token::For => self.parse_for_stmt(),
            Token::Foreach => self.parse_foreach_stmt(),
            Token::While => self.parse_while_stmt(),
            Token::Forever => self.parse_forever_stmt(),
            Token::Repeat => self.parse_repeat_stmt(),
            Token::Fork => self.parse_fork_join(),
            Token::Dollar => self.parse_syscall(),
            Token::Return => {
                self.advance();
                if self.peek() == &Token::Semi {
                    // `return;` tanpa nilai (task / void function)
                    self.skip_semi();
                    Ok(Stmt::Return(None))
                } else {
                    let expr = self.parse_expr(0)?;
                    self.skip_semi();
                    Ok(Stmt::Return(Some(Box::new(expr))))
                }
            }
            Token::Break => {
                self.advance();
                self.skip_semi();
                Ok(Stmt::Break)
            }
            Token::Continue => {
                self.advance();
                self.skip_semi();
                Ok(Stmt::Continue)
            }
            Token::Disable => {
                self.advance();
                // `fork` adalah keyword (Token::Fork), bukan Ident — sama
                // seperti `wait fork` (LANG-29).
                if matches!(self.peek(), Token::Fork) {
                    self.advance();
                    self.skip_semi();
                    Ok(Stmt::Disable {
                        name: Symbol::intern("fork"),
                    })
                } else {
                    let name = self.expect_ident()?;
                    self.skip_semi();
                    Ok(Stmt::Disable { name })
                }
            }
            Token::Wait => {
                self.advance();
                // `fork` adalah keyword (Token::Fork), bukan Ident.
                if matches!(self.peek(), Token::Fork) {
                    self.advance();
                    self.skip_semi();
                    // LANG-29: `wait fork;` — varian khusus (bukan `wait (0)`
                    // yang juga menghasilkan Wait{cond:0,stmt:None}).
                    Ok(Stmt::WaitFork)
                } else {
                    self.expect(Token::LParen)?;
                    let cond = self.parse_expr(0)?;
                    self.expect(Token::RParen)?;
                    let single_stmt = self.parse_stmt_block()?.into_iter().next();
                    Ok(Stmt::Wait {
                        cond,
                        stmt: single_stmt.map(Box::new),
                    })
                }
            }
            Token::Begin => {
                // BUG FIX disable-label: `begin : foo` dipertahankan sebagai
                // NamedBlock (label sebelumnya dibuang → `disable foo`
                // membunuh sisa proses tanpa konsumen).
                let (stmts, label) = self.parse_stmt_block_named()?;
                match label {
                    Some(name) => Ok(Stmt::NamedBlock {
                        name,
                        stmts,
                        decls: vec![],
                    }),
                    None => Ok(Stmt::Block { stmts }),
                }
            }
            Token::Force => {
                self.advance();
                // L: latch boleh hierarkis: `force tb.dut.u_sig = value;`
                let lhs = self.parse_expr(0)?;
                self.expect(Token::BlockingAssign)?;
                let rhs = self.parse_expr(0)?;
                self.skip_semi();
                Ok(Stmt::Force { lhs, rhs })
            }
            Token::Release => {
                self.advance();
                // `release <hier>;` — ref hierarkis (Ident/Member/select).
                let expr = self.parse_expr(0)?;
                self.skip_semi();
                match &expr {
                    Expr::Ident { .. }
                    | Expr::MemberAccess { .. }
                    | Expr::BitSelect { .. }
                    | Expr::RangeSelect { .. }
                    | Expr::PartSelect { .. } => Ok(Stmt::Release { expr }),
                    _ => Err(self.err_with_code(
                        DiagCode::ExpectedToken,
                        "expected signal name after release",
                    )),
                }
            }
            Token::Deassign => {
                self.advance();
                let expr = self.parse_primary_expr()?;
                self.skip_semi();
                Ok(Stmt::Deassign { expr })
            }

            Token::At => {
                self.advance();
                // `@(...)` dan bare `@signal` (LRM 1800 §9.4.2): event control
                // boleh menyebut signal/ref hierarkis tanpa kurung —
                // `forever @cfg.in_reset begin ... end`.
                if self.peek() != &Token::LParen {
                    let expr = self.parse_expr(0)?;
                    let stmt = self.parse_stmt()?;
                    return Ok(Stmt::EventControl {
                        events: vec![SensitivityEvent::Level(expr)],
                        stmt: Some(Box::new(stmt)),
                    });
                }
                self.expect(Token::LParen)?;
                let events = self.parse_sensitivity_events()?;
                self.expect(Token::RParen)?;
                let stmt = self.parse_stmt()?;
                Ok(Stmt::EventControl {
                    events,
                    stmt: Some(Box::new(stmt)),
                })
            }

            Token::Do => {
                self.advance();
                let stmts = self.parse_stmt_block()?;
                self.expect(Token::While)?;
                self.expect(Token::LParen)?;
                let cond = self.parse_expr(0)?;
                self.expect(Token::RParen)?;
                self.skip_semi();
                Ok(Stmt::DoWhile { cond, stmts })
            }
            // F37: prefix `++lhs` / `--lhs` di level statement — setara postfix
            // `lhs++` (arm di bawah): assign `lhs = lhs ± 1`.
            Token::Increment | Token::Decrement => {
                let is_inc = matches!(self.peek(), Token::Increment);
                self.advance();
                let mut lhs = self.parse_primary_expr()?;
                // postfix lvalue: `++arr[i]`, `++obj.field`
                loop {
                    match self.peek() {
                        Token::LBrack => {
                            self.advance();
                            let first = self.parse_expr(0)?;
                            if self.peek() == &Token::Colon {
                                self.advance();
                                let second = self.parse_expr(0)?;
                                self.expect(Token::RBrack)?;
                                lhs = Expr::RangeSelect {
                                    expr: Box::new(lhs),
                                    msb: Box::new(first),
                                    lsb: Box::new(second),
                                };
                            } else {
                                self.expect(Token::RBrack)?;
                                lhs = Expr::BitSelect {
                                    expr: Box::new(lhs),
                                    index: Box::new(first),
                                };
                            }
                        }
                        Token::Dot => {
                            self.advance();
                            let member = self.expect_ident()?;
                            lhs = Expr::MemberAccess {
                                obj: Box::new(lhs),
                                field: member,
                            };
                        }
                        _ => break,
                    }
                }
                self.skip_semi();
                let rhs = Expr::BinaryOp {
                    op: if is_inc { BinaryOp::Add } else { BinaryOp::Sub },
                    lhs: Box::new(lhs.clone()),
                    rhs: Box::new(Expr::Value(Value::Decimal(1))),
                };
                Ok(Stmt::BlockingAssign {
                    lhs,
                    rhs,
                    delay: None,
                })
            }
            // Import statement inside task/function body: `import pkg::item;`
            // — skip (scope import, tidak berdampak simulasi).
            Token::Import => {
                self.advance();
                // Skip DPI-C import: `import "DPI-C" function ...;`
                if matches!(self.peek(), Token::StringLit(_)) {
                    while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                        self.advance();
                    }
                } else {
                    // `import pkg::*;` or `import pkg::item;`
                    while self.peek() != &Token::Semi && self.peek() != &Token::Eof {
                        self.advance();
                    }
                }
                self.skip_semi();
                Ok(Stmt::Null)
            }
            Token::Semi => {
                self.advance();
                Ok(Stmt::Null)
            }
            Token::Hash => {
                // Delay statement: #delay_stmt ... or #delay_val;
                // Ekspresi delay di-parse dgn min_prec=1: berhenti sebelum
                // `->` (implikasi, precedence 0) sehingga `#5 -> ev;` ter-parse
                // dst. delay=5 + statement EventTrigger — bukan delay `~5 | ev`
                // (sebelumnya `parse_expr(0)` menelan `->` sbg operator
                // implikasi → delay non-konstan dievaluasi 1, event hilang).
                // `||` (prec 1, guard `prec < min_prec`) tetap dikonsumsi.
                self.advance();
                let delay = self.parse_expr(1)?;
                let stmts = self.parse_stmt_block()?;
                if stmts.len() == 1 {
                    Ok(Stmt::Delay {
                        delay,
                        stmt: Box::new(stmts.into_iter().next().unwrap()),
                    })
                } else {
                    Ok(Stmt::Delay {
                        delay,
                        stmt: Box::new(Stmt::Block { stmts }),
                    })
                }
            }
            Token::WaitOrder => self.parse_wait_order(),
            Token::Arrow => {
                self.advance();
                let name = self.expect_ident()?;
                // Event hierarkis `-> evt.member;` (DV umum): konsumsi `.member`
                // . EventTrigger menyimpan nama dasar.
                while self.peek() == &Token::Dot {
                    self.advance();
                    // Nama member bisa api-indexed dsb — parse ekspresi sisa agar
                    // tidak tersesat (`.member[0]`, `.member.sub`).
                    let _ = self.expect_ident();
                    while matches!(self.peek(), Token::LBrack | Token::Dot) {
                        if self.peek() == &Token::LBrack {
                            let _ = self.skip_balanced_paren();
                        } else {
                            self.advance();
                            let _ = self.expect_ident();
                        }
                    }
                }
                self.skip_semi();
                Ok(Stmt::EventTrigger { name })
            }
            Token::Ident(ref s) if s == "randcase" => {
                self.advance();
                let mut items = Vec::new();
                loop {
                    let weight = self.parse_expr(0)?;
                    self.expect(Token::Colon)?;
                    let then_stmt = self.parse_stmt()?;
                    let w = const_eval_simple(&weight).unwrap_or(1) as u64;
                    items.push(RandCaseItem {
                        weight: w,
                        stmt: Box::new(then_stmt),
                    });
                    if self.peek() == &Token::Endcase {
                        self.advance();
                        break;
                    }
                    if self.peek() == &Token::Eof || self.peek() == &Token::RBrace {
                        break;
                    }
                    if self.peek() == &Token::Semi {
                        self.advance();
                    }
                    // Selain itu cursor sudah di awal item berikutnya (semi
                    // konsumsi internal) — lanjut iterasi berikutnya.
                }
                Ok(Stmt::RandCase { items })
            }
            Token::Ident(ref s) if s == "randsequence" => {
                self.advance();
                let mut productions = Vec::new();
                loop {
                    let is_endseq = matches!(self.peek(), Token::Ident(s) if s == "endsequence");
                    if is_endseq || self.peek() == &Token::Eof {
                        if matches!(self.peek(), Token::Ident(s) if s == "endsequence") {
                            self.advance();
                        }
                        break;
                    }
                    let prod_name = self.expect_ident()?;
                    self.expect(Token::Colon)?;
                    let mut items = Vec::new();
                    loop {
                        let stmt = self.parse_stmt()?;
                        let weight = if self.peek() == &Token::BlockingAssign {
                            self.advance();
                            let w_expr = self.parse_expr(0)?;
                            Some(const_eval_simple(&w_expr).unwrap_or(1) as u64)
                        } else {
                            None
                        };
                        items.push(RandSeqItem {
                            value: Box::new(stmt),
                            weight,
                        });
                        if self.peek() == &Token::Pipe {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.skip_semi();
                    productions.push(RandSeqProduction {
                        name: prod_name,
                        items,
                    });
                }
                Ok(Stmt::RandSequence { productions })
            }
            _ => {
                let mut lhs = self.parse_primary_expr()?;
                loop {
                    match self.peek() {
                        Token::LBrack => {
                            self.advance();
                            let first = self.parse_expr(0)?;
                            if self.peek() == &Token::Colon {
                                self.advance();
                                let second = self.parse_expr(0)?;
                                self.expect(Token::RBrack)?;
                                lhs = Expr::RangeSelect {
                                    expr: Box::new(lhs),
                                    msb: Box::new(first),
                                    lsb: Box::new(second),
                                };
                            } else if self.peek() == &Token::PlusColon {
                                self.advance();
                                let width = self.parse_expr(0)?;
                                self.expect(Token::RBrack)?;
                                lhs = Expr::PartSelect {
                                    expr: Box::new(lhs),
                                    base: Box::new(first),
                                    width: Box::new(width),
                                };
                            } else if self.peek() == &Token::MinusColon {
                                self.advance();
                                let width = self.parse_expr(0)?;
                                self.expect(Token::RBrack)?;
                                lhs = Expr::PartSelect {
                                    expr: Box::new(lhs),
                                    base: Box::new(Expr::BinaryOp {
                                        op: BinaryOp::Sub,
                                        lhs: Box::new(first.clone()),
                                        rhs: Box::new(Expr::BinaryOp {
                                            op: BinaryOp::Sub,
                                            lhs: Box::new(width.clone()),
                                            rhs: Box::new(Expr::Value(Value::Decimal(1))),
                                        }),
                                    }),
                                    width: Box::new(width),
                                };
                            } else {
                                self.expect(Token::RBrack)?;
                                lhs = Expr::BitSelect {
                                    expr: Box::new(lhs),
                                    index: Box::new(first),
                                };
                            }
                        }
                        Token::Dot => {
                            self.advance();
                            let member = self.expect_ident()?;
                            if self.peek() == &Token::LParen {
                                self.advance();
                                let mut args = Vec::new();
                                if self.peek() != &Token::RParen {
                                    loop {
                                        if self.peek() == &Token::Comma {
                                            // Empty positional arg (macro DV).
                                            args.push(Expr::Value(Value::Decimal(1)));
                                            self.advance();
                                            if self.peek() == &Token::RParen {
                                                break;
                                            }
                                            continue;
                                        }
                                        if self.peek() == &Token::Dot {
                                            // Named arg `.name(expr)` (LRM 1800 §10.6.1) —
                                            // pola UVM `obj.method(.arg(val), ...)`. Nama
                                            // dibuang, ekspresi dipertahankan (urutan).
                                            self.advance();
                                            self.expect_ident()?;
                                            self.expect(Token::LParen)?;
                                            let e = self.parse_expr(0)?;
                                            self.expect(Token::RParen)?;
                                            args.push(e);
                                        } else {
                                            if self.peek() == &Token::LParen {
                                                let mut depth = 0i32;
                                                let mut has_complex = false;
                                                let mut i = self.pos.get();
                                                while i < self.tokens.len() {
                                                    match self.tokens[i].0 {
                                                        Token::LParen => depth += 1,
                                                        Token::RParen => {
                                                            depth -= 1;
                                                            if depth < 0 {
                                                                break;
                                                            }
                                                        }
                                                        Token::Question | Token::Amp => {
                                                            has_complex = true
                                                        }
                                                        Token::Eof => break,
                                                        _ => {}
                                                    }
                                                    i += 1;
                                                }
                                                if has_complex {
                                                    let mut nested = 0i32;
                                                    while self.peek() != &Token::Eof {
                                                        match self.peek() {
                                                            Token::LParen => nested += 1,
                                                            Token::RParen if nested == 0 => break,
                                                            Token::RParen => nested -= 1,
                                                            Token::Comma if nested == 0 => break,
                                                            _ => {}
                                                        }
                                                        self.advance();
                                                    }
                                                    args.push(Expr::Value(Value::Decimal(1)));
                                                    if self.peek() == &Token::Comma {
                                                        self.advance();
                                                        continue;
                                                    }
                                                    break;
                                                }
                                            }
                                            args.push(self.parse_expr(0)?);
                                        }
                                        if self.peek() == &Token::Comma {
                                            self.advance();
                                        } else {
                                            break;
                                        }
                                    }
                                }
                                self.expect(Token::RParen)?;
                                let mut with_clause = None;
                                // `obj.method(...) with { ... }` — constraint-style
                                // clause (randomize). Parse body lalu ikat ke MethodCall.
                                if matches!(self.peek(), Token::Ident(s) if s == "with") {
                                    self.advance();
                                    let w = if self.peek() == &Token::LBrace {
                                        self.advance();
                                        let items = self.parse_constraint_items()?;
                                        let exprs: Vec<Expr> = items
                                            .into_iter()
                                            .filter_map(|item| match item {
                                                ConstraintItem::Expr(expr) => Some(expr),
                                                _ => None,
                                            })
                                            .collect();
                                        self.expect(Token::RBrace)?;
                                        exprs
                                            .into_iter()
                                            .reduce(|acc, e| Expr::BinaryOp {
                                                op: BinaryOp::LogicalAnd,
                                                lhs: Box::new(acc),
                                                rhs: Box::new(e),
                                            })
                                            .unwrap_or(Expr::Value(Value::Decimal(1)))
                                    } else {
                                        self.expect(Token::LParen)?;
                                        let e = self.parse_expr(0)?;
                                        self.expect(Token::RParen)?;
                                        e
                                    };
                                    with_clause = Some(Box::new(w));
                                }
                                lhs = Expr::MethodCall {
                                    obj: Box::new(lhs),
                                    method: member,
                                    args,
                                    with_clause,
                                };
                            } else {
                                lhs = Expr::MemberAccess {
                                    obj: Box::new(lhs),
                                    field: member,
                                };
                            }
                        }
                        _ => break,
                    }
                }
                match self.peek() {
                    Token::Increment => {
                        self.advance();
                        self.skip_semi();
                        let rhs = Expr::BinaryOp {
                            op: BinaryOp::Add,
                            lhs: Box::new(lhs.clone()),
                            rhs: Box::new(Expr::Value(Value::Decimal(1))),
                        };
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs,
                            delay: None,
                        })
                    }
                    Token::Decrement => {
                        self.advance();
                        self.skip_semi();
                        let rhs = Expr::BinaryOp {
                            op: BinaryOp::Sub,
                            lhs: Box::new(lhs.clone()),
                            rhs: Box::new(Expr::Value(Value::Decimal(1))),
                        };
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs,
                            delay: None,
                        })
                    }
                    Token::BlockingAssign => {
                        self.advance();
                        let delay = self.parse_intra_assign_delay()?;
                        // Chained assign: `a = b = val` → parse RHS expression,
                        // then check if next token is also `=` (chained).
                        let rhs = self.parse_expr(0)?;
                        if self.peek() == &Token::BlockingAssign {
                            // Chained: rhs is inner LHS, `= val` is inner assign.
                            // Parse inner assign manually (can't use parse_stmt_impl
                            // because cursor is past the inner LHS).
                            self.advance();
                            let inner_delay = self.parse_intra_assign_delay()?;
                            let inner_rhs = self.parse_expr(0)?;
                            self.skip_semi();
                            Ok(Stmt::Block {
                                stmts: vec![
                                    Stmt::BlockingAssign {
                                        lhs: rhs,
                                        rhs: inner_rhs.clone(),
                                        delay: inner_delay,
                                    },
                                    Stmt::BlockingAssign {
                                        lhs,
                                        rhs: inner_rhs,
                                        delay,
                                    },
                                ],
                            })
                        } else {
                            self.skip_semi();
                            Ok(Stmt::BlockingAssign { lhs, rhs, delay })
                        }
                    }
                    Token::NonBlockingAssign => {
                        if is_valid_lvalue(&lhs) {
                            self.advance();
                            let delay = self.parse_intra_assign_delay()?;
                            let rhs = self.parse_expr(0)?;
                            self.skip_semi();
                            Ok(Stmt::NonBlockingAssign { lhs, rhs, delay })
                        } else {
                            self.advance();
                            let rhs = self.parse_expr(8)?;
                            self.skip_semi();
                            Ok(Stmt::Expr {
                                expr: Expr::BinaryOp {
                                    op: BinaryOp::Le,
                                    lhs: Box::new(lhs),
                                    rhs: Box::new(rhs),
                                },
                            })
                        }
                    }
                    Token::PlusAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::Add,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::MinusAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::Sub,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::XorAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::BitXor,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::AndAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::BitAnd,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::OrAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::BitOr,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::MulAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::Mul,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::DivAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::Div,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::ModAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::Mod,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::ShlAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::Shl,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::ShrAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::Shr,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::ShlStreamAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::ShlStream,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    Token::SshrStreamAssign => {
                        self.advance();
                        let rhs = self.parse_expr(0)?;
                        self.skip_semi();
                        let lhs_copy = lhs.clone();
                        Ok(Stmt::BlockingAssign {
                            lhs,
                            rhs: Expr::BinaryOp {
                                op: BinaryOp::SshrStream,
                                lhs: Box::new(lhs_copy),
                                rhs: Box::new(rhs),
                            },
                            delay: None,
                        })
                    }
                    _ => {
                        self.skip_semi();
                        Ok(Stmt::Expr { expr: lhs })
                    }
                }
            }
        }
    }
}
