//! Parser — statement: blok, if/else, case (qualifier/casez/casex), loop
//! (for/while/do/repeat/forever/wait), event/delay/trigger, fork/join,
//! return/break/continue, var-decl, assert/assert-property, assignment
//! (`=`/`<=`/compound/incdec), escape hatch `@sv`. 1 file = 1 tanggung jawab.

use super::Parser;
use crate::ast::*;
use crate::lexer::Tok;
use crate::MvError;

impl Parser {
    /// Tangkap body `assert property ( … )` sebagai teks RAW.
    ///
    /// Prompt SVA (`|->`, `|=>`, `##`, `[*]`, `throughout`, `disable iff`)
    /// bukan token `.mv`, jadi teksnya diambil langsung dari source antara
    /// `(` dan `)` penutup terluar (bracket-depth aware) lalu di-emit 1:1.
    /// Dipakai dua kali: sebagai statement (di dalam `initial`/`always`)
    /// maupun sebagai MODULE ITEM — yang latter wajib LRM 1800 §14 karena
    /// `assert property` bersifat CONCURRENT (bukan statement prosedural).
    pub(crate) fn parse_assert_property_raw(&mut self) -> Result<String, MvError> {
        let (sl, sc) = self.pos_line(); // posisi `(` (belum di-*advance*)
        self.expect(&Tok::LParen)?;
        let mut depth = 1usize;
        loop {
            match self.peek() {
                Tok::Eof => {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "assert property tidak ditutup".to_string(),
                    ));
                }
                Tok::LParen => {
                    depth += 1;
                    self.advance();
                }
                Tok::RParen => {
                    let (l, c) = self.pos_line();
                    depth -= 1;
                    self.advance();
                    if depth == 0 {
                        let sliced = self.raw_slice(sl, sc, l, c + 1);
                        // E2001: event kontrol kosong `@()` — di-emit 1:1 jadi
                        // `assert property (@());` yang TIDAK sah di SV (LRM
                        // §16.12: kontrol event wajib punya ekspresi clocking)
                        // → hasil transpile tak parseable (fuzz bug_490d4c855149).
                        let norm: String = sliced.split_whitespace().collect::<Vec<_>>().join("");
                        if norm.contains("@()") {
                            return Err(MvError::new(
                                sl,
                                sc,
                                "assert property dengan event kontrol kosong `@()` — tulis ekspresi clocking, mis. `@(posedge clk)`".to_string(),
                            ));
                        }
                        return Ok(sliced);
                    }
                }
                _ => {
                    self.advance();
                }
            }
        }
    }

    /// Parse satu label `case inside`: rentang `[lo:hi]` atau nilai tunggal.
    /// `[` di posisi label SELALU pembuka rentang (bukan bit-select — tak ada
    /// base); tanpa `:` ditolak dengan pesan jelas (bukan ditebak diam-diam).
    pub(crate) fn parse_inside_label(&mut self) -> Result<InsideItem, MvError> {
        if self.eat(&Tok::LBrack) {
            let lo = self.parse_expr()?;
            if !self.eat(&Tok::Colon) {
                let (l, c) = self.pos_line();
                return Err(MvError::new(
                    l,
                    c,
                    "label 'case inside' berbentuk nilai atau rentang '[lo:hi]' — \
                     '[' tanpa ':' tidak sah di sini"
                        .to_string(),
                ));
            }
            let hi = self.parse_expr()?;
            self.expect(&Tok::RBrack)?;
            return Ok(InsideItem::Range(lo, hi));
        }
        Ok(InsideItem::Value(self.parse_expr()?))
    }

    /// F26: parse body `case (...)` setelah keyword — items `val: stmt`,
    /// `a, b: stmt`, dan `default: stmt`. `qual` = priority/unique/unique0
    /// (None utk biasa), `kind` = "case"/"casez"/"casex".
    /// Bila setelah `)` ada keyword `inside`, parse body `case inside`
    /// (label nilai `[lo:hi]` rentang) → `Stmt::CaseInside`.
    pub(crate) fn parse_case_body(
        &mut self,
        qual: Option<String>,
        kind: String,
    ) -> Result<Stmt, MvError> {
        // Posisi yang dipakai untuk E2013: keyword `case`/`casez`/`casex`
        // sudah dimakan pemanggil, jadi caret menunjuk `(` — cukup untuk
        // menunjuk blok case yang salah.
        let (line, col) = self.pos_line();
        self.expect(&Tok::LParen)?;
        let expr = self.parse_expr()?;
        self.expect(&Tok::RParen)?;
        // `case (x) inside { ... }` — membership + rentang (LRM 1800 §12.5).
        // `inside` di sini keyword struktural (bukan operator constraint).
        let is_inside = self.eat(&Tok::Inside);
        self.expect(&Tok::LBrace)?;
        let mut default: Option<Box<Stmt>> = None;
        if is_inside {
            let mut items = Vec::new();
            while !self.eat(&Tok::RBrace) {
                if self.eat(&Tok::Default) {
                    self.expect(&Tok::Colon)?;
                    default = Some(Box::new(self.parse_stmt()?));
                } else {
                    let mut vals = vec![self.parse_inside_label()?];
                    while self.eat(&Tok::Comma) {
                        vals.push(self.parse_inside_label()?);
                    }
                    self.expect(&Tok::Colon)?;
                    let body = self.parse_stmt()?;
                    items.push((vals, body));
                }
            }
            return Ok(Stmt::CaseInside {
                expr,
                items,
                default,
                qual,
                line,
                col,
            });
        }
        let mut items = Vec::new();
        while !self.eat(&Tok::RBrace) {
            if self.eat(&Tok::Default) {
                self.expect(&Tok::Colon)?;
                default = Some(Box::new(self.parse_stmt()?));
            } else {
                let mut vals = vec![self.parse_expr()?];
                while self.eat(&Tok::Comma) {
                    vals.push(self.parse_expr()?);
                }
                self.expect(&Tok::Colon)?;
                let body = self.parse_stmt()?;
                items.push((vals, body));
            }
        }
        Ok(Stmt::Case {
            expr,
            items,
            default,
            qual,
            kind,
            line,
            col,
        })
    }

    pub(crate) fn parse_stmt_block(&mut self) -> Result<Vec<Stmt>, MvError> {
        self.expect(&Tok::LBrace)?;
        let mut stmts = Vec::new();
        while !self.eat(&Tok::RBrace) {
            stmts.push(self.parse_stmt()?);
        }
        Ok(stmts)
    }

    // ── Statements ──
    pub(crate) fn parse_stmt(&mut self) -> Result<Stmt, MvError> {
        match self.peek().clone() {
            Tok::LBrace => {
                let body = self.parse_stmt_block()?;
                Ok(Stmt::Block(body))
            }
            // F47: `label : { stmt* }` — blok bernama. Pola ident diikuti
            // `:` lalu `{` hanya valid di sini (case arm di-parse via
            // parse_case_body, labeled statement tidak didukung `.mv`).
            Tok::Ident(_)
                if matches!(self.peek_at(1), Tok::Colon)
                    && matches!(self.peek_at(2), Tok::LBrace) =>
            {
                let name = self.expect_ident()?;
                self.expect(&Tok::Colon)?;
                let stmts = self.parse_stmt_block()?;
                Ok(Stmt::NamedBlock { name, stmts })
            }
            Tok::If => {
                self.advance();
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let then = self.parse_stmt()?;
                let els = if self.eat(&Tok::Else) {
                    Some(Box::new(self.parse_stmt()?))
                } else {
                    None
                };
                Ok(Stmt::If {
                    cond,
                    then: Box::new(then),
                    els,
                    qual: None,
                })
            }
            // Qualifier `priority`/`unique`/`unique0` + `if` (F71) atau
            // `case`/`casez`/`casex` (F26). Qualifier & kind ortogonal.
            Tok::Priority | Tok::Unique | Tok::Unique0 => {
                let qual = match self.peek() {
                    Tok::Priority => "priority",
                    Tok::Unique => "unique",
                    _ => "unique0",
                }
                .to_string();
                self.advance();
                // F71: `unique if (c) ...` / `priority if` / `unique0 if`.
                if self.eat(&Tok::If) {
                    self.expect(&Tok::LParen)?;
                    let cond = self.parse_expr()?;
                    self.expect(&Tok::RParen)?;
                    let then = self.parse_stmt()?;
                    let els = if self.eat(&Tok::Else) {
                        Some(Box::new(self.parse_stmt()?))
                    } else {
                        None
                    };
                    return Ok(Stmt::If {
                        cond,
                        then: Box::new(then),
                        els,
                        qual: Some(qual),
                    });
                }
                let kind = match self.peek() {
                    Tok::Case => "case",
                    Tok::Casez => "casez",
                    Tok::Casex => "casex",
                    _ => {
                        let (l, c) = self.pos_line();
                        return Err(MvError::new(
                            l,
                            c,
                            "diharapkan 'if'/'case'/'casez'/'casex' setelah qualifier".to_string(),
                        ));
                    }
                }
                .to_string();
                self.advance();
                self.parse_case_body(Some(qual), kind)
            }
            Tok::Casez | Tok::Casex => {
                let kind = match self.peek() {
                    Tok::Casez => "casez",
                    _ => "casex",
                }
                .to_string();
                self.advance();
                self.parse_case_body(None, kind)
            }
            Tok::Case => {
                self.advance();
                self.parse_case_body(None, "case".to_string())
            }
            Tok::For => {
                self.advance();
                let var = self.expect_ident()?;
                self.expect(&Tok::In)?;
                let from = self.parse_expr()?;
                self.expect(&Tok::DotDot)?;
                let to = self.parse_expr()?;
                let step = self.parse_optional_step()?;
                let body = self.parse_stmt()?;
                Ok(Stmt::For {
                    var,
                    from,
                    to,
                    step,
                    body: Box::new(body),
                })
            }
            Tok::While => {
                self.advance();
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let body = self.parse_stmt()?;
                Ok(Stmt::While {
                    cond,
                    body: Box::new(body),
                })
            }
            // F38: `do { body } while (cond)` — loop post-test.
            Tok::Do => {
                self.advance();
                let body = self.parse_stmt()?;
                self.expect(&Tok::While)?;
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                self.eat(&Tok::Semi);
                Ok(Stmt::DoWhile {
                    cond,
                    body: Box::new(body),
                })
            }
            // F38: event trigger `->ev` — memicu event named (emisi `-> ev;`).
            // Target HANYA ident: parser SV `Stmt::EventTrigger` menerima nama
            // ident saja (`expect_ident`), jadi `-> obj.sig`/`-> q[0]` ditolak
            // di level .mv dengan error jelas — bukan SV invalid hasil generate.
            Tok::Arrow | Tok::Emit => {
                // `-> ev` (SV) ≡ `emit ev` (DSL)
                self.advance();
                let (l, c) = self.pos_line();
                let name = self.expect_ident()?;
                self.eat(&Tok::Semi);
                Ok(Stmt::EventTrigger(Expr::Ident(name, l, c)))
            }
            // `foreach (arr[i]) { body }` — loop elemen array unpacked
            Tok::Foreach => {
                self.advance();
                self.expect(&Tok::LParen)?;
                let arr = self.expect_ident()?;
                let mut inds = Vec::new();
                while self.eat(&Tok::LBrack) {
                    inds.push(self.expect_ident()?);
                    self.expect(&Tok::RBrack)?;
                }
                self.expect(&Tok::RParen)?;
                let body = self.parse_stmt()?;
                Ok(Stmt::Foreach {
                    arr,
                    inds,
                    body: Box::new(body),
                })
            }
            // F39: `fork { stmt* } { stmt* } ... join / join_any / join_none`
            // — branch konkurren, masing-masing blok `{ ... }`. Diakhiri salah
            // satu keyword join (bukan `}` lagi).
            Tok::Fork => {
                self.advance();
                let mut branches = Vec::new();
                loop {
                    match self.peek() {
                        Tok::Join | Tok::JoinAny | Tok::JoinNone => break,
                        Tok::LBrace => {
                            let b = self.parse_stmt_block()?;
                            branches.push(Stmt::Block(b));
                        }
                        _ => {
                            let (l, c) = self.pos_line();
                            return Err(MvError::new(
                                l,
                                c,
                                "tiap branch fork harus blok '{ ... }' — diakhiri 'join'/'join_any'/'join_none'".to_string(),
                            ));
                        }
                    }
                }
                let join = match self.peek() {
                    Tok::Join => {
                        self.advance();
                        ForkJoin::Join
                    }
                    Tok::JoinAny => {
                        self.advance();
                        ForkJoin::JoinAny
                    }
                    Tok::JoinNone => {
                        self.advance();
                        ForkJoin::JoinNone
                    }
                    _ => {
                        let (l, c) = self.pos_line();
                        return Err(MvError::new(
                            l,
                            c,
                            "diharapkan 'join' / 'join_any' / 'join_none' setelah blok fork"
                                .to_string(),
                        ));
                    }
                };
                Ok(Stmt::Fork { branches, join })
            }
            Tok::Repeat => {
                self.advance();
                self.expect(&Tok::LParen)?;
                let count = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let body = self.parse_stmt()?;
                Ok(Stmt::Repeat {
                    count,
                    body: Box::new(body),
                })
            }
            Tok::Forever => {
                self.advance();
                let body = self.parse_stmt()?;
                Ok(Stmt::Forever(Box::new(body)))
            }
            // `wait (c) { }` (SV) ≡ `await (c) { }` (DSL);
            // `wait fork;` (SV) ≡ `await all;` (DSL)
            Tok::Wait | Tok::Await => {
                self.advance();
                // F45: `wait fork;` — varian khusus tanpa paren (seperti SV).
                if matches!(self.peek(), Tok::Fork) {
                    self.advance();
                    self.eat(&Tok::Semi);
                    return Ok(Stmt::WaitFork);
                }
                // DSL: `await all` — alias `wait fork`.
                if self.is_ident("all") {
                    self.advance();
                    self.eat(&Tok::Semi);
                    return Ok(Stmt::WaitFork);
                }
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let body = self.parse_stmt()?;
                Ok(Stmt::Wait {
                    cond,
                    body: Box::new(body),
                })
            }
            // F45: `disable fork;` / `disable <label>;` — DSL: `stop fork` / `stop <label>`
            Tok::Disable | Tok::Stop => {
                self.advance();
                let name = if matches!(self.peek(), Tok::Fork) {
                    self.advance();
                    "fork".to_string()
                } else {
                    self.expect_ident()?
                };
                self.eat(&Tok::Semi);
                Ok(Stmt::Disable { name })
            }
            // F46: `force lhs = rhs;` — DSL: `override lhs = rhs`
            // (lhs pola lvalue: ident/member/index)
            Tok::Force | Tok::Override => {
                self.advance();
                let (l, c) = self.pos_line();
                let lhs = self.parse_postfix_expr_stmt()?;
                self.expect(&Tok::BlockingAssign)?;
                let rhs = self.parse_expr()?;
                self.eat(&Tok::Semi);
                Ok(Stmt::Force {
                    lhs,
                    rhs,
                    line: l,
                    col: c,
                })
            }
            // F46: `release target;` — DSL: `restore target`
            Tok::Release | Tok::Restore => {
                self.advance();
                let target = self.parse_postfix_expr_stmt()?;
                self.eat(&Tok::Semi);
                Ok(Stmt::Release { target })
            }
            Tok::At => {
                self.advance();
                self.expect(&Tok::LParen)?;
                let expr = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                // Body opsional: `@(event)` tanpa statement berikutnya = event
                // control statement tunggal (SV: `repeat (n) @(posedge clk);`).
                let body = if matches!(self.peek(), Tok::RBrace | Tok::Semi | Tok::Else) {
                    None
                } else {
                    Some(Box::new(self.parse_stmt()?))
                };
                Ok(Stmt::Event { expr, body })
            }
            Tok::Hash => {
                self.advance();
                let amt = self.parse_expr()?;
                // Delay tanpa body (`#100` di akhir method/block) = delay-only
                let body = if matches!(self.peek(), Tok::RBrace) {
                    Stmt::Block(Vec::new())
                } else {
                    self.parse_stmt()?
                };
                Ok(Stmt::Delay {
                    amt,
                    body: Box::new(body),
                })
            }
            Tok::Return => {
                let (l, c) = self.pos_line();
                self.advance();
                let v = if matches!(self.peek(), Tok::RBrace) || matches!(self.peek(), Tok::Semi) {
                    None
                } else {
                    Some(self.parse_expr()?)
                };
                self.eat(&Tok::Semi);
                Ok(Stmt::Return(v, l, c))
            }
            Tok::Break => {
                let (l, c) = self.pos_line();
                self.advance();
                self.eat(&Tok::Semi);
                Ok(Stmt::Break(l, c))
            }
            Tok::Continue => {
                let (l, c) = self.pos_line();
                self.advance();
                self.eat(&Tok::Semi);
                Ok(Stmt::Continue(l, c))
            }
            Tok::Var => {
                let (l, c) = self.pos_line();
                self.advance();
                let mut names = vec![self.expect_ident()?];
                while self.eat(&Tok::Comma) {
                    names.push(self.expect_ident()?);
                }
                self.expect(&Tok::Colon)?;
                let ty = self.parse_type()?;
                let init = if self.eat(&Tok::BlockingAssign) {
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                Ok(Stmt::VarDecl {
                    names,
                    ty,
                    init,
                    line: l,
                    col: c,
                })
            }
            Tok::Assert => {
                self.advance();
                // `assert property (...)` — concurrent assertion. Body diambil
                // RAW (teks persis `(...)`) karena berisi operator SVA (`|->`,
                // `##`, `[*]`) yang bukan token .mv. Emisi 1:1 (MIVON-HDL.md §7.2).
                if self.is_ident("property") {
                    self.advance();
                    // Check if it's a structured SVA property expression (F85)
                    // Try structured parsing first, but fall back to raw on failure.
                    // Also use raw if it starts with `@` (event control like `@(posedge clk)`).
                    if self.peek() == &Tok::LParen {
                        // Peek ahead to see if it's an event control `@(...)`
                        let save = self.pos;
                        self.advance(); // consume `(`
                        let use_raw = matches!(self.peek(), Tok::At);
                        self.pos = save; // restore position

                        if use_raw {
                            // Event control form: `@(posedge clk) ...` — use raw parsing
                            let raw = self.parse_assert_property_raw()?;
                            return Ok(Stmt::AssertProperty(raw));
                        }

                        // Try structured parsing
                        self.advance();
                        let prop = self.parse_sva_prop_expr()?;
                        self.expect(&Tok::RParen)?;
                        let pass = if matches!(self.peek(), Tok::Else)
                            || matches!(self.peek(), Tok::RBrace)
                        {
                            None
                        } else {
                            Some(Box::new(self.parse_stmt()?))
                        };
                        let fail = if self.eat(&Tok::Else) {
                            Some(Box::new(self.parse_stmt()?))
                        } else {
                            None
                        };
                        let (l, c) = self.pos_line();
                        return Ok(Stmt::AssertPropertyStruct {
                            prop: Box::new(prop),
                            pass,
                            fail,
                            line: l,
                            col: c,
                        });
                    }
                    // Fallback to raw
                    let raw = self.parse_assert_property_raw()?;
                    return Ok(Stmt::AssertProperty(raw));
                }
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let pass = if matches!(self.peek(), Tok::Else) || matches!(self.peek(), Tok::RBrace)
                {
                    None
                } else {
                    Some(Box::new(self.parse_stmt()?))
                };
                let fail = if self.eat(&Tok::Else) {
                    Some(Box::new(self.parse_stmt()?))
                } else {
                    None
                };
                Ok(Stmt::Assert { cond, pass, fail })
            }
            Tok::Assume => {
                self.advance();
                // `assume property (...)` — mirror `assert property` (RAW SVA).
                if self.is_ident("property") {
                    self.advance();
                    // Check if it's a structured SVA property expression (F85)
                    // Try structured parsing first, but fall back to raw on failure.
                    // Also use raw if it starts with `@` (event control like `@(posedge clk)`).
                    if self.peek() == &Tok::LParen {
                        let save = self.pos;
                        self.advance();
                        let use_raw = matches!(self.peek(), Tok::At);
                        self.pos = save;

                        if use_raw {
                            let raw = self.parse_assert_property_raw()?;
                            return Ok(Stmt::AssumeProperty(raw));
                        }

                        self.advance();
                        let prop = self.parse_sva_prop_expr()?;
                        self.expect(&Tok::RParen)?;
                        let pass = if matches!(self.peek(), Tok::Else)
                            || matches!(self.peek(), Tok::RBrace)
                        {
                            None
                        } else {
                            Some(Box::new(self.parse_stmt()?))
                        };
                        let fail = if self.eat(&Tok::Else) {
                            Some(Box::new(self.parse_stmt()?))
                        } else {
                            None
                        };
                        let (l, c) = self.pos_line();
                        return Ok(Stmt::AssumePropertyStruct {
                            prop: Box::new(prop),
                            pass,
                            fail,
                            line: l,
                            col: c,
                        });
                    }
                    let raw = self.parse_assert_property_raw()?;
                    return Ok(Stmt::AssumeProperty(raw));
                }
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let pass = if matches!(self.peek(), Tok::Else) || matches!(self.peek(), Tok::RBrace)
                {
                    None
                } else {
                    Some(Box::new(self.parse_stmt()?))
                };
                let fail = if self.eat(&Tok::Else) {
                    Some(Box::new(self.parse_stmt()?))
                } else {
                    None
                };
                Ok(Stmt::Assume { cond, pass, fail })
            }
            Tok::Cover => {
                self.advance();
                // `cover property (...)` — mirror `assert property` (RAW SVA).
                if self.is_ident("property") {
                    self.advance();
                    // Check if it's a structured SVA property expression (F85)
                    // Try structured parsing first, but fall back to raw on failure.
                    // Also use raw if it starts with `@` (event control like `@(posedge clk)`).
                    if self.peek() == &Tok::LParen {
                        let save = self.pos;
                        self.advance();
                        let use_raw = matches!(self.peek(), Tok::At);
                        self.pos = save;

                        if use_raw {
                            let raw = self.parse_assert_property_raw()?;
                            return Ok(Stmt::CoverProperty(raw));
                        }

                        self.advance();
                        let prop = self.parse_sva_prop_expr()?;
                        self.expect(&Tok::RParen)?;
                        // `cover` tanpa `else` (tak ada cabang gagal, LRM 1800 §20.11):
                        if matches!(self.peek(), Tok::Else) {
                            let (l, c) = self.pos_line();
                            return Err(MvError::new(
                                l,
                                c,
                                "'cover' tidak memakai 'else' (tak ada cabang gagal) — hapus 'else'".to_string(),
                            ));
                        }
                        let pass = if matches!(self.peek(), Tok::RBrace) {
                            None
                        } else {
                            Some(Box::new(self.parse_stmt()?))
                        };
                        let (l, c) = self.pos_line();
                        return Ok(Stmt::CoverPropertyStruct {
                            prop: Box::new(prop),
                            pass,
                            line: l,
                            col: c,
                        });
                    }
                    // Fallback to raw
                    let raw = self.parse_assert_property_raw()?;
                    return Ok(Stmt::CoverProperty(raw));
                }
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                // `cover` tanpa `else` (tak ada cabang gagal, LRM 1800 §20.11):
                // `else` di sini ditolak eksplisit agar tak disalahartikan.
                if matches!(self.peek(), Tok::Else) {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "'cover' tidak memakai 'else' (tak ada cabang gagal) — hapus 'else'"
                            .to_string(),
                    ));
                }
                let pass = if matches!(self.peek(), Tok::RBrace) {
                    None
                } else {
                    Some(Box::new(self.parse_stmt()?))
                };
                // `cover` tanpa `else` — tolak eksplisit dengan pesan jelas
                // (tanpa ini `else` bocor jadi statement berikutnya yang gagal
                // parse dengan pesan generik).
                if matches!(self.peek(), Tok::Else) {
                    let (l, c) = self.pos_line();
                    return Err(MvError::new(
                        l,
                        c,
                        "'cover' tidak memakai 'else' (tak ada cabang gagal) — hapus 'else'"
                            .to_string(),
                    ));
                }
                Ok(Stmt::Cover { cond, pass })
            }
            // `expect (property) [pass] [else fail]` — concurrent assertion
            // yang menunggu properti terjadi (LRM 1800 §16.14). Statement
            // prosedural. Body property dipertahankan RAW (teks persis antara
            // `(` dan `)`) karena berisi operator SVA (`|->`, `##`).
            Tok::Expect => {
                self.advance();
                // `expect property (...)` — concurrent assertion.
                if self.is_ident("property") {
                    self.advance();
                    if self.peek() == &Tok::LParen {
                        let save = self.pos;
                        self.advance(); // consume `(`
                        let use_raw = matches!(self.peek(), Tok::At);
                        self.pos = save;

                        if use_raw {
                            // Event control form: `@(posedge clk) ...` — use raw parsing
                            let raw = self.parse_assert_property_raw()?;
                            let pass = if matches!(self.peek(), Tok::Else)
                                || matches!(self.peek(), Tok::RBrace)
                            {
                                None
                            } else {
                                Some(Box::new(self.parse_stmt()?))
                            };
                            let fail = if self.eat(&Tok::Else) {
                                Some(Box::new(self.parse_stmt()?))
                            } else {
                                None
                            };
                            return Ok(Stmt::ExpectPropertyStruct {
                                prop: Box::new(SvaPropExpr::Raw(raw)),
                                pass,
                                fail,
                                line: self.pos_line().0,
                                col: self.pos_line().1,
                            });
                        }
                        self.advance();
                        let prop = self.parse_sva_prop_expr()?;
                        self.expect(&Tok::RParen)?;
                        let pass = if matches!(self.peek(), Tok::Else)
                            || matches!(self.peek(), Tok::RBrace)
                        {
                            None
                        } else {
                            Some(Box::new(self.parse_stmt()?))
                        };
                        let fail = if self.eat(&Tok::Else) {
                            Some(Box::new(self.parse_stmt()?))
                        } else {
                            None
                        };
                        let (l, c) = self.pos_line();
                        return Ok(Stmt::ExpectPropertyStruct {
                            prop: Box::new(prop),
                            pass,
                            fail,
                            line: l,
                            col: c,
                        });
                    }
                    // Fallback to raw
                    let raw = self.parse_assert_property_raw()?;
                    let pass =
                        if matches!(self.peek(), Tok::Else) || matches!(self.peek(), Tok::RBrace) {
                            None
                        } else {
                            Some(Box::new(self.parse_stmt()?))
                        };
                    let fail = if self.eat(&Tok::Else) {
                        Some(Box::new(self.parse_stmt()?))
                    } else {
                        None
                    };
                    return Ok(Stmt::ExpectPropertyStruct {
                        prop: Box::new(SvaPropExpr::Raw(raw)),
                        pass,
                        fail,
                        line: self.pos_line().0,
                        col: self.pos_line().1,
                    });
                }
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let pass = if matches!(self.peek(), Tok::Else) || matches!(self.peek(), Tok::RBrace)
                {
                    None
                } else {
                    Some(Box::new(self.parse_stmt()?))
                };
                let fail = if self.eat(&Tok::Else) {
                    Some(Box::new(self.parse_stmt()?))
                } else {
                    None
                };
                Ok(Stmt::ExpectPropertyStruct {
                    prop: Box::new(SvaPropExpr::Seq(Box::new(SvaSeqExpr::Expr(cond)))),
                    pass,
                    fail,
                    line: self.pos_line().0,
                    col: self.pos_line().1,
                })
            }
            // F37: prefix `++lhs` / `--lhs` di level statement. Hasil sama
            // dengan postfix (`lhs++`); di-emit sesuai aslinya.
            Tok::PlusPlus | Tok::MinusMinus => {
                let inc = matches!(self.peek(), Tok::PlusPlus);
                let (l, c) = self.pos_line();
                self.advance();
                let lhs = self.parse_postfix_expr()?;
                Ok(Stmt::IncDec {
                    lhs,
                    inc,
                    pre: true,
                    line: l,
                    col: c,
                })
            }
            // Escape hatch `@sv { ... }` — body sudah jadi satu token RawSvh
            // (di-level lexer); emit verbatim.
            Tok::RawSvh(_) => {
                let (l, c) = self.pos_line();
                match self.peek().clone() {
                    Tok::RawSvh(body) => {
                        self.advance();
                        Ok(Stmt::RawSvh(body))
                    }
                    _ => Err(MvError::new(l, c, "RawSvh tanpa body".to_string())),
                }
            }
            _ => self.parse_assign_or_expr(),
        }
    }

    /// Statement di level statement: assignment (`=`/`<=`) atau ekspresi.
    pub(crate) fn parse_assign_or_expr(&mut self) -> Result<Stmt, MvError> {
        // Cek pola lvalue: Ident (postfix)* diikuti `=` / `<=`
        if matches!(self.peek(), Tok::Ident(_)) {
            // F11: posisi statement untuk error assignment (E2002/E2003/E2004)
            let (l, c) = self.pos_line();
            // Simpan posisi untuk backtrack
            let save = self.pos;
            // F37: varian stmt — lhs boleh postfix `i++` (arm F36 di bawah),
            // ekspresi RHS (`j = i++`) tetap ditolak.
            let lhs = match self.parse_postfix_expr_stmt() {
                Ok(e) => e,
                Err(_) => {
                    self.pos = save;
                    let e = self.parse_expr()?;
                    check_expr_stmt(&e, l, c)?;
                    return Ok(Stmt::ExprStmt(e));
                }
            };
            match self.peek().clone() {
                Tok::BlockingAssign => {
                    self.advance();
                    let rhs = self.parse_expr()?;
                    return Ok(Stmt::Assign {
                        lhs,
                        rhs,
                        nba: false,
                        line: l,
                        col: c,
                    });
                }
                Tok::NonBlockingAssign => {
                    self.advance();
                    let rhs = self.parse_expr()?;
                    return Ok(Stmt::Assign {
                        lhs,
                        rhs,
                        nba: true,
                        line: l,
                        col: c,
                    });
                }
                // F36: postfix `lhs++` / `lhs--`
                Tok::PlusPlus | Tok::MinusMinus => {
                    // F37 fix: guard baris — `++`/`--` di baris BERBEDA dari
                    // akhir lhs = statement prefix baru (`--i` setelah
                    // `$display(...)`), bukan postfix dari statement ini.
                    let end_line =
                        self.toks[(self.pos.saturating_sub(1)).min(self.toks.len() - 1)].1;
                    if self.toks[self.pos].1 != end_line {
                        self.pos = save;
                        let e = self.parse_expr()?;
                        check_expr_stmt(&e, l, c)?;
                        return Ok(Stmt::ExprStmt(e));
                    }
                    let inc = matches!(self.peek(), Tok::PlusPlus);
                    self.advance();
                    return Ok(Stmt::IncDec {
                        lhs,
                        inc,
                        pre: false,
                        line: l,
                        col: c,
                    });
                }
                // F36: compound `lhs += rhs` dst.
                Tok::PlusEq
                | Tok::MinusEq
                | Tok::StarEq
                | Tok::SlashEq
                | Tok::PercentEq
                | Tok::ShlEq
                | Tok::SshrEq
                | Tok::ShlStreamEq
                | Tok::SshrStreamEq
                | Tok::AndEq
                | Tok::OrEq
                | Tok::XorEq => {
                    let op = match self.peek().clone() {
                        Tok::PlusEq => "+=".to_string(),
                        Tok::MinusEq => "-=".to_string(),
                        Tok::StarEq => "*=".to_string(),
                        Tok::SlashEq => "/=".to_string(),
                        Tok::PercentEq => "%=".to_string(),
                        Tok::ShlEq => "<<=".to_string(),
                        Tok::SshrEq => ">>=".to_string(),
                        Tok::ShlStreamEq => "<<<=".to_string(),
                        Tok::SshrStreamEq => ">>>=".to_string(),
                        Tok::AndEq => "&=".to_string(),
                        Tok::OrEq => "|=".to_string(),
                        Tok::XorEq => "^=".to_string(),
                        _ => unreachable!(),
                    };
                    self.advance();
                    let rhs = self.parse_expr()?;
                    return Ok(Stmt::CompoundAssign {
                        lhs,
                        rhs,
                        op,
                        line: l,
                        col: c,
                    });
                }
                _ => {
                    self.pos = save;
                    let e = self.parse_expr()?;
                    check_expr_stmt(&e, l, c)?;
                    return Ok(Stmt::ExprStmt(e));
                }
            }
        }
        let (l2, c2) = self.pos_line();
        let e = self.parse_expr()?;
        check_expr_stmt(&e, l2, c2)?;
        Ok(Stmt::ExprStmt(e))
    }

    /// Parse SVA Sequence expression (F85) — reusable by module parser.
    pub(crate) fn parse_sva_seq_expr(&mut self) -> Result<crate::ast::SvaSeqExpr, MvError> {
        use crate::ast::SvaSeqExpr;

        // Handle leading delay: `##N seq` or `##[M:N] seq`
        let mut left = if matches!(self.peek(), Tok::HashHash | Tok::HashHashLBrack) {
            // Leading delay: `##N seq` or `##[M:N] seq`
            // Treat as `1 ##delay seq` where `1` is always-true boolean
            let has_range = matches!(self.peek(), Tok::HashHashLBrack);
            self.advance(); // consume ## or ##[
            let min = self.parse_expr()?;
            let max = if self.eat(&Tok::Colon) {
                Some(self.parse_expr()?)
            } else {
                None
            };
            if has_range {
                self.expect(&Tok::RBrack)?;
            }
            let right = self.parse_sva_seq_expr()?;
            SvaSeqExpr::Delay {
                left: Box::new(SvaSeqExpr::Expr(Expr::Int(1))), // always-true
                right: Box::new(right),
                min,
                max,
            }
        } else {
            let e = self.parse_expr()?;
            // SVA edge detector: $rose(expr), $fell(expr), $stable(expr),
            // $changed(expr), $inverted(expr) — IEEE 1800 §16.11.
            // `$rose` di-lex sebagai `Tok::Ident("$rose")` (karena $ boleh
            // bagian ident), lalu `(` membuat `Expr::Call("$rose", [arg])`.
            let seq = if let Expr::Call(name, args, _, _) = &e {
                let edge_kind = match name.as_str() {
                    "$rose" => Some("rose"),
                    "$fell" => Some("fell"),
                    "$stable" => Some("stable"),
                    "$changed" => Some("changed"),
                    "$inverted" => Some("inverted"),
                    _ => None,
                };
                if let Some(kind) = edge_kind {
                    if args.len() == 1 {
                        SvaSeqExpr::Edge {
                            kind: kind.to_string(),
                            expr: args[0].clone(),
                        }
                    } else {
                        SvaSeqExpr::Expr(e)
                    }
                } else {
                    SvaSeqExpr::Expr(e)
                }
            } else {
                SvaSeqExpr::Expr(e)
            };
            seq
        };

        loop {
            match self.peek() {
                Tok::HashHash | Tok::HashHashLBrack => {
                    // Binary delay operator: `left ##delay right` or `left ##[min:max] right`
                    let has_range = matches!(self.peek(), Tok::HashHashLBrack);
                    self.advance();
                    let min = self.parse_expr()?;
                    let max = if self.eat(&Tok::Colon) {
                        Some(self.parse_expr()?)
                    } else {
                        None
                    };
                    if has_range {
                        self.expect(&Tok::RBrack)?;
                    }
                    // Parse the right-hand side sequence expression
                    let right = self.parse_sva_seq_expr()?;
                    left = SvaSeqExpr::Delay {
                        left: Box::new(left),
                        right: Box::new(right),
                        min,
                        max,
                    };
                }
                Tok::LBrackStar => {
                    self.advance();
                    let min = self.parse_expr()?;
                    let max = if self.eat(&Tok::Colon) {
                        Some(self.parse_expr()?)
                    } else {
                        None
                    };
                    self.expect(&Tok::RBrack)?;
                    left = SvaSeqExpr::Repeat {
                        expr: Box::new(left),
                        min,
                        max,
                    };
                }
                Tok::PipeArrow => {
                    self.advance();
                    let right = self.parse_sva_seq_expr()?;
                    left = SvaSeqExpr::Implies {
                        left: Box::new(left),
                        right: Box::new(right),
                    };
                }
                Tok::PipeFatArrow => {
                    self.advance();
                    let right = self.parse_sva_seq_expr()?;
                    left = SvaSeqExpr::NextImplies {
                        left: Box::new(left),
                        right: Box::new(right),
                    };
                }
                Tok::Or => {
                    self.advance();
                    let right = self.parse_sva_seq_expr()?;
                    left = SvaSeqExpr::Or {
                        left: Box::new(left),
                        right: Box::new(right),
                    };
                }
                Tok::And => {
                    self.advance();
                    let right = self.parse_sva_seq_expr()?;
                    left = SvaSeqExpr::And {
                        left: Box::new(left),
                        right: Box::new(right),
                    };
                }
                Tok::Intersect => {
                    self.advance();
                    let right = self.parse_sva_seq_expr()?;
                    left = SvaSeqExpr::Intersect {
                        left: Box::new(left),
                        right: Box::new(right),
                    };
                }
                Tok::FirstMatch => {
                    self.advance();
                    self.expect(&Tok::LParen)?;
                    let expr = self.parse_sva_seq_expr()?;
                    self.expect(&Tok::RParen)?;
                    left = SvaSeqExpr::FirstMatch {
                        expr: Box::new(expr),
                    };
                }
                Tok::Throughout => {
                    self.advance();
                    let right = self.parse_sva_seq_expr()?;
                    left = SvaSeqExpr::Throughout {
                        left: Box::new(left),
                        right: Box::new(right),
                    };
                }
                Tok::Within => {
                    self.advance();
                    let right = self.parse_sva_seq_expr()?;
                    left = SvaSeqExpr::Within {
                        left: Box::new(left),
                        right: Box::new(right),
                    };
                }
                _ => break,
            }
        }
        Ok(left)
    }

    /// Parse SVA Property expression (F85).
    pub(crate) fn parse_sva_prop_expr(&mut self) -> Result<crate::ast::SvaPropExpr, MvError> {
        use crate::ast::SvaPropExpr;

        // Property name reference: `property_name` — only if standalone
        // (not followed by sequence/property operators like |->, |=>, ##, [*,
        // throughout, within, or, and, intersect, first_match)
        if let Tok::Ident(name) = self.peek().clone() {
            let name_str = name.as_str();
            if !name_str.starts_with('$')
                && !matches!(
                    name_str,
                    "always"
                        | "never"
                        | "eventually"
                        | "s_eventually"
                        | "nexttime"
                        | "s_nexttime"
                        | "iff"
                        | "disable"
                )
            {
                // Look ahead to see if followed by sequence/property operators
                let next = self.peek_at(1).clone();
                let is_operator = matches!(
                    next,
                    Tok::PipeArrow
                        | Tok::PipeFatArrow
                        | Tok::HashHash
                        | Tok::HashHashLBrack
                        | Tok::LBrackStar
                        | Tok::Throughout
                        | Tok::Within
                        | Tok::Or
                        | Tok::And
                        | Tok::Intersect
                        | Tok::FirstMatch
                );
                if !is_operator {
                    self.advance();
                    return Ok(SvaPropExpr::Name(name));
                }
            }
        }

        match self.peek() {
            Tok::Always => {
                self.advance();
                let expr = self.parse_sva_seq_expr()?;
                return Ok(SvaPropExpr::Always {
                    expr: Box::new(expr),
                });
            }
            Tok::Never => {
                self.advance();
                let expr = self.parse_sva_seq_expr()?;
                return Ok(SvaPropExpr::Never {
                    expr: Box::new(expr),
                });
            }
            Tok::Eventually => {
                self.advance();
                let expr = self.parse_sva_seq_expr()?;
                return Ok(SvaPropExpr::Eventually {
                    expr: Box::new(expr),
                    strong: false,
                });
            }
            Tok::Nexttime => {
                self.advance();
                let expr = self.parse_sva_seq_expr()?;
                return Ok(SvaPropExpr::Nexttime {
                    expr: Box::new(expr),
                    strong: false,
                });
            }
            Tok::Iff => {
                self.advance();
                self.expect(&Tok::LParen)?;
                let cond = self.parse_expr()?;
                self.expect(&Tok::RParen)?;
                let prop = self.parse_sva_prop_expr()?;
                return Ok(SvaPropExpr::Iff {
                    cond,
                    prop: Box::new(prop),
                });
            }
            Tok::Disable => {
                self.advance();
                if self.is_ident("iff") {
                    self.advance();
                    self.expect(&Tok::LParen)?;
                    let cond = self.parse_expr()?;
                    self.expect(&Tok::RParen)?;
                    let prop = self.parse_sva_prop_expr()?;
                    return Ok(SvaPropExpr::DisableIff {
                        cond,
                        prop: Box::new(prop),
                    });
                }
            }
            _ => {}
        }

        let seq = self.parse_sva_seq_expr()?;

        match self.peek() {
            Tok::PipeArrow => {
                self.advance();
                let prop = self.parse_sva_prop_expr()?;
                return Ok(SvaPropExpr::Implies {
                    seq: Box::new(seq),
                    prop: Box::new(prop),
                });
            }
            Tok::PipeFatArrow => {
                self.advance();
                let prop = self.parse_sva_prop_expr()?;
                return Ok(SvaPropExpr::NextImplies {
                    seq: Box::new(seq),
                    prop: Box::new(prop),
                });
            }
            _ => {}
        }

        Ok(SvaPropExpr::Seq(Box::new(seq)))
    }
}

/// Statement ekspresi telanjang yang valid: call/syscall/method/incdec +
/// system task telanjang (`$finish;` — lexer menggabung `$`+nama jadi satu
/// Ident, bukan SysFunc).
/// Perbandingan/aritmetika/ident-biasa telanjang (`r != r+1`) tak bermakna
/// sebagai statement dan menghasilkan SV invalid (`r != r + 1;` →
/// "expected expression, found Neq"). Temuan fuzz roundtrip_mismatch:
/// tolak bersih di parse dengan lokasi, bukan SV rusak.
fn check_expr_stmt(e: &crate::ast::Expr, line: usize, col: usize) -> Result<(), MvError> {
    use crate::ast::Expr;
    match e {
        Expr::Call(..) | Expr::SysFunc(..) | Expr::MethodCall { .. } | Expr::IncDec { .. } => {
            Ok(())
        }
        Expr::Ident(s, ..) if s.starts_with('$') => Ok(()),
        _ => Err(MvError::new(
            line,
            col,
            "ekspresi tak valid sebagai statement tunggal (hanya call/method/incdec/system-task)"
                .to_string(),
        )),
    }
}
