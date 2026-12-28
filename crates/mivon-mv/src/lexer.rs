//! Mivon HDL (.mv) — Lexer.
//! Tokenizer bahasa baru Mivon. 1 file = 1 tanggung jawab: hanya tokenisasi.
//!
//! Token mencakup: identifier, keyword, literal (desimal/bertipe/real/string/
//! fill), operator biner/unary, dan delimiters. Posisi (line, col) dipertahankan
//! untuk diagnostics.

use crate::MvError;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    // ── Literal ──
    Ident(String),
    /// Desimal `123`
    Int(i64),
    /// Literal bertipe: (width, base char, digits) — `8'hFF`, `'b101`
    Sized(Option<i64>, char, String),
    /// `1.5`
    Real(f64),
    /// String `"..."`
    Str(String),
    /// Fill `'0` `'1` `'x` `'z`
    Fill(char),
    /// F33: Quote `'` — type cast `T'(expr)`. Hanya muncul bila `'` BUKAN
    /// bagian literal Fill/Sized (`'0`, `'b101`, `8'hFF`).
    Quote,

    // ── Keyword ──
    Module,
    Package,
    Type,
    Struct,
    Packed,
    Enum,
    Union,
    Interface,
    /// IEEE 1800 §25.5: `virtual interface` — virtual interface declaration.
    Virtual,
    Modport,
    In,
    Out,
    Inout,
    /// IEEE 1800 §13.4: `ref` — pass-by-reference arg func/task.
    Ref,
    Sig,
    Reg,
    Wire,
    Assign,
    /// IEEE 1800 §13.4: `defparam path = value;` — parameter override di luar instansi module.
    Defparam,
    /// F76: varian net (LRM 1800 §6.5) — `wand`/`wor`/`tri`/`tri0`/`tri1`/
    /// `triand`/`trior`/`supply0`/`supply1` (triand/trior = alias wand/wor).
    Wand,
    Wor,
    Tri,
    Tri0,
    Tri1,
    TriAnd,
    TriOr,
    Supply0,
    Supply1,
    /// F78: `bind` — ikat checker/verifikasi ke target hierarkis (LRM §23.11).
    Bind,
    /// F81: `covergroup`/`coverpoint`/`bins` — functional coverage (LRM §19).
    Covergroup,
    Coverpoint,
    Bins,
    /// `checker`/`endchecker` (LRM §17) — reserved: bukan konstruk `.mv`,
    /// dan tak boleh jadi identifier (emisinya ditolak parser SV).
    Checker,
    EndChecker,
    Const,
    Use,
    Seq,
    Comb,
    Always,
    Latch,
    Initial,
    Final,
    Inst,
    If,
    Else,
    Case,
    Casez,
    Casex,
    Priority,
    Unique,
    Unique0,
    Default,
    For,
    /// F38: `do { ... } while (cond)` — loop post-test
    Do,
    While,
    Repeat,
    Forever,
    Wait,
    /// F45: `disable fork` / `disable <label>` — terminasi child fork / blok bernama
    Disable,
    /// F46: `force x = v` / `release x` — fault injection testbench
    Force,
    Release,
    /// Kata kerja DSL — alias bentuk SV (`emit`/`override`/`restore`/
    /// `await`/`stop`). Dilempar ke AST yang sama, jadi codegen & check
    /// tidak perlu tahu asal tulisannya.
    Emit,
    Override,
    Restore,
    Await,
    Stop,
    Return,
    Break,
    Continue,
    Sync,
    Func,
    Task,
    /// `program name { ... }` — testbench program block (MIVON-HDL.md §7.3).
    Program,
    /// `class name [extends base] { ... }` — class declaration (MIVON-HDL.md §8).
    Class,
    /// `clocking name @(event) ... endclocking` — clocking block (SV LRM §14).
    Clocking,
    /// `` `timescale <unit> <precision> `` — preprocessor directive (LRM 1800 §3.10).
    /// Contoh: `timescale 1ns/1ps` atau `timescale 1ns 1ps`.
    Timescale(String, String),
    /// Preprocessor directive lain (`define, `ifdef, `include, `undef, dll.)
    /// yang dipertahankan sebagai teks mentah dan di-emit verbatim ke SV.
    Preprocessor(String),
    Var,
    Assert,
    Assume,
    Cover,
    Expect,
    Never,
    PosEdge,
    NegEdge,
    Dollar,
    /// F39: fork/join — konkurrensi branch (SV `fork ... join[_any|_none]`)
    Fork,
    Join,
    JoinAny,
    JoinNone,
    /// `foreach (arr[i]) { ... }` — loop elemen array unpacked
    Foreach,

    /// Escape hatch: `@sv { ... }` — teks SystemVerilog mentah yang di-emit
    /// verbatim (body diambil mentah dari source, ISOLASI dari lexer .mv —
    /// karakter apa pun lolos). Untuk konstruk SV yang belum didukung bahasa.
    RawSvh(String),

    // ── Constraint lanjutan (F12) ──
    Inside,
    Dist,
    Solve,
    Before,

    // ── Delimiter ──
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBrack,
    RBrack,
    Comma,
    Semi,
    Colon,
    Dot,
    DotDot,
    Scope, // ::
    Hash,  // #
    At,    // @
    Arrow, // ->
    Question,
    /// `:=` — bobot dist exact (F12)
    Equiv,
    /// `:/` — bobot dist dibagi (F12)
    ColonSlash,

    // ── SVA Sequence/Property operators (F85) ──
    /// `##` — delay operator in sequences
    HashHash,
    /// `##[` — delay range start
    HashHashLBrack,
    /// `|->` — overlapping implication
    PipeArrow,
    /// `|=>` — non-overlapping implication
    PipeFatArrow,
    /// `[*` — repeat operator start
    LBrackStar,
    /// `throughout` — sequence throughout
    Throughout,
    /// `first_match` — sequence first_match
    FirstMatch,
    /// `eventually` / `s_eventually` — property eventually
    Eventually,
    /// `nexttime` / `s_nexttime` — property nexttime
    Nexttime,
    /// `iff` — property iff
    Iff,
    /// `or` — sequence or
    Or,
    /// `and` — sequence and
    And,
    /// `intersect` — sequence intersect
    Intersect,
    /// `within` — sequence within
    Within,
    /// `with` — klausa `with (expr)` pada array manipulation method
    /// (`q.find with (item > 3)`, LRM 1800 §7.12.1)
    With,

    // ── Operator ──
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Power, // **
    Eq,    // ==
    Neq,   // !=
    CaseEq,
    CaseNeq,
    Lt,
    Gt,
    Ge,
    AmpAmp,
    PipePipe,
    Not,
    Amp,
    Pipe,
    Caret,
    Tilde,
    /// Binary XNOR `~^` / `^~` (LRM 1800 §11.13) — both spellings.
    TildeCaret,
    Shl,
    Shr,
    Sshl,
    Sshr,
    // F36: increment/decrement `++` / `--`
    PlusPlus,
    MinusMinus,
    // F36: compound assignment `+=` `-=` `*=` `/=` `%=` `<<=` `>>=` `&=` `|=` `^=`
    PlusEq,
    MinusEq,
    /// Indexed part-select `x[base +: w]` / `x[base -: w]` (LRM 1800 §11.8.2)
    PlusColon,
    MinusColon,
    StarEq,
    SlashEq,
    PercentEq,
    ShlEq,
    SshrEq,
    /// Streaming assignment `<<<=` / `>>>=` (IEEE 1800 §11.10).
    ShlStreamEq,
    SshrStreamEq,
    AndEq,
    OrEq,
    XorEq,
    /// `=` blocking assignment
    BlockingAssign,
    /// `<=` non-blocking assignment (juga Le di konteks ekspresi)
    NonBlockingAssign,

    Eof,
}

/// Kata kunci .mv (case-sensitive, huruf kecil).
fn keyword(s: &str) -> Option<Tok> {
    Some(match s {
        "module" => Tok::Module,
        "package" => Tok::Package,
        "type" => Tok::Type,
        "struct" => Tok::Struct,
        "packed" => Tok::Packed,
        "enum" => Tok::Enum,
        "union" => Tok::Union,
        "interface" => Tok::Interface,
        "virtual" => Tok::Virtual,
        "modport" => Tok::Modport,
        "in" => Tok::In,
        "out" => Tok::Out,
        "inout" => Tok::Inout,
        "ref" => Tok::Ref,
        "sig" => Tok::Sig,
        "reg" => Tok::Reg,
        "wire" => Tok::Wire,
        "assign" => Tok::Assign,
        "defparam" => Tok::Defparam,
        "wand" => Tok::Wand,
        "wor" => Tok::Wor,
        "tri" => Tok::Tri,
        "tri0" => Tok::Tri0,
        "tri1" => Tok::Tri1,
        "triand" => Tok::TriAnd,
        "trior" => Tok::TriOr,
        "supply0" => Tok::Supply0,
        "supply1" => Tok::Supply1,
        "bind" => Tok::Bind,
        "covergroup" => Tok::Covergroup,
        "coverpoint" => Tok::Coverpoint,
        "bins" => Tok::Bins,
        "checker" => Tok::Checker,
        "endchecker" => Tok::EndChecker,
        "const" => Tok::Const,
        "use" => Tok::Use,
        "seq" => Tok::Seq,
        "comb" => Tok::Comb,
        "always" => Tok::Always,
        "latch" => Tok::Latch,
        "initial" => Tok::Initial,
        "final" => Tok::Final,
        "inst" => Tok::Inst,
        "if" => Tok::If,
        "else" => Tok::Else,
        "case" => Tok::Case,
        "casez" => Tok::Casez,
        "casex" => Tok::Casex,
        "priority" => Tok::Priority,
        "unique" => Tok::Unique,
        "unique0" => Tok::Unique0,
        "default" => Tok::Default,
        "for" => Tok::For,
        "do" => Tok::Do,
        "while" => Tok::While,
        "repeat" => Tok::Repeat,
        "forever" => Tok::Forever,
        "wait" => Tok::Wait,
        "disable" => Tok::Disable,
        "force" => Tok::Force,
        "release" => Tok::Release,
        // Kata kerja DSL (bukan sintaks SystemVerilog) — alias dari bentuk
        // SV agar penulisan `.mv` tidak meniru SV mentah. Bentuk SV tetap
        // diterima (lihat `parser/stmt.rs`), jadi kode lama tidak rusak.
        //   emit ev        ≡ -> ev            (picu event)
        //   override x = v ≡ force x = v      (override paksa sinyal)
        //   restore x      ≡ release x        (lepas override)
        //   await all      ≡ wait fork        (tunggu semua child fork)
        //   stop fork      ≡ disable fork     (hentikan child fork)
        "emit" => Tok::Emit,
        "override" => Tok::Override,
        "restore" => Tok::Restore,
        "await" => Tok::Await,
        "stop" => Tok::Stop,
        "return" => Tok::Return,
        "break" => Tok::Break,
        "continue" => Tok::Continue,
        "sync" => Tok::Sync,
        "func" => Tok::Func,
        "task" => Tok::Task,
        "program" => Tok::Program,
        "class" => Tok::Class,
        "clocking" => Tok::Clocking,
        "var" => Tok::Var,
        "assert" => Tok::Assert,
        "assume" => Tok::Assume,
        "cover" => Tok::Cover,
        "expect" => Tok::Expect,
        "posedge" => Tok::PosEdge,
        "negedge" => Tok::NegEdge,
        "fork" => Tok::Fork,
        "join" => Tok::Join,
        "join_any" => Tok::JoinAny,
        "join_none" => Tok::JoinNone,
        "foreach" => Tok::Foreach,
        "inside" => Tok::Inside,
        "dist" => Tok::Dist,
        "solve" => Tok::Solve,
        "before" => Tok::Before,
        // SVA Sequence/Property keywords (F85)
        "throughout" => Tok::Throughout,
        "first_match" => Tok::FirstMatch,
        "eventually" => Tok::Eventually,
        "s_eventually" => Tok::Eventually,
        "nexttime" => Tok::Nexttime,
        "s_nexttime" => Tok::Nexttime,
        "never" => Tok::Never,
        "iff" => Tok::Iff,
        "or" => Tok::Or,
        "and" => Tok::And,
        "intersect" => Tok::Intersect,
        "within" => Tok::Within,
        "with" => Tok::With,
        _ => return None,
    })
}

/// Lex source `.mv` → Vec<(token, line, col)>.
pub fn tokenize(src: &str) -> Result<Vec<(Tok, usize, usize)>, MvError> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut at_sol = true;

    let err = |line: usize, col: usize, msg: String| MvError::new(line, col, msg);

    while i < chars.len() {
        let c = chars[i];

        // ── Whitespace ──
        if c.is_whitespace() {
            if c == '\n' {
                line += 1;
                col = 1;
                at_sol = true;
            } else {
                col += 1;
            }
            i += 1;
            continue;
        }

        let line_start = at_sol;
        at_sol = false;

        // ── Komentar ──
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
                col += 1;
            }
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            col += 2;
            loop {
                if i >= chars.len() {
                    return Err(err(line, col, "komentar /* */ tidak ditutup".to_string()));
                }
                if chars[i] == '\n' {
                    line += 1;
                    col = 1;
                } else {
                    col += 1;
                }
                if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                    i += 2;
                    col += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }

        let tok_line = line;
        let tok_col = col;

        // ── Identifier / keyword ──
        if c.is_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
                col += 1;
            }
            let text: String = chars[start..i].iter().collect();
            let tok = if text == "$" {
                Tok::Dollar
            } else {
                keyword(&text).unwrap_or(Tok::Ident(text))
            };
            out.push((tok, tok_line, tok_col));
            continue;
        }

        // ── Number / literal bertipe / fill ──
        if c.is_ascii_digit() {
            // Desimal atau real
            let start = i;
            // Digit (termasuk `_` sebagai pemisah groups, LRM 1800 §5.7.1)
            // atau awalan basis `'0x' '0o' '0b' (LRM 1800 §5.7.1).
            if c == '0' && i + 1 < chars.len() {
                let n = chars[i + 1].to_ascii_lowercase();
                if matches!(n, 'x' | 'o' | 'b') {
                    i += 2;
                    col += 2;
                    let dstart = i;
                    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                        i += 1;
                        col += 1;
                    }
                    let digits: String = chars[dstart..i].iter().collect();
                    let base = match n {
                        'x' => 'h',
                        'o' => 'o',
                        _ => 'b',
                    };
                    out.push((Tok::Sized(None, base, digits), tok_line, tok_col));
                    continue;
                }
            }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                i += 1;
                col += 1;
            }
            // Real: digits '.' digits, lalu opsional eksponen `e[+-]digits`.
            // `1e3` / `2.5e-2` valid SV (LRM 1800 §5.7.3) — sebelumnya gagal.
            let mut is_real = false;
            if i < chars.len()
                && chars[i] == '.'
                && i + 1 < chars.len()
                && chars[i + 1].is_ascii_digit()
            {
                is_real = true;
                i += 1;
                col += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                    col += 1;
                }
            }
            // Eksponen: `e|E` diikuti tanda opsional + digit. Hasilnya real
            // walau tanpa titik desimal (`1e3`, LRM 1800 §5.7.3).
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let mut j = i + 1;
                if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
                    j += 1;
                }
                if j < chars.len() && chars[j].is_ascii_digit() {
                    is_real = true;
                    while i < j {
                        i += 1;
                        col += 1;
                    }
                    while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                        i += 1;
                        col += 1;
                    }
                }
            }
            if is_real {
                let text: String = chars[start..i].iter().collect();
                let clean: String = text.chars().filter(|c| *c != '_').collect();
                match clean.parse::<f64>() {
                    Ok(v) => out.push((Tok::Real(v), tok_line, tok_col)),
                    Err(_) => {
                        return Err(err(
                            tok_line,
                            tok_col,
                            format!("real tidak valid: '{}'", text),
                        ))
                    }
                }
                continue;
            }
            // Literal bertipe: `8'hFF` — digits ' base digits
            if i < chars.len() && chars[i] == '\'' {
                let width: i64 = chars[start..i]
                    .iter()
                    .filter(|c| **c != '_')
                    .collect::<String>()
                    .parse()
                    .map_err(|_| err(tok_line, tok_col, "width literal tidak valid".into()))?;
                i += 1;
                col += 1;
                if i >= chars.len() {
                    return Err(err(
                        tok_line,
                        tok_col,
                        "literal bertipe tidak lengkap".to_string(),
                    ));
                }
                let base = chars[i].to_ascii_lowercase();
                if base == 's' {
                    // `32'shFF` — signedness ditegakkan di `.mv` lewat tipe,
                    // bukan lewat base literal. Menangkapnya di sini (dan
                    // membuangnya) akan menghilangkan signedness secara diam-diam.
                    return Err(err(
                        tok_line,
                        tok_col,
                        "base 's' tidak didukung .mv — pakai tipe signed: \
                         `sig x : signed logic[32] = 32'hFF`"
                            .to_string(),
                    ));
                }
                if !matches!(base, 'b' | 'o' | 'd' | 'h') {
                    return Err(err(
                        tok_line,
                        tok_col,
                        format!("base literal tidak dikenal: '{}'", base),
                    ));
                }
                i += 1;
                col += 1;
                let dstart = i;
                // `?` = wildcard don't-care (casez/casex) — bagian dari digit.
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric()
                        || chars[i] == '_'
                        || chars[i] == 'x'
                        || chars[i] == 'z'
                        || chars[i] == '?')
                {
                    i += 1;
                    col += 1;
                }
                let digits: String = chars[dstart..i].iter().collect();
                out.push((Tok::Sized(Some(width), base, digits), tok_line, tok_col));
                continue;
            }
            let text: String = chars[start..i].iter().collect();
            let clean: String = text.chars().filter(|c| *c != '_').collect();
            let v = clean.parse::<i64>().map_err(|_| {
                err(
                    tok_line,
                    tok_col,
                    format!("integer tidak valid: '{}'", text),
                )
            })?;
            out.push((Tok::Int(v), tok_line, tok_col));
            continue;
        }

        // ── Fill literal `'0` `'1` `'x` `'z` ──
        if c == '\'' {
            if i + 1 >= chars.len() {
                return Err(err(tok_line, tok_col, "' tanpa isi".to_string()));
            }
            let n = chars[i + 1];
            if matches!(n, '0' | '1' | 'x' | 'z') {
                // Pastikan bukan awal literal bertipe unsized `'b101`
                let is_fill = i + 2 >= chars.len()
                    || !(chars[i + 2].is_ascii_alphanumeric() || chars[i + 2] == '_')
                    || matches!(chars[i + 2], '0' | '1' | 'x' | 'z');
                if is_fill {
                    out.push((Tok::Fill(n), tok_line, tok_col));
                    i += 2;
                    col += 2;
                    continue;
                }
            }
            // Literal bertipe unsized `'b101`
            if i + 1 < chars.len() {
                let base = chars[i + 1].to_ascii_lowercase();
                if matches!(base, 'b' | 'o' | 'd' | 'h') {
                    i += 2;
                    col += 2;
                    let dstart = i;
                    while i < chars.len()
                        && (chars[i].is_ascii_alphanumeric()
                            || chars[i] == '_'
                            || chars[i] == 'x'
                            || chars[i] == 'z'
                            || chars[i] == '?')
                    {
                        i += 1;
                        col += 1;
                    }
                    let digits: String = chars[dstart..i].iter().collect();
                    out.push((Tok::Sized(None, base, digits), tok_line, tok_col));
                    continue;
                }
            }
            // F33: `'` type cast (`T'(expr)`) — bukan literal Fill/Sized.
            // Parser yang memvalidasi konteks (Quote harus setelah tipe).
            out.push((Tok::Quote, tok_line, tok_col));
            i += 1;
            col += 1;
            continue;
        }

        // ── Preprocessor directive: `timescale <unit> <precision> ──
        if c == '`' {
            if i + 1 < chars.len() && chars[i + 1].is_alphabetic() {
                let j = i + 1;
                let mut k = j;
                while k < chars.len() && (chars[k].is_alphanumeric() || chars[k] == '_') {
                    k += 1;
                }
                let directive: String = chars[j..k].iter().collect();
                if directive == "timescale" && line_start {
                    i = k;
                    col += 1 + (k - j);
                    // Lewati spasi
                    while i < chars.len() && chars[i].is_whitespace() {
                        if chars[i] == '\n' {
                            line += 1;
                            col = 1;
                        } else {
                            col += 1;
                        }
                        i += 1;
                    }
                    // Baca unit (mis. 1ns)
                    let start = i;
                    while i < chars.len()
                        && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '-')
                    {
                        i += 1;
                        col += 1;
                    }
                    let unit: String = chars[start..i].iter().collect();
                    // Lewati spasi atau '/' (untuk `timescale 1ns/1ps`)
                    while i < chars.len() && (chars[i].is_whitespace() || chars[i] == '/') {
                        if chars[i] == '\n' {
                            line += 1;
                            col = 1;
                        } else {
                            col += 1;
                        }
                        i += 1;
                    }
                    // Baca precision (mis. 1ps)
                    let start = i;
                    while i < chars.len()
                        && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '-')
                    {
                        i += 1;
                        col += 1;
                    }
                    let precision: String = chars[start..i].iter().collect();
                    out.push((Tok::Timescale(unit, precision), tok_line, tok_col));
                    at_sol = false;
                    continue;
                } else if line_start {
                    // Direktif preprocessor (`define, `ifdef, `include, `undef, dll.)
                    // di awal baris — tangkap seluruh sisanya hingga akhir baris.
                    while i < chars.len() && chars[i] != '\n' {
                        i += 1;
                        col += 1;
                    }
                    let rest: String = chars[k..i].iter().collect();
                    out.push((Tok::Preprocessor(format!("{directive}{rest}")), tok_line, tok_col));
                    at_sol = false;
                    continue;
                } else {
                    // Referensi makro di dalam ekspresi (bukan di awal baris).
                    // Emit sebagai Ident untuk forward-compat — backtick hilang
                    // tapi parser tidak hang. Direktif di awal baris tetap
                    // diproses sebagai Preprocessor.
                    out.push((Tok::Ident(directive), tok_line, tok_col));
                    at_sol = false;
                    continue;
                }
            } else {
                return Err(err(
                    tok_line,
                    tok_col,
                    "karakter tidak dikenal: '`'".to_string(),
                ));
            }
        }

        // ── String ──
        if c == '"' {
            i += 1;
            col += 1;
            let mut s = String::new();
            loop {
                if i >= chars.len() {
                    return Err(err(tok_line, tok_col, "string tidak ditutup".to_string()));
                }
                let ch = chars[i];
                if ch == '"' {
                    i += 1;
                    col += 1;
                    break;
                }
                if ch == '\\' && i + 1 < chars.len() {
                    let esc = chars[i + 1];
                    s.push('\\');
                    s.push(esc);
                    i += 2;
                    col += 2;
                    continue;
                }
                s.push(ch);
                i += 1;
                col += 1;
            }
            out.push((Tok::Str(s), tok_line, tok_col));
            continue;
        }

        // ── Escape hatch `@sv { ... }` ──
        // Body SV mentah diambil LANGSUNG dari source (bukan token stream) —
        // isolasi dari lexer .mv sehingga karakter apa pun (`.foo`, `|->`,
        // `"string"`, dsb.) lolos tanpa error. Scan brace-balance string-aware
        // hingga `}` penutup; seluruh isi jadi SATU token RawSvh.
        if c == '@' && is_atsv(&chars, i) {
            i += 3; // '@sv'
            col += 3;
            // lewati spasi sebelum `{`
            while i < chars.len() && chars[i].is_whitespace() {
                if chars[i] == '\n' {
                    line += 1;
                    col = 1;
                } else {
                    col += 1;
                }
                i += 1;
            }
            if i < chars.len() && chars[i] == '{' {
                i += 1;
                col += 1;
                let start = i;
                let mut depth = 1usize;
                let mut in_str = false;
                while i < chars.len() {
                    let ch = chars[i];
                    // komentar baris `//` — `{`/`}`/`"` di dalamnya TIDAK dihitung
                    if !in_str && ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
                        while i < chars.len() && chars[i] != '\n' {
                            i += 1;
                            col += 1;
                        }
                        continue;
                    }
                    // komentar blok `/* ... */` — isi diabaikan brace/string
                    if !in_str && ch == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
                        i += 2;
                        col += 2;
                        loop {
                            if i >= chars.len() {
                                break;
                            }
                            if chars[i] == '\n' {
                                line += 1;
                                col = 1;
                                i += 1;
                                continue;
                            }
                            if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                                i += 2;
                                col += 2;
                                break;
                            }
                            i += 1;
                            col += 1;
                        }
                        continue;
                    }
                    if in_str {
                        if ch == '"' {
                            in_str = false;
                        } else if ch == '\\' && i + 1 < chars.len() {
                            i += 2;
                            col += 2;
                            continue;
                        }
                    } else if ch == '"' {
                        in_str = true;
                    } else if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    } else if ch == '\n' {
                        line += 1;
                        col = 1;
                        i += 1;
                        continue;
                    }
                    i += 1;
                    col += 1;
                }
                let body: String = chars[start..i].iter().collect();
                i += 1; // konsumsi `}`
                out.push((Tok::RawSvh(body), tok_line, tok_col));
                continue;
            }
            // `@sv` tanpa `{` — fallback: perlakukan sebagai `@` + ident biasa
            // (pembatas berikutnya menangani `@`).
        }

        // ── Operator & delimiter ──
        let (tok, adv): (Tok, usize) = match c {
            '{' => (Tok::LBrace, 1),
            '}' => (Tok::RBrace, 1),
            '(' => (Tok::LParen, 1),
            ')' => (Tok::RParen, 1),
            '[' => {
                // SVA: `[*` (repeat operator)
                if peek(&chars, i, '*') {
                    (Tok::LBrackStar, 2)
                } else {
                    (Tok::LBrack, 1)
                }
            }
            ']' => (Tok::RBrack, 1),
            ',' => (Tok::Comma, 1),
            ';' => (Tok::Semi, 1),
            '?' => (Tok::Question, 1),
            '@' => (Tok::At, 1),
            '#' => {
                // SVA: `##` (delay) / `##[` (delay range)
                if peek(&chars, i, '#') {
                    if peek2(&chars, i, '[') {
                        (Tok::HashHashLBrack, 3)
                    } else {
                        (Tok::HashHash, 2)
                    }
                } else {
                    (Tok::Hash, 1)
                }
            }
            '~' => {
                // Binary XNOR `~^` — LRM 1800 §11.13. Sebelumnya `~`
                // selalu diperlakukan unary, sehingga `a ~^ b` gagal parse
                // padahal operator ini didokumentasikan di §6.6.
                if peek(&chars, i, '^') {
                    (Tok::TildeCaret, 2)
                } else {
                    (Tok::Tilde, 1)
                }
            }
            ':' => {
                if peek(&chars, i, ':') {
                    (Tok::Scope, 2)
                } else if peek(&chars, i, '=') {
                    // `:=` — bobot dist exact (F12)
                    (Tok::Equiv, 2)
                } else if peek(&chars, i, '/') {
                    // `:/` — bobot dist dibagi (F12)
                    (Tok::ColonSlash, 2)
                } else {
                    (Tok::Colon, 1)
                }
            }
            '.' => {
                if peek(&chars, i, '.') {
                    (Tok::DotDot, 2)
                } else {
                    (Tok::Dot, 1)
                }
            }
            '-' => {
                if peek(&chars, i, '>') {
                    (Tok::Arrow, 2)
                } else if peek(&chars, i, '-') {
                    // F36: `--` decrement
                    (Tok::MinusMinus, 2)
                } else if peek(&chars, i, ':') {
                    // indexed part-select turun `x[base -: w]`
                    (Tok::MinusColon, 2)
                } else if peek(&chars, i, '=') {
                    // F36: `-=` compound
                    (Tok::MinusEq, 2)
                } else {
                    (Tok::Minus, 1)
                }
            }
            '+' => {
                if peek(&chars, i, '+') {
                    // F36: `++` increment
                    (Tok::PlusPlus, 2)
                } else if peek(&chars, i, ':') {
                    // indexed part-select naik `x[base +: w]`
                    (Tok::PlusColon, 2)
                } else if peek(&chars, i, '=') {
                    // F36: `+=` compound
                    (Tok::PlusEq, 2)
                } else {
                    (Tok::Plus, 1)
                }
            }
            '*' => {
                if peek(&chars, i, '*') {
                    (Tok::Power, 2)
                } else if peek(&chars, i, '=') {
                    // F36: `*=` compound
                    (Tok::StarEq, 2)
                } else {
                    (Tok::Star, 1)
                }
            }
            '/' => {
                if peek(&chars, i, '=') {
                    // F36: `/=` compound
                    (Tok::SlashEq, 2)
                } else {
                    (Tok::Slash, 1)
                }
            }
            '%' => {
                if peek(&chars, i, '=') {
                    // F36: `%=` compound
                    (Tok::PercentEq, 2)
                } else {
                    (Tok::Percent, 1)
                }
            }
            '=' => {
                if peek(&chars, i, '=') {
                    if peek2(&chars, i, '=') {
                        (Tok::CaseEq, 3)
                    } else {
                        (Tok::Eq, 2)
                    }
                } else {
                    (Tok::BlockingAssign, 1)
                }
            }
            '!' => {
                if peek(&chars, i, '=') {
                    if peek2(&chars, i, '=') {
                        (Tok::CaseNeq, 3)
                    } else {
                        (Tok::Neq, 2)
                    }
                } else {
                    (Tok::Not, 1)
                }
            }
            '<' => {
                if peek(&chars, i, '<') {
                    // `<<<=` (streaming assign F36) / `<<<` (Sshl) / `<<=` (ShlEq F36) / `<<`
                    if i + 3 < chars.len()
                        && chars[i + 1] == '<'
                        && chars[i + 2] == '<'
                        && chars[i + 3] == '='
                    {
                        (Tok::ShlStreamEq, 4)
                    } else if peek2(&chars, i, '<') {
                        (Tok::Sshl, 3)
                    } else if peek2(&chars, i, '=') {
                        (Tok::ShlEq, 3)
                    } else {
                        (Tok::Shl, 2)
                    }
                } else if peek(&chars, i, '=') {
                    (Tok::NonBlockingAssign, 2)
                } else {
                    (Tok::Lt, 1)
                }
            }
            '>' => {
                if peek(&chars, i, '>') {
                    // `>>>=` (streaming assign F36) / `>>>` (Sshr) / `>>=` (SshrEq F36) / `>>`
                    if i + 3 < chars.len()
                        && chars[i + 1] == '>'
                        && chars[i + 2] == '>'
                        && chars[i + 3] == '='
                    {
                        (Tok::SshrStreamEq, 4)
                    } else if peek2(&chars, i, '>') {
                        (Tok::Sshr, 3)
                    } else if peek2(&chars, i, '=') {
                        (Tok::SshrEq, 3)
                    } else {
                        (Tok::Shr, 2)
                    }
                } else if peek(&chars, i, '=') {
                    (Tok::Ge, 2)
                } else {
                    (Tok::Gt, 1)
                }
            }
            '&' => {
                if peek(&chars, i, '&') {
                    (Tok::AmpAmp, 2)
                } else if peek(&chars, i, '=') {
                    // F36: `&=` compound
                    (Tok::AndEq, 2)
                } else {
                    (Tok::Amp, 1)
                }
            }
            '|' => {
                // SVA: `|=>` (non-overlapping implication) — check first
                // For `|=>`: chars[i]='|', chars[i+1]='=', chars[i+2]='>'
                if i + 2 < chars.len() && chars[i + 1] == '=' && chars[i + 2] == '>' {
                    (Tok::PipeFatArrow, 4)
                } else if peek(&chars, i, '-') {
                    // SVA: `|->` (overlapping implication)
                    if peek2(&chars, i, '>') {
                        (Tok::PipeArrow, 3)
                    } else {
                        (Tok::Pipe, 1)
                    }
                } else if peek(&chars, i, '|') {
                    (Tok::PipePipe, 2)
                } else if peek(&chars, i, '=') {
                    // F36: `|=` compound
                    (Tok::OrEq, 2)
                } else {
                    (Tok::Pipe, 1)
                }
            }
            '^' => {
                if peek(&chars, i, '=') {
                    // F36: `^=` compound
                    (Tok::XorEq, 2)
                } else if peek(&chars, i, '~') {
                    // Binary XNOR `^~` — ejaan alternatif dari `~^`
                    // (LRM 1800 §11.13)
                    (Tok::TildeCaret, 2)
                } else {
                    (Tok::Caret, 1)
                }
            }
            _ => {
                return Err(err(
                    tok_line,
                    tok_col,
                    format!("karakter tidak dikenal: '{}'", c),
                ));
            }
        };
        out.push((tok, tok_line, tok_col));
        i += adv;
        col += adv;
    }

    out.push((Tok::Eof, line, col));
    Ok(out)
}

fn peek(chars: &[char], i: usize, c: char) -> bool {
    i + 1 < chars.len() && chars[i + 1] == c
}

/// Deteksi `@sv` — `@` diikuti huruf `sv` (bukan `@(...)` event control).
/// `i` menunjuk ke `'@'`.
fn is_atsv(chars: &[char], i: usize) -> bool {
    i + 2 < chars.len() && chars[i + 1] == 's' && chars[i + 2] == 'v'
}

fn peek2(chars: &[char], i: usize, c: char) -> bool {
    i + 2 < chars.len() && chars[i + 2] == c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(src: &str) -> Vec<Tok> {
        tokenize(src)
            .unwrap()
            .into_iter()
            .map(|(t, _, _)| t)
            .collect()
    }

    #[test]
    fn lex_basic_keywords() {
        let t = toks("module counter { in clk : bit }");
        assert_eq!(
            t,
            vec![
                Tok::Module,
                Tok::Ident("counter".into()),
                Tok::LBrace,
                Tok::In,
                Tok::Ident("clk".into()),
                Tok::Colon,
                Tok::Ident("bit".into()),
                Tok::RBrace,
                Tok::Eof,
            ]
        );
    }

    #[test]
    fn lex_numbers() {
        let t = toks("8'hFF 32'd10 'b101 123 1.5 '0 'x");
        assert_eq!(
            t,
            vec![
                Tok::Sized(Some(8), 'h', "FF".into()),
                Tok::Sized(Some(32), 'd', "10".into()),
                Tok::Sized(None, 'b', "101".into()),
                Tok::Int(123),
                Tok::Real(1.5),
                Tok::Fill('0'),
                Tok::Fill('x'),
                Tok::Eof,
            ]
        );
    }

    #[test]
    fn lex_operators() {
        let t = toks("a <= b a == b a <= b a && b a <<< b a[3:0] pkg::item #5 @(posedge clk)");
        assert!(t.contains(&Tok::NonBlockingAssign));
        assert!(t.contains(&Tok::Eq));
        assert!(t.contains(&Tok::AmpAmp));
        assert!(t.contains(&Tok::Sshl));
        assert!(t.contains(&Tok::Scope));
        assert!(t.contains(&Tok::Hash));
        assert!(t.contains(&Tok::At));
        assert!(t.contains(&Tok::PosEdge));
        assert!(t.contains(&Tok::Colon));
    }

    #[test]
    fn lex_comments() {
        let t = toks("// baris satu\nmodule x // komentar\n /* blok */ { }");
        assert!(t.contains(&Tok::Module));
        assert!(t.contains(&Tok::LBrace));
        assert!(t.contains(&Tok::RBrace));
    }

    #[test]
    fn lex_arrow_and_dotdot() {
        let t = toks("i in 0..N a -> b");
        assert!(t.contains(&Tok::DotDot));
        assert!(t.contains(&Tok::Arrow));
    }

    #[test]
    fn lex_constraint_advanced() {
        // F12: keyword constraint lanjutan + bobot dist `:=`/`:/`
        let t = toks("x inside {[1:10], 20} y dist {0 := 1, [1:5] :/ 9} solve a before b");
        assert!(t.contains(&Tok::Inside));
        assert!(t.contains(&Tok::Dist));
        assert!(t.contains(&Tok::Solve));
        assert!(t.contains(&Tok::Before));
        assert!(t.contains(&Tok::Equiv));
        assert!(t.contains(&Tok::ColonSlash));
        // `::` tetap scope, `:` tetap colon
        let t2 = toks("pkg::item a : bit c ? x : y");
        assert!(t2.contains(&Tok::Scope));
        assert!(!t2.contains(&Tok::Equiv));
        assert!(!t2.contains(&Tok::ColonSlash));
    }

    #[test]
    fn lex_wire_assign_keywords() {
        // F75: `wire` (net) + `assign` (continuous) — reserved, bukan Ident.
        let t = toks("wire w : bit assign y = w");
        assert!(t.contains(&Tok::Wire), "{t:?}");
        assert!(t.contains(&Tok::Assign), "{t:?}");
        assert!(!t.contains(&Tok::Ident("wire".into())), "{t:?}");
        assert!(!t.contains(&Tok::Ident("assign".into())), "{t:?}");
    }

    #[test]
    fn lex_net_kind_keywords() {
        // F76: varian net (LRM §6.5) — reserved, bukan Ident.
        let t = toks("wand a wor b tri c tri0 d tri1 e triand f trior g supply0 h supply1 i");
        assert!(t.contains(&Tok::Wand), "{t:?}");
        assert!(t.contains(&Tok::Wor), "{t:?}");
        assert!(t.contains(&Tok::Tri), "{t:?}");
        assert!(t.contains(&Tok::Tri0), "{t:?}");
        assert!(t.contains(&Tok::Tri1), "{t:?}");
        assert!(t.contains(&Tok::TriAnd), "{t:?}");
        assert!(t.contains(&Tok::TriOr), "{t:?}");
        assert!(t.contains(&Tok::Supply0), "{t:?}");
        assert!(t.contains(&Tok::Supply1), "{t:?}");
    }

    #[test]
    fn lex_bind_keyword() {
        // F78: `bind` (LRM §23.11) — reserved, bukan Ident.
        let t = toks("bind u_dut fmon u_chk (.clk)");
        assert!(t.contains(&Tok::Bind), "{t:?}");
        assert!(!t.contains(&Tok::Ident("bind".into())), "{t:?}");
    }

    #[test]
    fn lex_covergroup_keywords() {
        // F81: `covergroup`/`coverpoint`/`bins` (LRM §19) — reserved.
        let t = toks("covergroup cg @(posedge clk) { coverpoint x { bins a = {0} } }");
        assert!(t.contains(&Tok::Covergroup), "{t:?}");
        assert!(t.contains(&Tok::Coverpoint), "{t:?}");
        assert!(t.contains(&Tok::Bins), "{t:?}");
    }

    #[test]
    fn lex_checker_reserved() {
        // `checker`/`endchecker` (LRM §17) bukan konstruk `.mv` dan tak boleh
        // jadi identifier — emisinya (`module checker`) ditolak parser SV.
        let t = toks("checker endchecker");
        assert!(t.contains(&Tok::Checker), "{t:?}");
        assert!(t.contains(&Tok::EndChecker), "{t:?}");
        let e = crate::parser::parse("module checker {\n in clk : bit\n}\n").unwrap_err();
        assert!(e.msg.contains("identifier"), "msg: {}", e.msg);
    }
}

#[cfg(test)]
mod literal_tests {
    use super::*;

    fn toks_of(src: &str) -> Vec<Tok> {
        tokenize(src)
            .unwrap_or_else(|e| panic!("lex {src:?}: {}", e))
            .into_iter()
            .map(|(t, _, _)| t)
            .collect()
    }

    #[test]
    fn lex_real_exponent_without_decimal_point() {
        // `1e3` / `2.5e-2` — LRM 1800 §5.7.3. Sebelumnya `1e3` gagal lex
        // (harus ada titik desimal dulu).
        let t = toks_of("1e3 2.5e-2 1E+3 3.0e0");
        assert!(t.contains(&Tok::Real(1000.0)), "{t:?}");
        assert!(t.contains(&Tok::Real(0.025)), "{t:?}");
        assert!(t.contains(&Tok::Real(3.0)), "{t:?}");
    }

    #[test]
    fn lex_base_prefix_without_size() {
        // Awalan basis tanpa lebar: `0xFF` ≡ `8'hFF` (LRM 1800 §5.7.1).
        let t = toks_of("0xFF 0o17 0b1011 0x_F");
        assert!(t.contains(&Tok::Sized(None, 'h', "FF".into())), "{t:?}");
        assert!(t.contains(&Tok::Sized(None, 'o', "17".into())), "{t:?}");
        assert!(t.contains(&Tok::Sized(None, 'b', "1011".into())), "{t:?}");
        // underscore diabaikan
        assert!(t.contains(&Tok::Sized(None, 'h', "_F".into())), "{t:?}");
    }

    #[test]
    fn lex_underscore_in_decimal() {
        let t = toks_of("1_000_000");
        assert!(t.contains(&Tok::Int(1_000_000)), "{t:?}");
    }

    #[test]
    fn lex_signed_base_rejected_with_hint() {
        // `32'shFF` Signedness di `.mv` ditegakkan lewat TIPE, bukan lewat
        // base literal. Menangkapnya lalu membuangnya akan menghilangkan
        // signedness secara diam-diam — jadi ditolak dengan petunjuk.
        let e = tokenize("32'shFF").unwrap_err();
        assert!(e.msg.contains("signed"), "msg: {}", e.msg);
    }

    #[test]
    fn lex_binary_xnor_both_spellings() {
        // `~^` dan `^~` → token sama (LRM 1800 §11.13).
        let t = toks_of("a ~^ b a ^~ b");
        assert_eq!(
            t.iter().filter(|x| **x == Tok::TildeCaret).count(),
            2,
            "{t:?}"
        );
        // `~` unary tetap tokenizer sendiri
        assert!(t.contains(&Tok::Ident("a".into())), "{t:?}");
    }

    #[test]
    fn lex_indexed_part_select_tokens() {
        let t = toks_of("a[3 +: 8] a[3 -: 8]");
        assert!(t.contains(&Tok::PlusColon), "{t:?}");
        assert!(t.contains(&Tok::MinusColon), "{t:?}");
    }
}
