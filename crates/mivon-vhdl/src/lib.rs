//! LANG-01: VHDL front-end — Stage 3+: Parser implementation.
//!
//! This module provides a VHDL parser that can parse entity, architecture,
//! package, and other VHDL constructs into an AST.

pub mod parser;
pub mod vhdl_extract;
pub mod vhdl_tests;
pub use parser::*;


/// Satu sinyal port VHDL (stage 2: ekstraksi kasar dari klausa `port`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlPort {
    pub name: String,
    /// Mode: `in`/`out`/`inout`/`buffer`/`linkage` (teks asli, lower-cased).
    pub mode: String,
    /// Nama tipe (mis. `bit`, `std_logic_vector`).
    pub type_name: String,
}

/// Satu generic VHDL (stage 3: ekstraksi kasar dari klausa `generic`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlGeneric {
    pub name: String,
    /// Nama tipe (mis. `integer`, `positive`, `std_logic_vector`).
    pub type_name: String,
}

/// Satu entitas VHDL yang dikenali.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlEntity {
    pub name: String,
    /// 1-based baris tempat kata kunci `entity` muncul.
    pub line: usize,
    /// Daftar generic (stage 3; kosong bila entitas tak punya klausa `generic`).
    pub generics: Vec<VhdlGeneric>,
    /// Daftar port (stage 2; kosong bila entitas tak punya klausa `port`).
    pub ports: Vec<VhdlPort>,
}

/// Satu sinyal VHDL (stage 4: ekstraksi kasar dari body arsitektur).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlSignal {
    pub name: String,
    /// Nama tipe (mis. `bit`, `std_logic_vector`). Tipe dengan kurung
    /// (mis. `std_logic_vector(7 downto 0)`) diambil partial (sampai spasi
    /// pertama) — sama seperti perlakuan port stage 2.
    pub type_name: String,
}

/// Satu komponen VHDL (stage 5: ekstraksi kasar dari `component ... end
/// component`). Port di dalamnya diekstrak dengan `extract_ports` (sama
/// seperti port entitas).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlComponent {
    pub name: String,
    /// 1-based baris tempat kata kunci `component` muncul.
    pub line: usize,
    /// Port komponen (kosong bila tak ada klausa `port`).
    pub ports: Vec<VhdlPort>,
}

/// Satu process VHDL (stage 6: ekstraksi kasar dari `label : process (...)`
/// ... `end process`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlProcess {
    /// Label process (mis. `foo` dalam `foo : process`), atau `None` bila
    /// tak berlabel.
    pub label: Option<String>,
    /// Daftar sinyal dalam sensitivity list. Kosong bila `process` tanpa
    /// `(` ... `)` atau memakai `process (all)` (token `all` tak dimasukkan).
    pub sensitivity: Vec<String>,
    /// 1-based baris tempat kata kunci `process` muncul.
    pub line: usize,
}

/// Jenis deklarasi package VHDL (stage 8).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum VhdlPackageKind {
    /// `package <nama> is ... end package;`
    Decl,
    /// `package body <nama> is ... end package body;`
    Body,
}

/// Satu deklarasi package VHDL (stage 8: ekstraksi kasar nama + jenis).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlPackage {
    pub name: String,
    pub kind: VhdlPackageKind,
    /// 1-based baris tempat kata kunci `package` muncul.
    pub line: usize,
}

/// Satu deklarasi `configuration` VHDL (stage 13: ekstraksi kasar nama +
/// entitas). Bentuk: `configuration <nama> of <entity> is ... end
/// configuration [nama];`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlConfiguration {
    pub name: String,
    /// Nama entitas yang dikonfigurasi (word setelah `of`).
    pub entity: String,
    /// 1-based baris tempat kata kunci `configuration` muncul.
    pub line: usize,
}

/// Jenis subprogram VHDL (stage 9).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum VhdlSubprogramKind {
    /// `function`.
    Function,
    /// `procedure`.
    Procedure,
}

/// Satu deklarasi subprogram VHDL (stage 9: ekstraksi kasar nama + jenis).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlSubprogram {
    pub name: String,
    pub kind: VhdlSubprogramKind,
    /// 1-based baris tempat kata kunci `function`/`procedure` muncul.
    pub line: usize,
}

/// Jenis deklarasi tipe VHDL (stage 10).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum VhdlTypeKind {
    /// `type <nama> is (...);` (enumerasi).
    Enum,
    /// `type <nama> is record ... end record;`
    Record,
    /// `subtype <nama> is ...;`
    Subtype,
    /// `type <nama> is array (...) of ...;` / `access` / `file` / skalar dll.
    Other,
}

/// Satu deklarasi tipe VHDL (stage 10: ekstraksi kasar nama + jenis).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlTypeDecl {
    pub name: String,
    pub kind: VhdlTypeKind,
    /// 1-based baris tempat kata kunci `type`/`subtype` muncul.
    pub line: usize,
}

/// Satu deklarasi `constant` VHDL (stage 11: ekstraksi kasar nama + tipe +
/// nilai). Tipe = word pertama setelah `:`, nilai = word pertama setelah
/// `:=` (literal seperti `'0'` atau `"teks"` diambil isinya secara kasar).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlConstant {
    pub name: String,
    pub type_name: String,
    pub value: String,
    /// 1-based baris tempat kata kunci `constant` muncul.
    pub line: usize,
}

/// Satu deklarasi `alias` VHDL (stage 12: ekstraksi kasar nama + tipe +
/// target). Bentuk: `alias <nama> : <tipe> is <target>;`. Tipe = word pertama
/// setelah `:`, target = word pertama setelah `is`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlAlias {
    pub name: String,
    pub type_name: String,
    pub target: String,
    /// 1-based baris tempat kata kunci `alias` muncul.
    pub line: usize,
}

/// Satu deklarasi `variable` VHDL (stage 14: ekstraksi kasar nama + tipe +
/// nilai opsional). Bentuk: `variable <nama> : <tipe> [:= <nilai>];`.
/// Tipe = word pertama setelah `:`, nilai = word pertama setelah `:=`
/// bila ada.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlVariable {
    pub name: String,
    pub type_name: String,
    /// Nilai awal opsional (word setelah `:=`), kosong bila tidak ada.
    pub value: String,
    /// 1-based baris tempat kata kunci `variable` muncul.
    pub line: usize,
}

/// Satu deklarasi `file` VHDL (stage 15: ekstraksi kasar nama + tipe file +
/// path opsional). Bentuk: `file <nama> : <tipe_file> [is <path>];`.
/// Tipe = word pertama setelah `:`, path = word pertama setelah `is`
/// bila ada.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlFile {
    pub name: String,
    /// Tipe file (mis. `text`, `integer`, tipe akses berkas).
    pub type_name: String,
    /// Path berkas opsional (word setelah `is`), kosong bila tidak ada.
    pub path: String,
    /// 1-based baris tempat kata kunci `file` muncul.
    pub line: usize,
}

/// Satu deklarasi `attribute` VHDL (stage 16: ekstraksi kasar nama + tipe).
/// Bentuk: `attribute <nama> : <tipe> [of <objek> is <nilai>];`. Nama =
/// word pertama setelah `attribute`, tipe = word pertama setelah `:`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlAttribute {
    pub name: String,
    pub type_name: String,
    /// 1-based baris tempat kata kunci `attribute` muncul.
    pub line: usize,
}

/// Satu deklarasi `group template` VHDL (stage 17: ekstraksi kasar nama +
/// tipe grup). Bentuk: `group <nama> : <tipe_grup> is (daftar);`. Nama =
/// word pertama setelah `group`, tipe = word pertama setelah `:`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlGroup {
    pub name: String,
    /// Tipe grup (mis. `clock`, `signal`).
    pub type_name: String,
    /// 1-based baris tempat kata kunci `group` muncul.
    pub line: usize,
}

/// Satu instansi komponen VHDL (stage 18: ekstraksi kasar label + nama
/// komponen). Bentuk: `<label> : <nama_komponen> port map (...);`. Label =
/// word pertama, nama komponen = word pertama setelah `:`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlComponentInst {
    pub label: String,
    pub name: String,
    /// 1-based baris tempat kata kunci komponen instansi muncul.
    pub line: usize,
}

/// Satu blok VHDL (stage 19: ekstraksi kasar label). Bentuk:
/// `<label> : block (...) is ... begin ... end block [label];`. Label =
/// word pertama sebelum `: block`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlBlock {
    pub label: String,
    /// 1-based baris tempat kata kunci `block` muncul.
    pub line: usize,
}

/// Satu pernyataan `assert` VHDL (stage 20: ekstraksi kasar baris).
/// Bentuk: `assert <kondisi> [report <pesan>] [severity <level>];`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlAssert {
    /// 1-based baris tempat kata kunci `assert` muncul.
    pub line: usize,
}

/// Satu pernyataan `report` VHDL (stage 21: ekstraksi kasar baris).
/// Bentuk: `report <pesan> severity <level>;`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlReport {
    /// 1-based baris tempat kata kunci `report` muncul.
    pub line: usize,
}

/// Satu pernyataan `wait` VHDL (stage 22: ekstraksi kasar baris).
/// Bentuk: `wait;` / `wait on <sinyal>;` / `wait until <kondisi>;`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlWait {
    /// 1-based baris tempat kata kunci `wait` muncul.
    pub line: usize,
}

/// Satu penetapan sinyal konkuren VHDL (stage 23: ekstraksi kasar baris).
/// Bentuk: `<sinyal> <= <ekspresi>;`. Hanya baris dicatat.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlConcurrentAssign {
    /// 1-based baris tempat operator `<=` muncul.
    pub line: usize,
}

/// Satu generate statement VHDL (stage 24: ekstraksi kasar label + baris).
/// Bentuk: `[<label> :] generate ... end generate [label];`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlGenerate {
    /// Label generate (opsional), atau None bila tak berlabel.
    pub label: Option<String>,
    /// 1-based baris tempat kata kunci `generate` muncul.
    pub line: usize,
}

/// Satu pernyataan `null` VHDL (stage 25: ekstraksi kasar baris).
/// Bentuk: `null;`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlNullStmt {
    /// 1-based baris tempat kata kunci `null` muncul.
    pub line: usize,
}

/// Satu pernyataan `if` VHDL (stage 26: ekstraksi kasar baris).
/// Bentuk: `if <kondisi> then ... end if;`. Hanya baris dicatat.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlIfStmt {
    /// 1-based baris tempat kata kunci `if` muncul.
    pub line: usize,
}

/// Satu pernyataan `case` VHDL (stage 27: ekstraksi kasar baris).
/// Bentuk: `case <ekspresi> is ... end case;`. Hanya baris dicatat.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlCaseStmt {
    /// 1-based baris tempat kata kunci `case` muncul.
    pub line: usize,
}

/// Satu pernyataan `loop` VHDL (stage 28: ekstraksi kasar baris).
/// Bentuk: `[<label> :] loop ... end loop [label];`. Hanya baris dicatat.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlLoopStmt {
    /// 1-based baris tempat kata kunci `loop` muncul.
    pub line: usize,
}

/// Satu pernyataan `exit`/`next` VHDL (stage 29: ekstraksi kasar baris).
/// Bentuk: `exit [label] [when condition];` atau `next [label] [when condition];`.
/// Hanya baris dicatat; label dan kondisi tidak di-parse dalam stub ini.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlExitStmt {
    /// 1-based baris tempat kata kunci `exit` atau `next` muncul.
    pub line: usize,
}

/// Satu pernyataan `return` VHDL (stage 30: ekstraksi kasar baris).
/// Bentuk: `return [ekspresi];`. Hanya baris dicatat.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlReturnStmt {
    /// 1-based baris tempat kata kunci `return` muncul.
    pub line: usize,
}

/// Satu penetapan variabel VHDL (stage 31: ekstraksi kasar baris).
/// Bentuk: `<nama> := <ekspresi];`. Hanya baris dicatat.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlVariableAssign {
    /// 1-based baris tempat operator `:=` muncul.
    pub line: usize,
}

/// Satu arsitektur VHDL yang dikenali.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VhdlArchitecture {
    pub name: String,
    pub entity: String,
    /// 1-based baris tempat kata kunci `architecture` muncul.
    pub line: usize,
    /// Daftar sinyal (stage 4; kosong bila arsitektur tak punya deklarasi
    /// `signal`).
    pub signals: Vec<VhdlSignal>,
    /// Daftar komponen (stage 5; kosong bila arsitektur tak punya deklarasi
    /// `component`).
    pub components: Vec<VhdlComponent>,
    /// Daftar process (stage 6; kosong bila arsitektur tak punya `process`).
    pub processes: Vec<VhdlProcess>,
}

/// Hasil scan VHDL.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct VhdlScan {
    pub entities: Vec<VhdlEntity>,
    pub architectures: Vec<VhdlArchitecture>,
    /// Klausa `library <nama>;` tingkat file (stage 7).
    pub libraries: Vec<String>,
    /// Klausa `use <path>;` tingkat file (stage 7).
    pub uses: Vec<String>,
    /// Deklarasi `package` / `package body` (stage 8).
    pub packages: Vec<VhdlPackage>,
    /// Deklarasi subprogram `function`/`procedure` (stage 9, kasar: nama).
    pub subprograms: Vec<VhdlSubprogram>,
    /// Deklarasi `type`/`subtype` (stage 10, kasar: nama + jenis).
    pub type_decls: Vec<VhdlTypeDecl>,
    /// Deklarasi `constant` (stage 11, kasar: nama + tipe + nilai).
    pub constants: Vec<VhdlConstant>,
    /// Deklarasi `alias` (stage 12, kasar: nama + tipe + target).
    pub aliases: Vec<VhdlAlias>,
    /// Deklarasi `configuration` (stage 13, kasar: nama + entitas).
    pub configurations: Vec<VhdlConfiguration>,
    /// Deklarasi `variable` (stage 14, kasar: nama + tipe + nilai opsional).
    pub variables: Vec<VhdlVariable>,
    /// Deklarasi `file` (stage 15, kasar: nama + tipe file + path opsional).
    pub files: Vec<VhdlFile>,
    /// Deklarasi `attribute` (stage 16, kasar: nama + tipe).
    pub attributes: Vec<VhdlAttribute>,
    /// Deklarasi `group template` (stage 17, kasar: nama + tipe grup).
    pub groups: Vec<VhdlGroup>,
    /// Instanisasi komponen (stage 18, kasar: label + nama komponen).
    pub component_insts: Vec<VhdlComponentInst>,
    /// Blok (stage 19, kasar: label).
    pub blocks: Vec<VhdlBlock>,
    /// Pernyataan `assert` (stage 20, kasar: baris).
    pub asserts: Vec<VhdlAssert>,
    /// Pernyataan `report` (stage 21, kasar: baris).
    pub reports: Vec<VhdlReport>,
    /// Pernyataan `wait` (stage 22, kasar: baris).
    pub waits: Vec<VhdlWait>,
    /// Penetapan sinyal konkuren (stage 23, kasar: baris).
    pub concurrent_assigns: Vec<VhdlConcurrentAssign>,
    /// Generate statement (stage 24, kasar: label + baris).
    pub generates: Vec<VhdlGenerate>,
    /// Pernyataan `null` (stage 25, kasar: baris).
    pub null_stmts: Vec<VhdlNullStmt>,
    /// Pernyataan `if` (stage 26, kasar: baris).
    pub if_stmts: Vec<VhdlIfStmt>,
    /// Pernyataan `case` (stage 27, kasar: baris).
    pub case_stmts: Vec<VhdlCaseStmt>,
    /// Pernyataan `loop` (stage 28, kasar: baris).
    pub loop_stmts: Vec<VhdlLoopStmt>,
    /// Pernyataan `exit`/`next` (stage 29, kasar: baris).
    pub exit_stmts: Vec<VhdlExitStmt>,
    /// Pernyataan `return` (stage 30, kasar: baris).
    pub return_stmts: Vec<VhdlReturnStmt>,
    /// Penetapan variabel (stage 31, kasar: baris).
    pub variable_assigns: Vec<VhdlVariableAssign>,
}

/// Kesalahan scan tingkat rendah (stage 1) dengan posisi baris dan kolom.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum VhdlScanError {
    /// Entitas/arsitektur tak ditutup oleh `end ... ;`.
    Unterminated {
        name: String,
        line: usize,
        column: usize,
    },
}

/// Token kasar hasil tokenisasi (komentar `--` sudah dibuang).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
enum Tok {
    Word(String),
    Punct(char),
}

/// Tokenisasi kasar: pecah menjadi word (alphanumerik + `_`) dan tanda
/// baca tunggal, sambil melacak nomor baris DAN offset karakter awal token.
/// Komentar `--` diabaikan.
fn tokenize(src: &str) -> Vec<(usize, usize, Tok)> {
    let ch: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;
    while i < ch.len() {
        let c = ch[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        // Komentar baris `--` (VHDL).
        if c == '-' && i + 1 < ch.len() && ch[i + 1] == '-' {
            while i < ch.len() && ch[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let start = i;
            while i < ch.len() && (ch[i].is_alphanumeric() || ch[i] == '_') {
                i += 1;
            }
            let word: String = ch[start..i].iter().collect();
            out.push((line, start, Tok::Word(word)));
        } else {
            out.push((line, i, Tok::Punct(c)));
            i += 1;
        }
    }
    out
}

/// Scan source VHDL dan kenali entitas + arsitektur.
///
/// Aturan (kasar, case-insensitive):
/// - `entity <nama> [is ...] end [entity] [<nama>] ;` → entitas `<nama>`,
///   beserta port dari klausa `port (...)` (stage 2).
/// - `architecture <nama> of <ent> ... end [architecture] [<nama>] ;`
///   → arsitektur `<nama>` dari entitas `<ent>`.
///
/// Blok yang tak ditutup `end` menghasilkan `VhdlScanError::Unterminated`.
pub fn scan(src: &str) -> Result<VhdlScan, VhdlScanError> {
    let toks = tokenize(src);
    let n = toks.len();
    let mut res = VhdlScan::default();
    let mut i = 0usize;
    while i < n {
        let (ln, _, t) = &toks[i];
        if let Tok::Word(w) = t {
            match w.to_ascii_lowercase().as_str() {
                "entity" => {
                    if i + 1 >= n {
                        return Err(VhdlScanError::Unterminated {
                            name: "entity".to_string(),
                            line: *ln,
                            column: toks[i].1,
                        });
                    }
                    if let Tok::Word(name) = &toks[i + 1].2 {
                        let entity_line = *ln;
                        let ename = name.clone();
                        // Offset `is` (i+2) dan `end` (k) untuk ekstrak body.
                        let is_off = toks.get(i + 2).map(|(_, o, _)| *o).unwrap_or(src.len());
                        // Lompat ke `end` terdekat.
                        let mut k = i + 2;
                        let mut found = false;
                        while k < n {
                            if let (_, _, Tok::Word(w2)) = &toks[k] {
                                if w2.eq_ignore_ascii_case("end") {
                                    found = true;
                                    break;
                                }
                            }
                            k += 1;
                        }
                        if !found {
                            return Err(VhdlScanError::Unterminated {
                                name: ename,
                                line: entity_line,
                                column: toks[i].1,
                            });
                        }
                        let end_off = toks[k].1;
                        let body = if end_off > is_off {
                            &src[is_off..end_off]
                        } else {
                            ""
                        };
                        let ports = vhdl_extract::extract_ports(body);
                        let generics = vhdl_extract::extract_generics(body);
                        res.entities.push(VhdlEntity {
                            name: ename,
                            line: entity_line,
                            generics,
                            ports,
                        });
                        // Lewati seluruh `end [entity] [name] ;` agar kata
                        // setelah `end` tidak dibaca sebagai deklarasi baru.
                        let mut advance = k + 1;
                        if advance < n {
                            if let (_, _, Tok::Word(w2)) = &toks[advance] {
                                if w2.eq_ignore_ascii_case("entity") {
                                    advance += 1;
                                    if advance < n {
                                        if let (_, _, Tok::Word(_)) = &toks[advance] {
                                            advance += 1;
                                        }
                                    }
                                } else if matches!(&toks[advance].2, Tok::Word(_)) {
                                    advance += 1;
                                }
                                if advance < n {
                                    if let (_, _, Tok::Punct(';')) = &toks[advance] {
                                        advance += 1;
                                    }
                                }
                            } else if let (_, _, Tok::Punct(';')) = &toks[advance] {
                                advance += 1;
                            }
                        }
                        i = advance.saturating_sub(1);
                    }
                }
                "architecture" => {
                    // Perlu setidaknya: arch of entity (i+1..i+3).
                    if i + 3 >= n {
                        return Err(VhdlScanError::Unterminated {
                            name: "architecture".to_string(),
                            line: *ln,
                            column: toks[i].1,
                        });
                    }
                    if let (Tok::Word(an), Tok::Word(ofw), Tok::Word(en)) =
                        (&toks[i + 1].2, &toks[i + 2].2, &toks[i + 3].2)
                    {
                        if ofw.eq_ignore_ascii_case("of") {
                            let arch_line = *ln;
                            let aname = an.clone();
                            let ename = en.clone();
                            // Cari `is` (batas awal body) sejak i+4.
                            let mut is_k = i + 4;
                            while is_k < n {
                                if let (_, _, Tok::Word(w2)) = &toks[is_k] {
                                    if w2.eq_ignore_ascii_case("is") {
                                        break;
                                    }
                                }
                                is_k += 1;
                            }
                            let body_start = if is_k < n {
                                toks[is_k].1 + 2 // lewati "is"
                            } else {
                                toks.get(i + 4).map(|(_, o, _)| *o).unwrap_or(src.len())
                            };
                            let mut k = is_k.max(i + 4);
                            let mut found = false;
                            while k < n {
                                if let (_, _, Tok::Word(w2)) = &toks[k] {
                                    if w2.eq_ignore_ascii_case("end") {
                                        // Lewati `end` bersarang (mis. `end
                                        // component`, `end if`, `end case`).
                                        // Penutup arsitektur adalah `end`
                                        // (diikuti `architecture`/<nama>/`;`).
                                        let nested_kw: [&str; 16] = [
                                            "component",
                                            "if",
                                            "case",
                                            "loop",
                                            "process",
                                            "record",
                                            "generate",
                                            "block",
                                            "for",
                                            "while",
                                            "entity",
                                            "function",
                                            "procedure",
                                            "package",
                                            "configuration",
                                            "array",
                                        ];
                                        let next_is_nested = matches!(
                                            &toks.get(k + 1),
                                            Some((_, _, Tok::Word(nx)))
                                                if nested_kw.contains(
                                                    &nx.to_ascii_lowercase().as_str()
                                                )
                                        );
                                        if next_is_nested {
                                            k += 1;
                                            continue;
                                        }
                                        found = true;
                                        break;
                                    }
                                }
                                k += 1;
                            }
                            if !found {
                                return Err(VhdlScanError::Unterminated {
                                    name: aname,
                                    line: arch_line,
                                    column: toks[i].1,
                                });
                            }
                            let end_off = toks[k].1;
                            let body = if end_off > body_start {
                                &src[body_start..end_off]
                            } else {
                                ""
                            };
                            let start_line = if body_start <= src.len() {
                                src[..body_start].lines().count()
                            } else {
                                arch_line
                            };
                            let signals = vhdl_extract::extract_signals(body);
                            let components = vhdl_extract::extract_components(body, start_line);
                            let processes = vhdl_extract::extract_processes(body, start_line);
                            res.architectures.push(VhdlArchitecture {
                                name: aname,
                                entity: ename,
                                line: arch_line,
                                signals,
                                components,
                                processes,
                            });
                            // Lewati seluruh `end [architecture] [name] ;`
                            let mut advance = k + 1;
                            if advance < n {
                                if let (_, _, Tok::Word(w2)) = &toks[advance] {
                                    if w2.eq_ignore_ascii_case("architecture") {
                                        advance += 1;
                                        if advance < n {
                                            if let (_, _, Tok::Word(_)) = &toks[advance] {
                                                advance += 1;
                                            }
                                        }
                                    } else if matches!(&toks[advance].2, Tok::Word(_)) {
                                        advance += 1;
                                    }
                                    if advance < n {
                                        if let (_, _, Tok::Punct(';')) = &toks[advance] {
                                            advance += 1;
                                        }
                                    }
                                } else if let (_, _, Tok::Punct(';')) = &toks[advance] {
                                    advance += 1;
                                }
                            }
                            i = advance.saturating_sub(1);
                        }
                    }
                }
                "package" => {
                    // `package <nama> is ...` atau `package body <nama> is ...`.
                    let mline = *ln;
                    let mut kind = VhdlPackageKind::Decl;
                    let mut name_idx = i + 1;
                    if let Some((_, _, Tok::Word(nx))) = toks.get(i + 1) {
                        if nx.eq_ignore_ascii_case("body") {
                            kind = VhdlPackageKind::Body;
                            name_idx = i + 2;
                        }
                    }
                    if let Some((_, _, Tok::Word(pn))) = toks.get(name_idx) {
                        res.packages.push(VhdlPackage {
                            name: pn.clone(),
                            kind,
                            line: mline,
                        });
                    }
                    i += 1;
                }
                "function" | "procedure" => {
                    // Nama = word tepat setelah keyword (mis. `function f
                    // return ...` -> "f"; `impure function f` -> "f" juga,
                    // karena keyword yang di-match adalah `function`).
                    // Lewati `end function`/`end procedure` (penutup).
                    let prev_is_end = matches!(
                        toks.get(i.wrapping_sub(1)),
                        Some((_, _, Tok::Word(pw))) if pw.eq_ignore_ascii_case("end")
                    );
                    if prev_is_end {
                        i += 1;
                        continue;
                    }
                    let mline = *ln;
                    let kind = if w.eq_ignore_ascii_case("function") {
                        VhdlSubprogramKind::Function
                    } else {
                        VhdlSubprogramKind::Procedure
                    };
                    if let Some((_, _, Tok::Word(sn))) = toks.get(i + 1) {
                        res.subprograms.push(VhdlSubprogram {
                            name: sn.clone(),
                            kind,
                            line: mline,
                        });
                    }
                    i += 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    let (libraries, uses) = vhdl_extract::extract_clauses(src);
    res.libraries = libraries;
    res.uses = uses;
    res.type_decls = vhdl_extract::extract_types(src);
    res.constants = vhdl_extract::extract_constants(src);
    res.aliases = vhdl_extract::extract_aliases(src);
    res.configurations = vhdl_extract::extract_configuration(src);
    res.variables = vhdl_extract::extract_variable(src);
    res.files = vhdl_extract::extract_file(src);
    res.attributes = vhdl_extract::extract_attribute(src);
    res.groups = vhdl_extract::extract_group(src);
    res.component_insts = vhdl_extract::extract_component_inst(src);
    res.blocks = vhdl_extract::extract_block(src);
    res.asserts = vhdl_extract::extract_assert(src);
    res.reports = vhdl_extract::extract_report(src);
    res.waits = vhdl_extract::extract_wait(src);
    res.concurrent_assigns = vhdl_extract::extract_concurrent_assign(src);
    res.generates = vhdl_extract::extract_generate(src);
    res.null_stmts = vhdl_extract::extract_null_stmt(src);
    res.if_stmts = vhdl_extract::extract_if_stmt(src);
    res.case_stmts = vhdl_extract::extract_case_stmt(src);
    res.loop_stmts = vhdl_extract::extract_loop_stmt(src);
    res.exit_stmts = vhdl_extract::extract_exit_stmt(src);
    res.return_stmts = vhdl_extract::extract_return_stmt(src);
    res.variable_assigns = vhdl_extract::extract_variable_assign(src);
    Ok(res)
    }
