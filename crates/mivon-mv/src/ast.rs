//! Mivon HDL (.mv) — AST (Abstract Syntax Tree).
//! Bahasa baru milik Mivon yang di-transpile ke SystemVerilog (.sv/.svh).
//! Lihat MIVON-HDL.md untuk spesifikasi lengkap.
//!
//! 1 file = 1 tanggung jawab: hanya definisi tipe AST, tanpa parsing/codegen.

/// Arah port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    In,
    Out,
    Inout,
    /// IEEE 1800 §13.4: `ref` — pass-by-reference arg untuk func/task.
    Ref,
}

/// Tipe data Mivon HDL.
#[derive(Debug, Clone, PartialEq)]
pub enum MvType {
    /// `bit` — 1-bit 2-state
    Bit,
    /// `logic` / `logic[N]` / `logic[msb:lsb]`
    Logic(Option<(Expr, Expr)>),
    /// `signed logic[N]`
    Signed(Box<MvType>),
    Int,
    Uint,
    LongInt,
    ULongInt,
    ShortInt,
    Byte,
    Real,
    /// `shortreal` — floating point 32-bit (IEEE 1800 §6.4), beda dari `real` (64-bit).
    ShortReal,
    Time,
    Str,
    /// Tipe user-defined: `State`, `Packet`, `Addr`, ... Posisi (line, col)
    /// untuk E2005 tipe tak dikenal (F11).
    Named(String, usize, usize),
    /// Array unpacked `Type[N][M]`
    Array(Box<MvType>, Vec<Expr>),
    /// Queue SV `Type[$]` — dynamic array (push_back/pop_front/size/delete).
    /// F40: `sig q : logic[7:0][$]` → SV `logic [7:0] q[$];`.
    Queue(Box<MvType>),
    /// Associative array SV `Type[*]` / `Type[string]` (LRM 1800 §6.6.3).
    /// Index tipe: `Int` (default, `Type[*]`) atau `Str` (`Type[string]`).
    /// F56: `sig aa : logic[7:0][*]` → SV `logic [7:0] aa[*];`.
    AssocArray(Box<MvType>, Box<MvType>),
}

/// Ekspresi Mivon HDL.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// Desimal `123`
    Int(i64),
    /// Literal bertipe `8'hFF`, `'b101` (width opsional) — posisi (line, col)
    /// untuk E2006 (F11).
    Sized(Option<i64>, char, String, usize, usize),
    /// `1.5`
    Real(f64),
    /// Fill literal `'0` `'1` `'x` `'z`
    Fill(char),
    /// String literal
    Str(String),
    /// Ident `count` — membawa posisi (line, col) untuk E2001 (F11).
    Ident(String, usize, usize),
    /// Scoped `pkg::item` — posisi (line, col) untuk E2001 (F11).
    Scoped(String, String, usize, usize),
    /// F33: type cast `T'(expr)` / `Word16'(x)` — tipe target (bisa type
    /// param `T`, typedef, tipe dasar, scoped `pkg::T`). Posisi (line, col)
    /// untuk error validasi.
    Cast {
        // Box<MvType> — MvType::Logic menyimpan Expr tanpa Box, jadi perlu
        // indirection utk memutus rekursi Expr ↔ MvType (E0072).
        ty: Box<MvType>,
        expr: Box<Expr>,
        line: usize,
        col: usize,
    },
    /// Unary `-x`, `~x`, `!x`, `&x`, `|x`, `^x`
    Unary(String, Box<Expr>),
    /// F37: `++x` / `x++` / `--x` / `x--` di level EKSPRESI (RHS).
    /// inc = true utk `++`, false utk `--`; pre = true utk prefix `++x`,
    /// false utk postfix `x++`.
    IncDec {
        inc: bool,
        pre: bool,
        expr: Box<Expr>,
    },
    /// Binary `a + b`, `a && b`, `a == b`, `a <= b` ...
    Binary(String, Box<Expr>, Box<Expr>),
    /// Streaming concatenation `{a, b} >> n` / `n << {a, b}` (IEEE 1800 §11.10).
    /// `op` = ">>" or "<<", `slice_size` = n (bit count), `slices` = [a, b].
    StreamingConcat {
        op: String,
        slice_size: Box<Expr>,
        slices: Vec<Expr>,
    },
    /// Ternary `c ? a : b`
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    /// Call `$display(...)`, `clog2(...)`, `pkg::func(...)`.
    /// `(line, col)` = posisi nama fungsi — dipakai E2011 (jumlah argumen).
    Call(String, Vec<Expr>, usize, usize),
    /// System function call: `$info`, `$display`, `$finish`, `$random`, etc.
    /// `(line, col)` = posisi nama — dipakai E2011 (jumlah argumen).
    SysFunc(String, Option<Vec<Expr>>, usize, usize),
    /// Named argument dalam call: `f(10, factor = 4)` — nama dengan `=`,
    /// di-emit SV `.factor(4)`. Hanya valid di argumen call.
    NamedArg { name: String, expr: Box<Expr> },
    /// Method call `obj.method(args)` (obj bisa `this`/`super`/var)
    MethodCall {
        obj: Box<Expr>,
        method: String,
        args: Vec<Expr>,
        /// Klausa `with (expr)` pada array manipulation method
        /// (`q.find with (item > 3)`, LRM 1800 §7.12.1). Iterator implisit
        /// `item` di-bind saat simulasi. `None` bila tak ada.
        with_clause: Option<Box<Expr>>,
        /// posisi nama method — E2011
        line: usize,
        col: usize,
    },
    /// Member `packet.valid` — posisi (line, col) untuk E2001 field (F11).
    Member(Box<Expr>, String, usize, usize),
    /// Index `q[i]`
    Index(Box<Expr>, Box<Expr>),
    /// Range select `q[i-1:0]`
    Range(Box<Expr>, Box<Expr>, Box<Expr>),
    /// Indexed part-select `q[i +: 8]` (naik) / `q[i -: 8]` (turun).
    /// `width` adalah LEBAR bit, bukan indeks akhir — LRM 1800 §11.8.2.
    PartSelect {
        base: Box<Expr>,
        from: Box<Expr>,
        width: Box<Expr>,
        /// true = `+:` (naik), false = `-:` (turun)
        plus: bool,
    },
    /// Concatenation `{a, b}`
    Concat(Vec<Expr>),
    /// Array literal `'{e0, e1, ...}` (assignment pattern) — unpacked array
    /// initializer/deklarasi ROM. Di-emit `'{...}` (bukan concat `{...}`).
    ArrayLit(Vec<Expr>),
    /// Struct assignment pattern `'{field: value, ...}` (F50) — inisialisasi
    /// struct packed dengan nama field. Di-emit `'{field: value, ...}`.
    StructLit {
        fields: Vec<(String, Expr, usize, usize)>,
    },
    /// Replication `{n{a}}`
    Replicate(Box<Expr>, Box<Expr>),
    /// Paren `(a + b)`
    Paren(Box<Expr>),
    /// `x inside {a, b, [lo:hi]}` — constraint membership, urutan item dijaga (F12).
    Inside {
        expr: Box<Expr>,
        items: Vec<InsideItem>,
    },
    /// `x dist { 0 := 10, [1:5] :/ 20 }` — constraint distribusi (F12).
    Dist {
        expr: Box<Expr>,
        items: Vec<DistItem>,
    },
}

/// Satu anggota himpunan `inside`: nilai tunggal atau rentang `[lo:hi]` (F12).
#[derive(Debug, Clone, PartialEq)]
pub enum InsideItem {
    Value(Expr),
    Range(Expr, Expr),
}

/// Item `dist`: nilai tunggal atau range `[lo:hi]` dengan bobot (F12).
/// `exact = true` → `:=` (tiap nilai dapat bobot penuh); `false` → `:/`
/// (bobot dibagi rata antar nilai dalam range).
#[derive(Debug, Clone, PartialEq)]
pub struct DistItem {
    /// Nilai tunggal (dipakai saat `range` None).
    pub value: Expr,
    /// Range `[lo:hi]` (opsional).
    pub range: Option<(Expr, Expr)>,
    pub weight: Expr,
    pub exact: bool,
}

/// Statement Mivon HDL.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    /// `{ stmt* }`
    Block(Vec<Stmt>),
    /// F47: `label : { stmt* }` — blok bernama (emit `begin : label ... end`).
    /// Dipakai target `disable <label>` (F45) — label harus unik per scope.
    NamedBlock {
        name: String,
        stmts: Vec<Stmt>,
    },
    /// `lhs = rhs` (blocking) / `lhs <= rhs` (non-blocking).
    /// Posisi (line, col) statement untuk E2002/E2003/E2004 (F11).
    Assign {
        lhs: Expr,
        rhs: Expr,
        nba: bool,
        line: usize,
        col: usize,
    },
    /// F36: `lhs += rhs` — compound assignment (blocking). op salah satu dari
    /// "+=" "-=" "*=" "/=" "%=" "<<=" ">>=" "&=" "|=" "^="".
    CompoundAssign {
        lhs: Expr,
        op: String,
        rhs: Expr,
        line: usize,
        col: usize,
    },
    /// F36/F37: `lhs++` / `++lhs` — increment/decrement (blocking).
    /// inc = true utk `++`, false utk `--`; pre = true utk prefix `++lhs`
    /// (F37), false utk postfix `lhs++` (F36). Hasil statement-level identik.
    IncDec {
        lhs: Expr,
        inc: bool,
        pre: bool,
        line: usize,
        col: usize,
    },
    /// `if (cond) then else` — `qual` = qualifier `unique`/`unique0`/
    /// `priority` (None utk `if` biasa). Qualifier hanya di head rantai;
    /// `else if` lanjutan selalu plain (LRM 1800 §12.5).
    If {
        cond: Expr,
        then: Box<Stmt>,
        els: Option<Box<Stmt>>,
        qual: Option<String>,
    },
    /// `case (expr) { items... default: ... }` (F26: qualifier
    /// priority/unique/unique0 + kind casez/casex — `qual` None utk `case`
    /// biasa, `kind` "case"/"casez"/"casex").
    Case {
        expr: Expr,
        items: Vec<(Vec<Expr>, Stmt)>,
        default: Option<Box<Stmt>>,
        qual: Option<String>,
        kind: String,
        /// posisi keyword `case` — E2013 (label duplikat)
        line: usize,
        col: usize,
    },
    /// `case (expr) inside { v: ...; [lo:hi]: ...; default: ... }` —
    /// membership + rentang (LRM 1800 §12.5). Label `InsideItem::Value`
    /// atau `Range` (bukan `Expr` biasa — `[lo:hi]` bukan select di sini).
    CaseInside {
        expr: Expr,
        items: Vec<(Vec<InsideItem>, Stmt)>,
        default: Option<Box<Stmt>>,
        qual: Option<String>,
        /// posisi keyword `case` — E2013 (label duplikat)
        line: usize,
        col: usize,
    },
    /// `for var in from..to { body }` — optional `step` : `for i in 0..N step 2`
    /// → increment `i = i + 2` di SV (default `+ 1`).
    For {
        var: String,
        from: Expr,
        to: Expr,
        step: Option<Expr>,
        body: Box<Stmt>,
    },
    /// `while (cond) { body }`
    While {
        cond: Expr,
        body: Box<Stmt>,
    },
    /// F38: `do { body } while (cond)` — loop post-test (body dijalankan
    /// minimal sekali).
    DoWhile {
        cond: Expr,
        body: Box<Stmt>,
    },
    /// F38: event trigger `->ev` — memicu event named (emisi `-> ev;`).
    EventTrigger(Expr),
    /// `repeat (count) { body }`
    Repeat {
        count: Expr,
        body: Box<Stmt>,
    },
    /// `forever { body }`
    Forever(Box<Stmt>),
    /// `wait (cond) { body }`
    Wait {
        cond: Expr,
        body: Box<Stmt>,
    },
    /// F45: `wait fork;` — tunggu semua child fork milik proses ini selesai.
    WaitFork,
    /// F45: `disable fork;` / `disable <label>;` — terminasi child fork / blok bernama.
    Disable {
        name: String,
    },
    /// F46: `force x = expr;` — override paksa sinyal (fault injection TB).
    /// Blocking, seperti `=`: hanya di luar `seq`.
    Force {
        lhs: Expr,
        rhs: Expr,
        line: usize,
        col: usize,
    },
    /// F46: `release x;` — lepas force, sinyal kembali ke driver.
    Release {
        target: Expr,
    },
    /// `@(event) body` — body opsional (untuk `repeat (n) @(posedge clk)`).
    Event {
        expr: Expr,
        body: Option<Box<Stmt>>,
    },
    /// `#amt body`
    Delay {
        amt: Expr,
        body: Box<Stmt>,
    },
    /// Expression statement `$display(...)`
    ExprStmt(Expr),
    /// `var r : int = 0` — deklarasi variabel lokal (di dalam func/task)
    VarDecl {
        names: Vec<String>,
        ty: MvType,
        init: Option<Expr>,
        line: usize,
        col: usize,
    },
    /// `return expr`
    Return(Option<Expr>, usize, usize),
    Break(usize, usize),
    Continue(usize, usize),
    /// F39: `fork { ... } join / join_any / join_none` — branch berjalan
    /// konkurren (masing-masing independen, delay sendiri).
    Fork {
        branches: Vec<Stmt>,
        join: ForkJoin,
    },
    /// `foreach (arr[i]) { body }` / `foreach (mat[i][j]) ...` — loop per
    /// elemen array unpacked (index var otomatis bertipe int).
    Foreach {
        arr: String,
        inds: Vec<String>,
        body: Box<Stmt>,
    },
    /// `assert (cond) pass [else fail]`
    Assert {
        cond: Expr,
        pass: Option<Box<Stmt>>,
        fail: Option<Box<Stmt>>,
    },
    /// `assert property (...)` — concurrent assertion.
    /// Body dipertahankan RAW (teks persis di antara `(` dan `)`) karena
    /// berisi operator SVA (`|->`, `##`) yang bukan token `.mv` — emisi 1:1.
    AssertProperty(String),
    /// `assume (cond) pass [else fail]` — asumsi formal (mirror `assert`,
    /// LRM 1800 §20.11: branch pass diakhiri `;` sebelum `else`).
    Assume {
        cond: Expr,
        pass: Option<Box<Stmt>>,
        fail: Option<Box<Stmt>>,
    },
    /// `assume property (...)` — asumsi concurrent (module item, LRM 1800 §14).
    /// Body RAW seperti `AssertProperty`.
    AssumeProperty(String),
    /// `cover (cond) [pass]` — titik coverage (tanpa `else`: tak ada cabang
    /// gagal; bila `cond` benar, `pass` jalan + hit dicatat engine).
    Cover {
        cond: Expr,
        pass: Option<Box<Stmt>>,
    },
    /// `cover property (...)` — cover concurrent (module item, LRM 1800 §14).
    /// Body RAW seperti `AssertProperty`.
    CoverProperty(String),

    // ── SVA Native Assertions (F85) ──────────────────────────────────────
    /// `assert property (expr) [pass] [else fail]` — structured concurrent assertion
    AssertPropertyStruct {
        prop: Box<SvaPropExpr>,
        pass: Option<Box<Stmt>>,
        fail: Option<Box<Stmt>>,
        line: usize,
        col: usize,
    },
    /// `assume property (expr) [pass] [else fail]` — structured concurrent assumption
    AssumePropertyStruct {
        prop: Box<SvaPropExpr>,
        pass: Option<Box<Stmt>>,
        fail: Option<Box<Stmt>>,
        line: usize,
        col: usize,
    },
    /// `cover property (expr) [pass]` — structured concurrent cover
    CoverPropertyStruct {
        prop: Box<SvaPropExpr>,
        pass: Option<Box<Stmt>>,
        line: usize,
        col: usize,
    },
    /// `expect (property) [pass] [else fail]` — concurrent assertion yang
    /// menunggu properti terjadi (LRM 1800 §16.14). Statement prosedural,
    /// bukan module item. Di-emit sebagai `expect (...) ...` ke SV.
    ExpectPropertyStruct {
        prop: Box<SvaPropExpr>,
        pass: Option<Box<Stmt>>,
        fail: Option<Box<Stmt>>,
        line: usize,
        col: usize,
    },

    // ── SVA Sequence/Property (F85) ──────────────────────────────────────
    /// Sequence expression: `##1`, `##[1:3]`, `[*N]`, `seq1 |-> seq2`,
    /// `seq1 or seq2`, `seq1 and seq2`, `seq1 intersect seq2`,
    /// `first_match(seq)`, `seq1 throughout seq2`, `seq1 within seq2`.
    Sequence(Box<SvaSeqExpr>),
    /// Property expression: `always seq`, `never seq`, `eventually seq`,
    /// `nexttime seq`, `seq1 |-> seq2` (as property), `iff (cond) prop`,
    /// `disable iff (cond) prop`, `property ( ... )`.
    Property(Box<SvaPropExpr>),

    /// Escape hatch: `@sv { ... }` — teks SystemVerilog mentah yang di-emit
    /// verbatim (untuk konstruk SV yang belum didukung bahasa). Body diambil
    /// mentah dari source oleh lexer (bukan token .mv).
    RawSvh(String),
}

/// SVA Sequence expression (F85) — LRM 1800 §16.12-16.16.
/// Representasi terstruktur untuk ekspresi sequence: `##N`, `##[M:N]`,
/// `[*N]`, implikasi `|->`/`|=>`, kombinasi `or`/`and`/`intersect`,
/// `first_match()`, `throughout`, `within`.
#[derive(Debug, Clone, PartialEq)]
pub enum SvaSeqExpr {
    /// Boolean expression (base sequence)
    Expr(Expr),
    /// Delay: `seq1 ##N seq2` atau `seq1 ##[M:N] seq2`
    Delay {
        left: Box<SvaSeqExpr>,
        right: Box<SvaSeqExpr>,
        min: Expr,
        max: Option<Expr>,
    },
    /// Repeat: `[*N]` atau `[*M:N]`
    Repeat {
        expr: Box<SvaSeqExpr>,
        min: Expr,
        max: Option<Expr>,
    },
    /// Overlapping implication: `seq1 |-> seq2`
    Implies {
        left: Box<SvaSeqExpr>,
        right: Box<SvaSeqExpr>,
    },
    /// Non-overlapping implication: `seq1 |=> seq2`
    NextImplies {
        left: Box<SvaSeqExpr>,
        right: Box<SvaSeqExpr>,
    },
    /// Or: `seq1 or seq2`
    Or {
        left: Box<SvaSeqExpr>,
        right: Box<SvaSeqExpr>,
    },
    /// And: `seq1 and seq2`
    And {
        left: Box<SvaSeqExpr>,
        right: Box<SvaSeqExpr>,
    },
    /// Intersect: `seq1 intersect seq2`
    Intersect {
        left: Box<SvaSeqExpr>,
        right: Box<SvaSeqExpr>,
    },
    /// First match: `first_match(seq)`
    FirstMatch { expr: Box<SvaSeqExpr> },
    /// Throughout: `seq1 throughout seq2`
    Throughout {
        left: Box<SvaSeqExpr>,
        right: Box<SvaSeqExpr>,
    },
    /// Within: `seq1 within seq2`
    Within {
        left: Box<SvaSeqExpr>,
        right: Box<SvaSeqExpr>,
    },
    /// Edge detector: `$rose(expr)`, `$fell(expr)`, `$stable(expr)`,
    /// `$changed(expr)`, `$inverted(expr)` (IEEE 1800 §16.11).
    /// `kind` = "rose"/"fell"/"stable"/"changed"/"inverted".
    Edge { kind: String, expr: Expr },
}

/// SVA Property expression (F85) — LRM 1800 §16.12-16.16.
/// Representasi terstruktur untuk ekspresi property: `always seq`,
/// `never seq`, `eventually seq`, `nexttime seq`,
/// `seq1 |-> seq2` (as property), `iff (cond) prop`,
/// `disable iff (cond) prop`.
#[derive(Debug, Clone, PartialEq)]
pub enum SvaPropExpr {
    /// Sequence as property (strong property)
    Seq(Box<SvaSeqExpr>),
    /// Always: `always seq`
    Always { expr: Box<SvaSeqExpr> },
    /// Never: `never seq`
    Never { expr: Box<SvaSeqExpr> },
    /// Eventually: `eventually seq` / `s_eventually seq`
    Eventually { expr: Box<SvaSeqExpr>, strong: bool },
    /// Nexttime: `nexttime seq` / `s_nexttime seq`
    Nexttime { expr: Box<SvaSeqExpr>, strong: bool },
    /// Implication as property: `seq |-> prop`
    Implies {
        seq: Box<SvaSeqExpr>,
        prop: Box<SvaPropExpr>,
    },
    /// Non-overlapping implication as property: `seq |=> prop`
    NextImplies {
        seq: Box<SvaSeqExpr>,
        prop: Box<SvaPropExpr>,
    },
    /// Iff: `iff (cond) prop`
    Iff { cond: Expr, prop: Box<SvaPropExpr> },
    /// Disable iff: `disable iff (cond) prop`
    DisableIff { cond: Expr, prop: Box<SvaPropExpr> },
    /// Property name reference: `property_name`
    Name(String),
    /// Raw SVA text (teks persis antara `(` dan `)`) — untuk bentuk
    /// event control `@(posedge clk) ...` yang tidak bisa di-parse
    /// secara struktural. Di-emit 1:1 ke SV.
    Raw(String),
}

/// F39: mode sinkronisasi fork/join (MIVON-HDL.md §6.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForkJoin {
    /// `join` — tunggu SEMUA branch selesai
    Join,
    /// `join_any` — lanjut saat branch PERTAMA selesai
    JoinAny,
    /// `join_none` — lanjut segera, branch berjalan di background
    JoinNone,
}

/// F76: varian net Verilog (LRM 1800 §6.5) — resolution multi-driver.
/// `triand`/`trior` = alias `wand`/`wor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetKind {
    Wire,
    Wand,
    Wor,
    Tri,
    Tri0,
    Tri1,
    Supply0,
    Supply1,
}

impl NetKind {
    /// Nama SV untuk emisi (`wand`, `wor`, ...).
    pub fn as_str(&self) -> &'static str {
        match self {
            NetKind::Wire => "wire",
            NetKind::Wand => "wand",
            NetKind::Wor => "wor",
            NetKind::Tri => "tri",
            NetKind::Tri0 => "tri0",
            NetKind::Tri1 => "tri1",
            NetKind::Supply0 => "supply0",
            NetKind::Supply1 => "supply1",
        }
    }
}

/// Field struct/union: `valid : bit, addr : Addr`. Posisi (line, col) untuk
/// E2007 duplikat field (F11).
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub names: Vec<String>,
    pub ty: MvType,
    pub line: usize,
    pub col: usize,
}

/// Member enum: `RED = 0`. Posisi (line, col) untuk E2007 duplikat member (F11).
#[derive(Debug, Clone, PartialEq)]
pub struct EnumMember {
    pub name: String,
    pub value: Option<Expr>,
    pub line: usize,
    pub col: usize,
}

/// Typedef level file/package. Posisi (line, col) nama untuk E2007/E2005 (F11).
#[derive(Debug, Clone, PartialEq)]
pub enum Typedef {
    /// `type Addr = logic[15:0]`
    Alias {
        name: String,
        ty: MvType,
        line: usize,
        col: usize,
    },
    /// `packed struct Packet { ... }`
    Struct {
        name: String,
        packed: bool,
        fields: Vec<Field>,
        line: usize,
        col: usize,
    },
    /// `packed union Word { ... }`
    Union {
        name: String,
        packed: bool,
        fields: Vec<Field>,
        line: usize,
        col: usize,
    },
    /// `enum State { IDLE, RUN }` / `enum(3) Color { ... }`
    Enum {
        name: String,
        width: Option<Expr>,
        members: Vec<EnumMember>,
        line: usize,
        col: usize,
    },
}

/// Port module: `in clk, rst_n : bit`. Posisi (line, col) untuk E2007 (F11).
#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    pub dir: Dir,
    pub names: Vec<String>,
    pub ty: MvType,
    pub line: usize,
    pub col: usize,
}

/// Parameter module: `WIDTH : int = 8` / `T : type = logic[8]`. Posisi untuk
/// E2007 duplikat parameter (F11).
///
/// Parameter module (F31/F32):
/// - nilai: `WIDTH : int = 8` → `ty = Some(Int)`, `default = Some(8)`
/// - type:  `T : type = logic[7:0]` / `type T = logic[7:0]` →
///   `ty = Some(Named("type"))` (marker), `type_default = Some(logic[7:0])`
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Option<MvType>,
    pub default: Option<Expr>,
    /// F32: default TIPE utk type parameter (`type T = logic[7:0]`).
    /// Terisi hanya saat `ty` adalah marker `Named("type")`.
    pub type_default: Option<MvType>,
    pub line: usize,
    pub col: usize,
}

/// Spesifikasi `seq(clk, rst_n)`. Posisi (line, col) untuk E2001 clock/reset
/// tak dikenal (F11).
#[derive(Debug, Clone, PartialEq)]
pub struct SeqSpec {
    pub clk: String,
    pub neg_edge: bool,
    /// (nama reset, active_low, sync)
    pub reset: Option<(String, bool, bool)>,
    pub line: usize,
    pub col: usize,
}

/// Koneksi port instansiasi.
#[derive(Debug, Clone, PartialEq)]
pub enum Conn {
    /// `.port(expr)` atau `.port` (auto-connect)
    Named { port: String, expr: Option<Expr> },
    /// Positional `(a, b)`
    Positional(Expr),
}

/// Function `.mv`: `func clog2(x : int) -> int { ... }`. Posisi (line, col)
/// nama untuk E2007 duplikat function (F11).
#[derive(Debug, Clone, PartialEq)]
pub struct MFunc {
    pub name: String,
    /// (nama, tipe, arah opsional, default arg opsional `b : int = 4`)
    pub args: Vec<(String, MvType, Option<Dir>, Option<Expr>)>,
    pub ret: Option<MvType>,
    pub body: Vec<Stmt>,
    pub line: usize,
    pub col: usize,
}

/// Task `.mv`: `task send(data : logic[7:0], out ok : bit) { ... }`. Posisi
/// (line, col) nama untuk E2007 duplikat task (F11).
#[derive(Debug, Clone, PartialEq)]
pub struct MTask {
    pub name: String,
    /// (nama, tipe, arah opsional, default arg opsional)
    pub args: Vec<(String, MvType, Option<Dir>, Option<Expr>)>,
    pub body: Vec<Stmt>,
    pub line: usize,
    pub col: usize,
}

/// Item dalam blok `constraint c { ... }` (F12 — hapus batasan subset F7):
/// ekspresi relasional/equality (termasuk `inside`/`dist`), `if/else`, dan
/// `solve x before y`.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintItem {
    /// Ekspresi relasional/equality/inside/dist — `seed > 10`, `x inside {...}`.
    Expr(Expr),
    /// `if (cond) { items } else { items }` — hanya cabang yang terpenuhi
    /// yang diterapkan (di-emit 1:1, dievaluasi kondisional oleh solver SV).
    If {
        cond: Expr,
        then: Vec<ConstraintItem>,
        els: Vec<ConstraintItem>,
    },
    /// `solve var before a, b` — urutan solusi (emisi 1:1). Posisi (line,
    /// col) `solve` untuk E2001 var tak dikenal (F11/F12).
    Solve {
        var: String,
        before: Vec<String>,
        line: usize,
        col: usize,
    },
}

/// Randomisasi modifier untuk field class (IEEE 1800 §18.1).
/// `rand` — nilai acak bebas; `randc` — nilai acak siklus (setiap nilai
/// digunakan sekali sebelum diulang).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RandModifier {
    /// Tidak ada modifier randomisasi.
    #[default]
    None,
    /// `rand` — random field.
    Rand,
    /// `randc` — random cyclic field.
    RandC,
}

/// Class `.mv` (MIVON-HDL.md §8): `class my_test extends uvm_test { ... }`.
/// Posisi (line, col) nama untuk E2007 duplikat class (F11).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MClass {
    pub name: String,
    /// `extends Base` (opsional)
    pub extends: Option<String>,
    /// (nama, tipe, rand_modifier) — `field count : uint` / `rand field seed : uint` / `randc field seed : uint`
    pub fields: Vec<(String, MvType, RandModifier)>,
    /// (nama, item constraint) — `constraint c { seed > 10, seed < 200 }`
    pub constraints: Vec<(String, Vec<ConstraintItem>)>,
    pub funcs: Vec<MFunc>,
    pub tasks: Vec<MTask>,
    pub line: usize,
    pub col: usize,
}

/// F81: satu bin `bins a = {0, [1:3]}` — nilai/rentang dipakai ulang
/// dari `InsideItem` (F70) karena bentuknya identik.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverBin {
    pub name: String,
    pub items: Vec<InsideItem>,
    pub line: usize,
    pub col: usize,
}

/// F81: `coverpoint x { bins ... }` (label eksplisit opsional).
#[derive(Debug, Clone, PartialEq)]
pub struct Coverpoint {
    /// None = auto-label dari ident expr (`x` → `x`); diteruskan eksplisit
    /// bila expr kompleks.
    pub label: Option<String>,
    pub expr: Expr,
    pub bins: Vec<CoverBin>,
}

/// F81: `covergroup cg [@(posedge clk)] { coverpoint ... }` (LRM §19).
#[derive(Debug, Clone, PartialEq)]
pub struct Covergroup {
    pub name: String,
    /// (posedge?, signal) — None = tanpa event (sample() eksplisit).
    pub event: Option<(bool, String)>,
    pub points: Vec<Coverpoint>,
    pub line: usize,
    pub col: usize,
}

/// F82: satu item timing-check `specify` (LRM §30): `specparam TSU = 1`,
/// `setup(d, posedge clk, TSU)`, `hold(posedge clk, d, 0)`.
#[derive(Debug, Clone, PartialEq)]
pub enum SpecifyItem {
    Specparam {
        name: String,
        value: Expr,
        line: usize,
        col: usize,
    },
    /// `setup(data, posedge|negedge ref, limit)` — arg order SV `$setup`.
    Setup {
        data: Expr,
        posedge: bool,
        clock: String,
        limit: Expr,
        line: usize,
        col: usize,
    },
    /// `hold(posedge|negedge ref, data, limit)` — arg order SV `$hold`.
    Hold {
        posedge: bool,
        clock: String,
        data: Expr,
        limit: Expr,
        line: usize,
        col: usize,
    },
}

/// F82: `specify { specparam/setup/hold }` (LRM §30) — timing checks yang
/// dieksekusi engine (`check_timing_constraints`).
#[derive(Debug, Clone, PartialEq)]
pub struct Specify {
    pub items: Vec<SpecifyItem>,
    pub line: usize,
    pub col: usize,
}

/// Item dalam module (badan `module { }`).
#[derive(Debug, Clone, PartialEq)]
pub enum MItem {
    Port(Port),
    /// `typedef` lokal module — `type X = ...` / `packed struct S {...}` /
    /// `enum E {...}` di dalam badan module (tipe scope-lokal, SV valid).
    Typedef(Typedef),
    /// `sig x : logic[7:0]` — posisi (line, col) untuk E2007/E2005 (F11).
    Sig {
        names: Vec<String>,
        ty: MvType,
        init: Option<Expr>,
        line: usize,
        col: usize,
    },
    /// `reg x : logic[7:0] = '0` — posisi (line, col) untuk E2007/E2005 (F11).
    Reg {
        names: Vec<String>,
        ty: MvType,
        init: Option<Expr>,
        line: usize,
        col: usize,
    },
    /// F75: `wire w : logic[7:0]` — net Verilog (LRM 1800 §6.5/§10.2).
    /// Di-emit `wire ...;`, bukan `logic`. Init opsional di-emit inline
    /// (`wire [7:0] w = expr;` — net decl assignment, sah §10.2).
    /// F76: `net` = varian resolution (`wand`/`wor`/`tri`/...) — LRM §6.5.
    Wire {
        net: NetKind,
        names: Vec<String>,
        ty: MvType,
        init: Option<Expr>,
        line: usize,
        col: usize,
    },
    /// F75: `assign y = expr` — continuous assignment level module
    /// (LRM 1800 §10.2). Di-emit `assign y = expr;`.
    Assign {
        lhs: Expr,
        rhs: Expr,
        line: usize,
        col: usize,
    },
    /// `const NAME = expr` — posisi (line, col) untuk E2007 (F11).
    Const {
        name: String,
        ty: Option<MvType>,
        value: Expr,
        line: usize,
        col: usize,
    },
    /// `use pkg::*` / `use pkg::item`
    Use {
        pkg: String,
        item: String,
    },
    /// `` `timescale <unit> <precision> `` — preprocessor directive
    /// (SV LRM §3.10). Contoh: `timescale 1ns/1ps`.
    Timescale {
        unit: String,
        precision: String,
        line: usize,
        col: usize,
    },
    /// `` `define NAME value ``, `` `ifdef NAME ``, `` `include "file" ``, etc.
    /// Preprocessor directive dipertahankan sebagai teks mentah dan di-emit
    /// verbatim ke SV output (tanpa evaluasi macro). Dukung: `define, `ifdef,
    /// `ifndef, `else, `elsif, `endif, `include, `undef, dan lain-lain.
    Preprocessor(String),
    /// `seq(clk, rst_n) { ... }` → always_ff
    Seq(SeqSpec, Stmt),
    /// `comb { ... }` → always_comb
    Comb(Stmt),
    /// `always { ... }` — `event` opsional untuk bentuk `always @(posedge clk) {...}` (IEEE 1800 §9.2).
    /// Bila `event` None, bentuk `always { @(posedge clk) ... }` (event di dalam body).
    Always {
        event: Option<String>,
        body: Stmt,
    },
    /// `latch { ... }` → always_latch
    Latch(Stmt),
    /// `initial { ... }`
    Initial(Stmt),
    /// `final { ... }`
    Final(Stmt),
    /// `inst mod_name inst_name (...)` / `inst mod_name inst_name[8] (...)`
    /// Posisi (line, col) nama module utk E2001/E2005 saat validasi koneksi
    /// port (F29).
    Inst {
        module: String,
        name: String,
        dims: Option<Expr>,
        params: Vec<(String, Expr)>,
        conns: Vec<Conn>,
        line: usize,
        col: usize,
    },
    /// F78: `bind target mod_name inst_name (...)` — ikat instance checker ke
    /// scope target hierarkis (LRM 1800 §23.11, 1:1 ke SV `bind`). `target`
    /// path dotted (`dut`, `top.u_mem`). Posisi (line, col) nama module.
    Bind {
        target: String,
        module: String,
        name: String,
        dims: Option<Expr>,
        params: Vec<(String, Expr)>,
        conns: Vec<Conn>,
        line: usize,
        col: usize,
    },
    /// F81: `covergroup cg [@(posedge clk)] { ... }` — functional coverage.
    Covergroup(Covergroup),
    /// F82: `specify { specparam/setup/hold }` — timing checks (LRM §30).
    Specify(Specify),
    /// `for i in 1..N { ... }` (generate) — optional `step` : `for i in 0..8 step 2`
    GenFor {
        var: String,
        from: Expr,
        to: Expr,
        step: Option<Expr>,
        body: Vec<MItem>,
    },
    /// `if (cond) { ... } else { ... }` (generate)
    GenIf {
        cond: Expr,
        then: Vec<MItem>,
        els: Vec<MItem>,
        line: usize,
        col: usize,
    },
    /// F79: `case (expr) { v: {...} default: {...} }` (generate, LRM 1800
    /// §27.5). `kind` = "case"/"casez"/"casex".
    GenCase {
        expr: Expr,
        items: Vec<(Vec<Expr>, Vec<MItem>)>,
        default: Vec<MItem>,
        kind: String,
        line: usize,
        col: usize,
    },
    Func(MFunc),
    Task(MTask),
    /// `assert property ( … )` di LEVEL MODULE — concurrent assertion.
    ///
    /// LRM 1800 §14: `assert property` bersifat CONCURRENT, ia module item
    /// (atau *concurrent assertion item*), BUKAN statement prosedural.
    /// Menuliskannya di dalam `initial`/`always` menghasilkan SV yang
    /// ditolak tool ("Procedural concurrent assertion … inside always",
    /// IEEE 1800-2017 §16.14.6). Body disimpan raw karena berisi operator
    /// SVA yang bukan token `.mv`.
    AssertProperty(String),
    /// `assume property ( … )` di LEVEL MODULE — asumsi concurrent
    /// (module item, LRM 1800 §14). Mirror `AssertProperty`.
    AssumeProperty(String),
    /// `cover property ( … )` di LEVEL MODULE — cover concurrent
    /// (module item, LRM 1800 §14). Mirror `AssertProperty`.
    CoverProperty(String),

    /// `clocking name @(event) ... endclocking` — clocking block (SV LRM §14).
    /// Di-emit `clocking cb @(posedge clk); ... endclocking` ke .sv. Saat ini
    /// hanya transpile, belum ada dukungan simulator bawaan.
    ClockingBlock {
        name: String,
        event: String,
        items: Vec<ClockingItem>,
        line: usize,
        col: usize,
    },

    // ── SVA Structured Assertions (F85) ────────────────────────────────
    /// `assert property (prop) [action] [else action]` — structured concurrent assertion
    AssertPropertyStruct {
        prop: Box<SvaPropExpr>,
        pass: Option<Box<Stmt>>,
        fail: Option<Box<Stmt>>,
        line: usize,
        col: usize,
    },
    /// `assume property (prop) [action] [else action]` — structured concurrent assumption
    AssumePropertyStruct {
        prop: Box<SvaPropExpr>,
        pass: Option<Box<Stmt>>,
        fail: Option<Box<Stmt>>,
        line: usize,
        col: usize,
    },
    /// `cover property (prop) [action]` — structured concurrent cover
    CoverPropertyStruct {
        prop: Box<SvaPropExpr>,
        pass: Option<Box<Stmt>>,
        line: usize,
        col: usize,
    },

    // ── SVA Sequence/Property declarations (F85) ────────────────────────
    /// `sequence name (args) = expr;` — sequence declaration
    SequenceDecl {
        name: String,
        args: Vec<Param>,
        expr: Box<SvaSeqExpr>,
        line: usize,
        col: usize,
    },
    /// `property name (args) = expr;` — property declaration
    PropertyDecl {
        name: String,
        args: Vec<Param>,
        expr: Box<SvaPropExpr>,
        line: usize,
        col: usize,
    },
    /// `defparam path = value;` — parameter override di luar instansi module
    /// (IEEE 1800 §13.4). `path` adalah referensi hierarkis ke parameter
    /// (mis. `top.u_dut.WIDTH`), `value` adalah ekspresi konstanta.
    Defparam {
        path: String,
        value: Expr,
        line: usize,
        col: usize,
    },
    /// `virtual interface vif_name : iface_type [modport];` — virtual
    /// interface (IEEE 1800 §25.5). Menghubungkan variabel virtual interface
    /// ke instance interface aktual melalui modport.
    VirtualInterface {
        iface_type: String,
        modport: Option<String>,
        vif_name: String,
        line: usize,
        col: usize,
    },
}

/// Item dalam clocking block: `input sig #delay`, `output sig #delay`,
/// `inout sig #delay`, atau `default clocking = cb` / `default disable iff`.
#[derive(Debug, Clone, PartialEq)]
pub struct ClockingItem {
    pub kind: ClockingItemKind,
    pub name: String,
    pub delay: Option<String>, // "#1step", "#0", "#1ns", dll.
    pub line: usize,
    pub col: usize,
}

/// Jenis item clocking block.
#[derive(Debug, Clone, PartialEq)]
pub enum ClockingItemKind {
    Input,
    Output,
    Inout,
    DefaultClocking,   // `default clocking = cb`
    DefaultDisableIff, // `default disable iff expr`
}

/// Clocking block di level file (standalone, bukan di dalam module).
#[derive(Debug, Clone, PartialEq)]
pub struct FileClockingBlock {
    pub name: String,
    pub event: String,
    pub items: Vec<ClockingItem>,
    pub line: usize,
    pub col: usize,
}

/// Module `.mv`. Posisi (line, col) nama untuk E2007 duplikat (F11).
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub name: String,
    pub params: Vec<Param>,
    pub items: Vec<MItem>,
    pub line: usize,
    pub col: usize,
}

/// Modport interface: `modport slave { in a, b; out c }` (MIVON-HDL.md §6.10).
/// `dirs` = urutan deklarasi arah + daftar nama signal. Posisi (line, col)
/// nama untuk E2007 duplikat modport (F26).
#[derive(Debug, Clone, PartialEq)]
pub struct Modport {
    pub name: String,
    pub dirs: Vec<(Dir, Vec<String>)>,
    pub line: usize,
    pub col: usize,
}

/// Interface `.mv`: `interface axi_lite #(WIDTH = 8) { ... }` (MIVON-HDL.md §6.10).
/// Body berisi port (`in clk : bit` — di-emit sebagai deklarasi signal
/// interface), `sig x : T`, dan `modport`. Posisi (line, col) nama untuk
/// E2007 duplikat interface (F26).
#[derive(Debug, Clone, PartialEq)]
pub struct Interface {
    pub name: String,
    /// Parameter interface (mirip module parameter): `WIDTH : int = 8`
    /// atau `T : type = logic[8]`.
    pub params: Vec<Param>,
    /// Port interface — di-emit sebagai deklarasi signal (arah dipakai
    /// hanya oleh modport yang merujuk ke nama tsb).
    pub ports: Vec<Port>,
    /// `sig a, b : T` — (nama, tipe, line, col)
    pub sigs: Vec<(Vec<String>, MvType, usize, usize)>,
    pub modports: Vec<Modport>,
    pub line: usize,
    pub col: usize,
}

/// Package `.mv`: `package counter_pkg { ... }`. Posisi (line, col) nama untuk
/// E2007 duplikat package (F11).
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub name: String,
    pub typedefs: Vec<Typedef>,
    /// (nama, tipe opsional, nilai)
    pub consts: Vec<(String, Option<MvType>, Expr)>,
    /// `use pkg::*` / `use pkg::item` di dalam package — impor dari package lain.
    pub uses: Vec<(String, String)>,
    /// Fungsi level package — di-emit ke `.svh` di dalam `package ... endpackage`.
    pub funcs: Vec<MFunc>,
    /// Task level package — di-emit ke `.svh` di dalam `package ... endpackage`.
    pub tasks: Vec<MTask>,
    pub line: usize,
    pub col: usize,
}

/// Satu file `.mv` (hasil parse).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MvFile {
    /// Typedef level file (keluar di `$unit` .svh)
    pub typedefs: Vec<Typedef>,
    pub packages: Vec<Package>,
    /// `interface name { ... }` (MIVON-HDL.md §6.10) — definisi bersama,
    /// di-emit ke `.svh`.
    pub interfaces: Vec<Interface>,
    pub modules: Vec<Module>,
    /// `program name { ... }` — testbench program (MIVON-HDL.md §7.3).
    /// Body memakai struktur module (port + item) — emisi `program ... endprogram`.
    pub programs: Vec<Module>,
    /// `class name [extends base] { ... }` (MIVON-HDL.md §8) — emisi class SV.
    pub classes: Vec<MClass>,
    pub funcs: Vec<MFunc>,
    pub tasks: Vec<MTask>,
    /// Clocking block di level file (SV LRM §14).
    pub clockings: Vec<FileClockingBlock>,
    /// `` `timescale <unit> <precision> `` — preprocessor directive
    /// (SV LRM §3.10). Contoh: `timescale 1ns/1ps`.
    pub timescale: Option<Timescale>,
    /// Preprocessor direktif lain (`define, `ifdef, `include, `undef, dll.)
    /// yang dipertahankan sebagai teks mentah dan di-emit verbatim ke SV.
    pub preprocessors: Vec<(String, usize, usize)>,
}

/// `` `timescale <unit> <precision> `` — preprocessor directive (SV LRM §3.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timescale {
    pub unit: String,
    pub precision: String,
    pub line: usize,
    pub col: usize,
}
