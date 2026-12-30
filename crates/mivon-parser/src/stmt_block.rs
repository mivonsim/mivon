use super::*;

impl Parser {
    pub(crate) fn parse_stmt_block(&mut self) -> Result<Vec<Stmt>, SimError> {
        Ok(self.parse_stmt_block_named()?.0)
    }

    /// Varian `parse_stmt_block` yang MEMPERTAHANKAN label `begin : label`
    /// (BUG FIX disable-label: label sebelumnya di-consume lalu dibuang
    /// sehingga `begin : worker` jadi Block anonim dan `disable worker`
    /// membunuh sisa proses tanpa ada yang mengonsumsinya).
    /// Pemanggil lama tetap pakai `parse_stmt_block` (label dibuang —
    /// perilaku lama, tanpa regresi); arm `Token::Begin` memakai versi ini.
    pub(crate) fn parse_stmt_block_named(
        &mut self,
    ) -> Result<(Vec<Stmt>, Option<Symbol>), SimError> {
        let mut label: Option<Symbol> = None;
        if self.peek() == &Token::Begin {
            self.advance();
            if self.peek() == &Token::Colon {
                self.advance();
                if let Token::Ident(_) = self.peek() {
                    label = Some(self.expect_ident()?);
                }
            }
            let mut stmts = Vec::new();
            loop {
                // Boundary struktural yang BUKAN milik blok ini — case arm
                // tanpa begin/end yang kehilangan `end` (source malformed,
                // keccak_2share_fpv) membuat blok menyentuh `endcase` blok
                // case di atasnya. Hentikan blok TANPA konsumsi agar case
                // parser bisa menutup dengan benar. Terminator fungsi/task/
                // class/module juga bukan milik blok (desync DV macro-case:
                // blok begin milik task mengembara sampai `endfunction`).
                if matches!(
                    self.peek(),
                    Token::Endcase
                        | Token::Join
                        | Token::JoinAny
                        | Token::JoinNone
                        | Token::EndFunction
                        | Token::EndTask
                        | Token::EndClass
                        | Token::EndInterface
                        | Token::EndPackage
                        | Token::Endmodule
                ) {
                    break;
                }
                if self.peek() == &Token::End || self.peek() == &Token::Eof {
                    self.advance();
                    // Konsumsi label opsional setelah `end` (`end : label`) —
                    // tanpa ini `end : recode_st` meninggalkan `: recode_st`
                    // di token stream dan deklarasi module-level SETELAH blok
                    // bernama tidak terdaftar (parser mengira region masih
                    // dalam blok). Contoh nyata: kmac_errchk `end : recode_st`,
                    // spi_tpm `end : hw_reg_mux`.
                    if self.peek() == &Token::Colon {
                        self.advance();
                        if matches!(self.peek(), Token::Ident(_)) {
                            self.advance();
                        }
                    }
                    break;
                }
                // Labeled statement: `name: stmt` — label di-consume &
                // dibuang (case arm tanpa `begin` yang kehilangan `end`,
                // source malformed keccak_2share_fpv, berakhir di label case
                // berikutnya DI DALAM blok begin yang masih terbuka).
                self.consume_stmt_label();
                match self.parse_stmt() {
                    Ok(s) => stmts.push(s),
                    Err(e) => {
                        // Berhenti di boundary struktural (endcase/join/terminator lain) →
                        // toleransi tanpa error; selain itu catat + skip ke
                        // boundary agar loop selalu maju.
                        if matches!(
                            self.peek(),
                            Token::Endcase
                                | Token::Join
                                | Token::JoinAny
                                | Token::JoinNone
                                | Token::EndFunction
                                | Token::EndTask
                                | Token::EndClass
                                | Token::EndInterface
                                | Token::EndPackage
                                | Token::Endmodule
                        ) {
                            break;
                        }
                        let diag = e.to_diagnostic();
                        self.errors.push(diag);
                        let before = self.pos.get();
                        self.skip_to_stmt_boundary();
                        // Jaminan kemajuan: bila skip berhenti tanpa mengkonsumsi
                        // (peek = terminator struktural EndFunction/EndTask/End/
                        // EndClass dst — skip_to_stmt_boundary return di sana),
                        // majukan SATU token agar loop tidak mem-push error
                        // identik tanpa batas (flood 71 ribu duplikat E1002,
                        // lihat DV macro-case base_seq::body). Konsumsi terminator
                        // di sini aman: parse_stmt_block TIDAK memakai
                        // EndFunction/EndTask/EndClass, dan `end` masih di-break
                        // di iterasi berikutnya oleh guard peek di atas.
                        if self.pos.get() == before {
                            self.advance();
                        }
                    }
                }
            }
            Ok((stmts, label))
        } else {
            // Labeled statement: `name: stmt` (legal SV — label opsional di
            // depan statement). Case arm tanpa `begin` yang kehilangan `end`
            // (source malformed, mis. keccak_2share_fpv) berakhir di LABEL
            // case berikutnya (`StPhase2Cycle2: begin`) — tanpa ini seluruh
            // module gagal. Label di-consume & dibuang, statement setelahnya
            // di-parse normal.
            self.consume_stmt_label();
            let stmts = match self.parse_stmt() {
                Ok(s) => vec![s],
                Err(e) => {
                    let diag = e.to_diagnostic();
                    self.errors.push(diag);
                    self.skip_to_stmt_boundary();
                    vec![]
                }
            };
            Ok((stmts, None))
        }
    }
    /// Parse satu event clock: posedge [!]sig / negedge [!]sig / sig (Edge).
    /// Pemanggil sudah mengonsumsi '@' dan '('; helper TIDAK mengonsumsi ')'.
    /// Satu sumber kebenaran untuk semua situs parse clock (ROUND 180:
    /// menutup drift copy-paste 4 situs — dulu posedge !clk hanya diperbaiki
    /// di sebagian situs).
    pub(crate) fn parse_clock_event_edge(&mut self) -> Result<ClockEvent, SimError> {
        if self.peek() == &Token::PosEdge {
            self.advance();
            if self.peek() == &Token::Not {
                self.advance();
                let sig = self.expect_ident()?;
                Ok(ClockEvent::Negedge(sig))
            } else {
                let sig = self.expect_ident()?;
                Ok(ClockEvent::Posedge(sig))
            }
        } else if self.peek() == &Token::NegEdge {
            self.advance();
            if self.peek() == &Token::Not {
                self.advance();
                let sig = self.expect_ident()?;
                Ok(ClockEvent::Posedge(sig))
            } else {
                let sig = self.expect_ident()?;
                Ok(ClockEvent::Negedge(sig))
            }
        } else {
            let sig = self.expect_ident()?;
            Ok(ClockEvent::Edge(sig))
        }
    }

    pub(crate) fn parse_immediate_assertion(&mut self) -> Result<Stmt, SimError> {
        let kind = match self.peek() {
            Token::Assert => {
                self.advance();
                "assert"
            }
            Token::Assume => {
                self.advance();
                "assume"
            }
            Token::Cover => {
                self.advance();
                "cover"
            }
            Token::Expect => {
                self.advance();
                "expect"
            }
            // LANG-11: restrict property — properti constraint (asumsi),
            // diperlakukan seperti assume (violation → fail metric).
            Token::Restrict => {
                self.advance();
                "assume"
            }
            _ => {
                return Err(self.err_with_code(
                    DiagCode::ExpectedToken,
                    "expected assert/assume/cover/expect",
                ))
            }
        };
        if self.peek() == &Token::Property {
            self.advance();
            self.expect(Token::LParen)?;
            let mut clock_event = if self.peek() == &Token::At {
                self.advance();
                self.expect(Token::LParen)?;
                let ce = Some(self.parse_clock_event_edge()?);
                self.expect(Token::RParen)?;
                ce
            } else {
                None
            };
            let disable_iff = if self.peek() == &Token::Disable {
                self.advance();
                match self.peek() {
                    Token::Ident(s) if s == "iff" => {
                        self.advance();
                    }
                    _ => {
                        return Err(self.err_with_code(
                            DiagCode::ExpectedToken,
                            "expected 'iff' after 'disable'",
                        ))
                    }
                }
                self.expect(Token::LParen)?;
                let expr = self.parse_expr(0)?;
                self.expect(Token::RParen)?;
                Some(Box::new(expr))
            } else {
                None
            };
            // LANG-06 (SVA temporal): properti ber-urutan `a ##1 b` /
            // `a ##[2:5] b` / `##1 a` — parse sequence bila token berikutnya
            // adalah `##` (delay operator). Kalau tidak ada `##`, fallback ke
            // boolean biasa (perilaku ROUND 71).
            let mut sequence: Option<super::types::Sequence> = None;
            let mut expr_opt: Option<Expr> = None;
            if self.peek() == &Token::HashHash {
                // bentuk `##N expr` / `##[min:max] expr` — sequence dimulai
                // dengan delay.
                self.advance();
                let delay = self.parse_sequence_delay()?;
                let first = self.parse_expr(0)?;
                let mut seq = super::types::Sequence::Concat(
                    Box::new(delay),
                    Box::new(super::types::Sequence::Expr(first)),
                );
                while self.peek() == &Token::HashHash {
                    self.advance();
                    let delay = self.parse_sequence_delay()?;
                    let next = self.parse_expr(0)?;
                    seq = super::types::Sequence::Concat(
                        Box::new(seq),
                        Box::new(super::types::Sequence::Concat(
                            Box::new(delay),
                            Box::new(super::types::Sequence::Expr(next)),
                        )),
                    );
                }
                sequence = Some(self.wrap_implication(seq)?);
            } else if self.paren_starts_sequence() {
                // `( sequence )` — bentuk yang dihasilkan makro assertion
                // (mis. `(a |-> b)`). parse_expr akan gagal di `|->`, jadi
                // seluruh assertion dulu di-rollback; sekarang diparse
                // sebagai sequence.
                sequence = Some(self.parse_sequence_expr()?);
            } else {
                // LANG-49: operator temporal property `always (p)` / `never (p)`
                // di awal body (IEEE 1800-2017 §16.14), tanpa antecedent.
                // Translasi per-cycle: always = kondisi boolean per edge;
                // never = kondisi dibalik (Not). Bila clock hanya tertulis di
                // belakang (bentuk PSL `never (x) @(posedge clk)`), event
                // di belakang meneropong export setEAR (timpa bila tidak ada).
                let is_always = self.peek() == &Token::Always;
                let is_never = matches!(self.peek(), Token::Ident(s) if s.as_str() == "never");
                if is_always || is_never {
                    self.advance();
                    self.expect(Token::LParen)?;
                    let inner = self.parse_expr(0)?;
                    self.expect(Token::RParen)?;
                    if self.peek() == &Token::At {
                        self.advance();
                        self.expect(Token::LParen)?;
                        let ce = self.parse_clock_event_edge()?;
                        self.expect(Token::RParen)?;
                        if clock_event.is_none() {
                            clock_event = Some(ce);
                        }
                    }
                    expr_opt = Some(if is_never {
                        Expr::UnaryOp {
                            op: UnaryOp::Not,
                            expr: Box::new(inner),
                        }
                    } else {
                        inner
                    });
                } else {
                    let expr = self.parse_expr(0)?;
                    // SVA repetition `[*N]` / `[*]` / `[+]` setelah ekspresi:
                    // `a[*2] |-> b` → `Repeat(Expr(a), 2) |-> Expr(b)`
                    // `a[*] |-> b` → `GotoRepeat(Expr(a)) |-> Expr(b)`
                    // `a[+] |-> b` → `GotoRepeatPlus(Expr(a)) |-> Expr(b)`
                    let first_after_lbrack = self.peek_ahead(1);
                    if self.peek() == &Token::LBrack
                        && (first_after_lbrack == &Token::Star
                            || first_after_lbrack == &Token::Plus)
                    {
                        let mut seq =
                            self.parse_sequence_repetition(super::types::Sequence::Expr(expr))?;
                        while self.peek() == &Token::HashHash {
                            self.advance();
                            let delay = self.parse_sequence_delay()?;
                            let next = self.parse_expr(0)?;
                            let next =
                                self.parse_sequence_repetition(super::types::Sequence::Expr(next))?;
                            seq = super::types::Sequence::Concat(
                                Box::new(seq),
                                Box::new(super::types::Sequence::Concat(
                                    Box::new(delay),
                                    Box::new(next),
                                )),
                            );
                        }
                        let seq = self.parse_sequence_repetition(seq)?;
                        sequence = Some(self.wrap_implication(seq)?);
                    } else if self.peek() == &Token::PipeArrow {
                        // `expr |-> consequent` — overlap implication (SVA §16.9.2)
                        self.advance(); // consume |->
                        let cons = self.parse_sequence_after_consequent()?;
                        let ante = super::types::Sequence::Expr(expr);
                        let seq =
                            super::types::Sequence::Implication(Box::new(ante), Box::new(cons));
                        sequence = Some(seq);
                    } else if self.peek() == &Token::PipeFatArrow {
                        // `expr |=> consequent` — non-overlap implication (SVA
                        // §16.9.2): consequent mulai satu cycle SETELAH antecedent.
                        // Representasi ekuivalen: `expr ##1 consequent` di bawah
                        // umbrella implication — Delay(1) dipakai sebagai leader
                        // concat sehingga evaluasi consequent jatuh tepat pada
                        // posedge berikutnya (encoding ini tidak menambah variant
                        // IR dan memakai back-end `|->` yang sudah tervalidasi).
                        self.advance(); // consume |=>
                        let cons = self.parse_sequence_after_consequent()?;
                        let ante = super::types::Sequence::Expr(expr);
                        let seq = super::types::Sequence::Implication(
                            Box::new(ante),
                            Box::new(super::types::Sequence::Concat(
                                Box::new(super::types::Sequence::Delay(1)),
                                Box::new(cons),
                            )),
                        );
                        sequence = Some(seq);
                    } else if self.peek() == &Token::HashHash {
                        // bentuk `expr ##N expr ...`
                        let mut seq = super::types::Sequence::Expr(expr);
                        while self.peek() == &Token::HashHash {
                            self.advance();
                            let delay = self.parse_sequence_delay()?;
                            let next = self.parse_expr(0)?;
                            seq = super::types::Sequence::Concat(
                                Box::new(seq),
                                Box::new(super::types::Sequence::Concat(
                                    Box::new(delay),
                                    Box::new(super::types::Sequence::Expr(next)),
                                )),
                            );
                        }
                        sequence = Some(self.wrap_implication(seq)?);
                    } else if matches!(self.peek(), Token::Ident(s) if s.as_str() == "iff") {
                        // LANG-49: property connective `left iff right`
                        // (IEEE 1800-2017 §16.10): true ketika kedua sisi
                        // identik (1&1 atau 0&0) — di-translate sebagai
                        // XNOR boolean 1-bit.
                        self.advance();
                        let right = self.parse_expr(0)?;
                        expr_opt = Some(Expr::BinaryOp {
                            op: BinaryOp::BitXnor,
                            lhs: Box::new(expr),
                            rhs: Box::new(right),
                        });
                    } else {
                        expr_opt = Some(expr);
                    }
                }
            }
            self.expect(Token::RParen)?;
            // LANG-42: referensi ke deklarasi bernama — `assert property (@(posedge clk) p)`
            // atau `p(arg)`. Body disubstitusi (parameter formal → argumen aktual);
            // clock dari deklarasi dipakai bila assertion tidak punya clock sendiri.
            let mut resolved = None;
            match &expr_opt {
                Some(Expr::Ident { name, .. }) => {
                    if let Some(v) = self
                        .named_properties
                        .get(name)
                        .or_else(|| self.named_sequences.get(name))
                        .cloned()
                    {
                        resolved = Some((v.0, v.1, v.2, Vec::new()));
                    }
                }
                Some(Expr::FuncCall { name, args, .. }) => {
                    if let Some(v) = self
                        .named_properties
                        .get(name)
                        .or_else(|| self.named_sequences.get(name))
                        .cloned()
                    {
                        resolved = Some((v.0, v.1, v.2, args.clone()));
                    }
                }
                _ => {}
            }
            let mut seq_resolved = false;
            if let Some((formals, body, decl_clock, args)) = resolved {
                let map: std::collections::HashMap<Symbol, &Expr> =
                    formals.iter().copied().zip(args.iter()).collect();
                let subst = Self::subst_sequence(&body, &map);
                // LANG-42b: alias body tunggal (property p; s2; endproperty)
                // juga harus ditelusuri agar s2 -> expr.
                let mut alias_clock = None;
                let subst = self.resolve_named_in_sequence(&subst, &mut alias_clock);
                // Properti boolean murni (property p; a; endproperty) identik
                // dengan assertion boolean inline — jangan lewat jalur
                // SequenceAttempt (tidak menghasilkan statistik pass/fail).
                seq_resolved = true;
                match subst {
                    super::types::Sequence::Expr(e) => {
                        expr_opt = Some(e);
                        sequence = None;
                    }
                    other => {
                        sequence = Some(other);
                        expr_opt = None;
                    }
                }
                if clock_event.is_none() {
                    clock_event = decl_clock.or(alias_clock);
                }
            }
            // LANG-42b: resolusi deklarasi bernama pada sequence (termasuk
            // antecedent implication). Blok resolved di atas hanya menangani
            // body berbentuk Expr tunggal; jalur sequence di sini belum.
            if !seq_resolved {
                if let Some(seq) = sequence.take() {
                    let mut decl_clock = None;
                    let resolved_seq = self.resolve_named_in_sequence(&seq, &mut decl_clock);
                    if clock_event.is_none() {
                        clock_event = decl_clock;
                    }
                    sequence = Some(resolved_seq);
                }
            }
            let fail_stmt = if self.peek() == &Token::Else {
                self.advance();
                Some(Box::new(self.parse_stmt()?))
            } else {
                None
            };
            self.skip_semi();
            if let Some(seq) = sequence {
                // assert/assume/cover temporal semuanya memakai PropertySeq
                // (engine mencatat pass/fail sama via SequenceAttempt).
                return Ok(Stmt::PropertySeq {
                    sequence: seq,
                    pass_stmt: None,
                    fail_stmt,
                    clock_event,
                    disable_iff,
                });
            }
            let expr = expr_opt.expect("expr or sequence harus ter-set");
            let cond = Expr::TernaryOp {
                cond: Box::new(expr),
                true_expr: Box::new(Expr::Value(Value::Decimal(1))),
                false_expr: Box::new(Expr::Value(Value::Decimal(0))),
            };
            return match kind {
                "assert" => Ok(Stmt::Assert {
                    cond,
                    pass_stmt: None,
                    fail_stmt,
                    clock_event,
                    disable_iff,
                }),
                "assume" => Ok(Stmt::Assume {
                    cond,
                    pass_stmt: None,
                    fail_stmt,
                    clock_event,
                    disable_iff,
                }),
                "cover" => Ok(Stmt::Cover {
                    cond,
                    pass_stmt: None,
                    clock_event,
                    disable_iff,
                }),
                _ => unreachable!(),
            };
        }
        // LANG-03 PSL (IEEE 1850): `assert always (expr) @(posedge clk);` /
        // `assert never (expr) @(posedge clk);` — bentuk boolean PSL
        // (tanpa operator temporal). `always` = properti harus true tiap
        // cycle; `never` = properti tidak boleh true (cond dibalik dengan
        // !). Operator temporal PSL (`|->`, `until`, `before`, `next` dll)
        // membuat parse_expr gagal → caller module-level rollback + skip.
        if self.peek() == &Token::Always
            || matches!(self.peek(), Token::Ident(s) if s.as_str() == "never")
        {
            let is_never = matches!(self.peek(), Token::Ident(s) if s.as_str() == "never");
            self.advance(); // always / never
            self.expect(Token::LParen)?;
            // PSL operator temporal (`a |-> b`, `a until b`) — lexer/expr tak
            // support → skip assertion sampai `;` (modul tetap parse).
            if self.body_has_psl_operator() {
                let mut depth = 0usize;
                loop {
                    match self.peek() {
                        Token::Eof => break,
                        Token::Semi if depth == 0 => {
                            self.advance();
                            break;
                        }
                        Token::LParen | Token::LBrace | Token::LBrack => {
                            depth += 1;
                            self.advance();
                        }
                        Token::RParen | Token::RBrace | Token::RBrack => {
                            depth = depth.saturating_sub(1);
                            self.advance();
                        }
                        _ => {
                            self.advance();
                        }
                    }
                }
                return Ok(Stmt::Null);
            }
            let expr = self.parse_expr(0)?;
            self.expect(Token::RParen)?;
            let clock_event = if self.peek() == &Token::At {
                self.advance();
                self.expect(Token::LParen)?;
                let ce = Some(self.parse_clock_event_edge()?);
                self.expect(Token::RParen)?;
                ce
            } else {
                None
            };
            self.skip_semi();
            let body = if is_never {
                Expr::UnaryOp {
                    op: UnaryOp::Not,
                    expr: Box::new(expr),
                }
            } else {
                expr
            };
            let cond = Expr::TernaryOp {
                cond: Box::new(body),
                true_expr: Box::new(Expr::Value(Value::Decimal(1))),
                false_expr: Box::new(Expr::Value(Value::Decimal(0))),
            };
            return Ok(Stmt::Assert {
                cond,
                pass_stmt: None,
                fail_stmt: None,
                clock_event,
                disable_iff: None,
            });
        }
        self.expect(Token::LParen)?;
        let cond = self.parse_expr(0)?;
        self.expect(Token::RParen)?;
        let pass_stmt = if kind == "cover" {
            None
        } else if self.peek() != &Token::Semi && self.peek() != &Token::Else {
            let stmt = self.parse_stmt()?;
            Some(Box::new(stmt))
        } else {
            None
        };
        let fail_stmt = if self.peek() == &Token::Else {
            self.advance();
            Some(Box::new(self.parse_stmt()?))
        } else {
            None
        };
        self.skip_semi();
        match kind {
            "assert" => Ok(Stmt::Assert {
                cond,
                pass_stmt,
                fail_stmt,
                clock_event: None,
                disable_iff: None,
            }),
            "assume" => Ok(Stmt::Assume {
                cond,
                pass_stmt,
                fail_stmt,
                clock_event: None,
                disable_iff: None,
            }),
            "cover" => Ok(Stmt::Cover {
                cond,
                pass_stmt,
                clock_event: None,
                disable_iff: None,
            }),
            "expect" => Ok(Stmt::Expect {
                cond,
                pass_stmt,
                fail_stmt,
            }),
            _ => unreachable!(),
        }
    }

}
