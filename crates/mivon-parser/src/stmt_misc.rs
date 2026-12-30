use super::*;

impl Parser {
    pub(crate) fn parse_stmt(&mut self) -> Result<Stmt, SimError> {
        self.push_depth()?;
        let result = self.parse_stmt_impl();
        self.pop_depth();
        result
    }

    /// Apakah token sekarang memulai deklarasi variabel dalam statement block
    /// (tipe builtin, atau user-defined type yang diikuti nama/::).
    pub(crate) fn is_decl_stmt_start(&self) -> bool {
        match self.peek() {
            Token::Wire
            | Token::Wand
            | Token::Wor
            | Token::Tri
            | Token::Tri0
            | Token::Tri1
            | Token::TriAnd
            | Token::TriOr
            | Token::Supply0
            | Token::Supply1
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
            | Token::RealTime
            | Token::WReal
            | Token::Enum
            | Token::Struct
            | Token::Union
            | Token::Const
            | Token::Var
            | Token::Semaphore
            | Token::Mailbox
            | Token::Virtual => true,
            Token::Ident(_) => {
                // `randcase`/`randsequence` statement — JANGAN dianggap decl
                // (item randcase bisa berawal Ident → parse_decl salah → "expected
                // expression, found Colon").
                if matches!(
                    self.peek(),
                    Token::Ident(s)
                        if s.as_str() == "randcase" || s.as_str() == "randsequence"
                ) {
                    false
                } else {
                    match self.peek_ahead(1) {
                        Token::Ident(_) => true,
                        // pkg::type varname;  (bukan pkg::func(...))
                        Token::Scope => {
                            matches!(self.peek_ahead(3), Token::Ident(_) | Token::LBrack)
                        }
                        _ => false,
                    }
                }
            }
            _ => false,
        }
    }

    /// True jika statement adalah call macro NON-EXPAND yang body argumen berisi
    /// `;`/`{` di depth-0 dalam parens call (constraint/randomize body dari
    /// dv_macros `DV_*`, atau operator SVA prim_assert `ASSERT`). Scan-ahead
    /// (tanpa konsume) dari `(` sampai close paren yang cocor. Expr statement
    /// normal (`foo(a, b)`) tidak pernah punya `;`/`{` di depth-0 → tidak
    /// ter-match. Preambilang: peek saat ini = `Ident`, peek_ahead(1) = `(`.
    pub(crate) fn is_macro_constraint_call(&self) -> bool {
        let start = self.pos.get() + 2;
        let n = self.tokens.len();
        let mut depth = 0i32;
        let mut i = start;
        while i < n {
            match self.tokens[i].0 {
                Token::Eof => break,
                Token::Semi if depth == 0 => return true,
                Token::LBrace if depth == 0 => return true,
                Token::LParen => depth += 1,
                Token::RParen => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                Token::LBrace | Token::LBrack => depth += 1,
                Token::RBrace | Token::RBrack => depth = depth.saturating_sub(1),
                _ => {}
            }
            i += 1;
        }
        false
    }
    /// LANG-42b: cari deklarasi named sequence/property lalu substitusi body-nya
    /// (parameter formal -> argumen aktual). Mengembalikan body + clock deklarasi.
    /// Presedensi sama dengan blok resolved (property dulu, lalu sequence).
    pub(crate) fn lookup_named_seq(
        &self,
        name: &Symbol,
        args: &[Expr],
    ) -> Option<(super::types::Sequence, Option<ClockEvent>)> {
        let v = self
            .named_properties
            .get(name)
            .or_else(|| self.named_sequences.get(name))?;
        let (formals, body, clock) = v.clone();
        let map: std::collections::HashMap<Symbol, &Expr> =
            formals.iter().copied().zip(args.iter()).collect();
        Some((Self::subst_sequence(&body, &map), clock))
    }

    /// Budget total node hasil ekspansi alias SVA. Alias bercabang
    /// (s_n = s_{n-1} ##1 s_{n-1}) tumbuh 2^n, jadi batas kedalaman saja tidak
    /// cukup: budget node menghentikan ekspansi sebelum kehabisan memori.
    const SVA_EXPAND_NODE_BUDGET: usize = 50_000;

    /// Batas kedalaman rekursi ekspansi. Budget node tidak membatasi kedalaman:
    /// rantai linear 1 node/level bisa membuat rekursi ~50.000 level dan
    /// menabrak stack. 256 jauh di atas pemakaian nyata (alias biasanya 1-3).
    const SVA_EXPAND_MAX_DEPTH: usize = 256;

    /// Hitung node sebuah sequence (dipakai untuk budget ekspansi).
    pub(crate) fn seq_nodes(seq: &super::types::Sequence) -> usize {
        use super::types::Sequence;
        match seq {
            Sequence::Concat(a, c)
            | Sequence::Or(a, c)
            | Sequence::And(a, c)
            | Sequence::Implication(a, c) => 1 + Self::seq_nodes(a) + Self::seq_nodes(c),
            Sequence::Repeat(s, _) => 1 + Self::seq_nodes(s),
            _ => 1,
        }
    }

    /// LANG-42b: resolusi referensi deklarasi bernama DI DALAM sequence,
    /// termasuk antecedent implication (s1 |-> c). Sebelumnya hanya body
    /// berbentuk Expr tunggal yang di-resolve, sehingga antecedent
    /// Sequence::Expr(Ident(s1)) lolos ke elaborator -> E2001.
    pub(crate) fn resolve_named_in_sequence(
        &mut self,
        seq: &super::types::Sequence,
        decl_clock: &mut Option<ClockEvent>,
    ) -> super::types::Sequence {
        let mut seen = Vec::new();
        let mut budget = Self::SVA_EXPAND_NODE_BUDGET;
        let mut warned = false;
        self.resolve_named_in_sequence_inner(seq, decl_clock, &mut seen, &mut budget, &mut warned)
    }

    /// Rekursi + guard siklus + budget node + batas kedalaman.
    pub(crate) fn resolve_named_in_sequence_inner(
        &mut self,
        seq: &super::types::Sequence,
        decl_clock: &mut Option<ClockEvent>,
        seen: &mut Vec<Symbol>,
        budget: &mut usize,
        warned: &mut bool,
    ) -> super::types::Sequence {
        use super::types::Sequence;
        match seq {
            Sequence::Expr(Expr::Ident {
                name, line, col, ..
            }) => self.expand_named(
                seq,
                *name,
                &[],
                *line,
                *col,
                decl_clock,
                seen,
                budget,
                warned,
            ),
            Sequence::Expr(Expr::FuncCall {
                name,
                args,
                line,
                col,
            }) => self.expand_named(
                seq, *name, args, *line, *col, decl_clock, seen, budget, warned,
            ),
            Sequence::Implication(a, c) => Sequence::Implication(
                Box::new(self.resolve_named_in_sequence_inner(a, decl_clock, seen, budget, warned)),
                Box::new(self.resolve_named_in_sequence_inner(c, decl_clock, seen, budget, warned)),
            ),
            Sequence::Concat(a, c) => Sequence::Concat(
                Box::new(self.resolve_named_in_sequence_inner(a, decl_clock, seen, budget, warned)),
                Box::new(self.resolve_named_in_sequence_inner(c, decl_clock, seen, budget, warned)),
            ),
            Sequence::Or(a, c) => Sequence::Or(
                Box::new(self.resolve_named_in_sequence_inner(a, decl_clock, seen, budget, warned)),
                Box::new(self.resolve_named_in_sequence_inner(c, decl_clock, seen, budget, warned)),
            ),
            Sequence::And(a, c) => Sequence::And(
                Box::new(self.resolve_named_in_sequence_inner(a, decl_clock, seen, budget, warned)),
                Box::new(self.resolve_named_in_sequence_inner(c, decl_clock, seen, budget, warned)),
            ),
            Sequence::Repeat(s, n) => Sequence::Repeat(
                Box::new(self.resolve_named_in_sequence_inner(s, decl_clock, seen, budget, warned)),
                *n,
            ),
            other => other.clone(),
        }
    }
    /// Ekspansi satu referensi bernama (dengan substitusi argumen) lalu telusuri
    /// body hasil ekspansi agar alias bertingkat (s1 -> s2 -> expr) ikut
    /// tersubstitusi. seen mencegah siklus; budget/kedalaman mencegah ledakan.
    /// line/col = posisi referensi alias (untuk diagnostic yang akurat).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn expand_named(
        &mut self,
        original: &super::types::Sequence,
        name: Symbol,
        args: &[Expr],
        line: usize,
        col: usize,
        decl_clock: &mut Option<ClockEvent>,
        seen: &mut Vec<Symbol>,
        budget: &mut usize,
        warned: &mut bool,
    ) -> super::types::Sequence {
        if seen.contains(&name) {
            return original.clone();
        }
        let Some((body, clock)) = self.lookup_named_seq(&name, args) else {
            return original.clone();
        };
        // Posisi diagnostic: pakai posisi referensi alias; fallback ke token
        // saat ini bila AST tidak membawa posisi (0,0).
        let (warn_line, warn_col) = if line > 0 {
            (line, col)
        } else {
            (self.peek_line(), self.peek_col())
        };
        if seen.len() >= Self::SVA_EXPAND_MAX_DEPTH {
            if !*warned {
                *warned = true;
                self.push_warning_code_at(
                    DiagCode::ExpansionLimit,
                    format!(
                        "kedalaman ekspansi SVA sequence/property melebihi {} level; referensi dibiarkan unresolved",
                        Self::SVA_EXPAND_MAX_DEPTH
                    ),
                    warn_line,
                    warn_col,
                );
            }
            return original.clone();
        }
        let nodes = Self::seq_nodes(&body);
        if nodes > *budget {
            // Sekali per resolusi (bukan per sibling) agar tidak spam,
            // dengan posisi nyata + kode limit (bukan E1005 sintaks).
            if !*warned {
                *warned = true;
                self.push_warning_code_at(
                    DiagCode::ExpansionLimit,
                    format!(
                        "ekspansi SVA sequence/property melebihi budget {} node; referensi dibiarkan unresolved",
                        Self::SVA_EXPAND_NODE_BUDGET
                    ),
                    warn_line,
                    warn_col,
                );
            }
            return original.clone();
        }
        *budget -= nodes;
        if decl_clock.is_none() {
            *decl_clock = clock;
        }
        seen.push(name);
        let out = self.resolve_named_in_sequence_inner(&body, decl_clock, seen, budget, warned);
        seen.pop();
        out
    }
    /// Deteksi operator temporal PSL di body paren assertion (`a |-> b`,
    /// `a until b`, `a before b`) — lexer/expr parser tidak support.
    /// Precondition: pos di dalam `(` (setelah expect LParen di LANG-03 path).
    pub(crate) fn body_has_psl_operator(&self) -> bool {
        let mut depth = 0i32;
        let mut i = self.pos.get();
        while i < self.tokens.len() {
            let tok = &self.tokens[i].0;
            match tok {
                Token::Eof => break,
                Token::LParen | Token::LBrace | Token::LBrack => depth += 1,
                Token::RParen | Token::RBrace | Token::RBrack => {
                    depth -= 1;
                    if depth < 0 {
                        break;
                    }
                }
                Token::PipeArrow => return true,
                Token::Ident(s)
                    if s.as_str() == "until"
                        || s.as_str() == "before"
                        || s.as_str() == "next"
                        || s.as_str() == "within" =>
                {
                    return true;
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// Konsumu seluruh call balanced `(...)` (plus bracket/brace nested)
    /// sbg no-op. Preambilang: pos di `(` (Ident di-advance oleh caller).
    pub(crate) fn skip_balanced_call(&mut self) {
        let mut depth = 0i32;
        loop {
            match self.peek() {
                Token::Eof => break,
                Token::LParen | Token::LBrace | Token::LBrack => {
                    depth += 1;
                    self.advance();
                }
                Token::RParen | Token::RBrace | Token::RBrack => {
                    depth -= 1;
                    self.advance();
                    if depth <= 0 {
                        break;
                    }
                }
                _ => self.advance(),
            }
        }
    }

}
