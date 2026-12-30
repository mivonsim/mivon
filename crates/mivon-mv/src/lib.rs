//! Mivon HDL (.mv) — bahasa baru milik Mivon untuk menulis RTL yang lebih bersih,
//! di-transpile ke SystemVerilog `.sv`/`.svh` oleh tool `mivon mgen`.
//!
//! Pipeline: `.mv` → lexer → parser → AST → check → codegen → `.sv` + `.svh`
//! (lihat MIVON-HDL.md untuk spesifikasi bahasa).
//!
//! 1 file = 1 tanggung jawab:
//! - `lexer.rs`  — tokenizer
//! - `parser.rs` — recursive descent → `ast::MvFile`
//! - `check.rs`  — type-check & semantic (E2001–E2007, MIVON-HDL.md §9)
//! - `codegen.rs`— emitter SystemVerilog (`.sv`/`.svh`)

// Allow complex Result/function types (intentional API signatures)
#![allow(clippy::type_complexity)]

pub mod ast;
pub mod mv_collect;
#[cfg(test)]
pub mod mv_tests;
pub mod check;
pub mod codegen;
pub mod lexer;
pub mod parser;
pub mod print;

use crate::ast::MvFile;
use std::fmt;

/// Lebar **index MSB** enum SV untuk `n` anggota: `clog2(n)`, minimal 1.
///
/// `enum_bits` adalah MSB, BUKAN jumlah bit. Emitter menulis
/// `typedef enum logic [enum_bits(n):0]` → total `enum_bits(n) + 1` bit
/// (3 anggota → `logic [1:0]`, cukup untuk 0..3). Pemanggil yang butuh
/// JUMLAH bit harus memakai `enum_width`.
pub(crate) fn enum_bits(n: usize) -> i64 {
    if n <= 2 {
        1
    } else {
        ((n - 1) as f64).log2().ceil() as i64
    }
}

/// Lebar total (jumlah bit) enum SV untuk `n` anggota — selalu sinkron
/// dengan emisi `codegen/defs.rs`. Pakai ini di semua_places yang butuh
/// "berapa bit sinyal enum ini", bukan `enum_bits`.
pub(crate) fn enum_width(n: usize) -> i64 {
    enum_bits(n) + 1
}

/// Error parse/lex Mivon HDL dengan posisi (line, col).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MvError {
    pub line: usize,
    pub col: usize,
    pub msg: String,
}

impl MvError {
    pub fn new(line: usize, col: usize, msg: String) -> Self {
        MvError { line, col, msg }
    }

    /// Format ringkas `line:col: pesan`. Sejak F11 semua error (lexer, parser,
    /// DAN type-check E2001–E2007) membawa posisi — format ini selalu
    /// menampilkan `line:col:`.
    pub fn format(&self) -> String {
        if self.line == 0 && self.col == 0 {
            self.msg.clone()
        } else {
            format!("{}:{}: {}", self.line, self.col, self.msg)
        }
    }
}

impl fmt::Display for MvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.format())
    }
}

impl std::error::Error for MvError {}

/// Format error dengan snippet source (F11): ringkasan `path: line:col: msg`
///     + baris sumber untuk konteks, caret menunjuk posisi persis (gaya rustc).
///     `line`/`col` 1-based; 0 berarti tanpa posisi (tidak tampil snippet).
///     Dipakai `mgen` (src/tools/gen.rs) dan `run` (src/main.rs) untuk UX error
///     yang konsisten.
///
/// Batasan (sama seperti `raw_slice` di parser): `col` lexer dihitung per
/// CHAR sedangkan padding caret memakai spasi — baris yang memuat TAB atau
/// karakter multi-byte (non-ASCII) SEBELUM titik error membuat caret
/// meleset. Praktis tidak terjadi di .mv (ASCII + spasi); dibiarkan agar
/// sederhana.
pub fn format_error(path: &str, src: &str, e: &MvError) -> String {
    let mut out = format!("{path}: {}", e.format());
    if e.line > 0 && e.col > 0 {
        if let Some(line) = src.lines().nth(e.line - 1) {
            out.push_str(&format!("\n  --> {path}:{}:{}", e.line, e.col));
            out.push_str("\n   |");
            out.push_str(&format!("\n{:>4} | {}", e.line, line));
            // caret: col 1-based → (col-1) spasi; tab tidak diganti (jarang
            // dipakai di .mv; offset tetap 1 kolom per karakter source).
            let pad = " ".repeat(e.col.saturating_sub(1));
            out.push_str(&format!("\n     | {pad}^"));
        }
    }
    out
}

/// Warning hazard bawaan (§9A.2): `W3xxx` potensi masalah RTL.
/// Nol-dependensi seperti `MvError`; TIDAK memblokir emisi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MvWarning {
    pub line: usize,
    pub col: usize,
    pub code: String,
    pub msg: String,
}

impl MvWarning {
    pub fn new(line: usize, col: usize, code: impl Into<String>, msg: impl Into<String>) -> Self {
        MvWarning {
            line,
            col,
            code: code.into(),
            msg: msg.into(),
        }
    }

    /// Format ringkas `line:col: [W3xxx] pesan`.
    pub fn format(&self) -> String {
        if self.line == 0 && self.col == 0 {
            format!("[{}] {}", self.code, self.msg)
        } else {
            format!("{}:{}: [{}] {}", self.line, self.col, self.code, self.msg)
        }
    }
}

impl std::fmt::Display for MvWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.format())
    }
}

/// Format warning dengan snippet source (gaya `format_error`).
pub fn format_warning(path: &str, src: &str, w: &MvWarning) -> String {
    let mut out = format!(
        "warning[{wcode}] {path}: {wfmt}",
        wcode = w.code,
        wfmt = w.format()
    );
    if w.line > 0 && w.col > 0 {
        if let Some(line) = src.lines().nth(w.line - 1) {
            out.push_str(&format!("\n  --> {path}:{}:{}", w.line, w.col));
            out.push_str("\n   |");
            out.push_str(&format!("\n{:>4} | {}", w.line, line));
            let pad = " ".repeat(w.col.saturating_sub(1));
            out.push_str(&format!("\n     | {pad}^"));
        }
    }
    out
}

/// Hasil transpile satu file `.mv`/`.mvh`.
#[derive(Debug, Clone)]
pub struct TranspileResult {
    /// Konten `.sv` (module/program/class/function/task) — kosong untuk
    /// sumber `.mvh` (header-only, F43).
    pub sv: String,
    /// Konten `.svh` (package/typedef/interface + include guard)
    pub svh: String,
    /// Warning hazard bawaan (§9A.2) — selalu terisi (bisa kosong).
    /// Dicetak caller ke stderr (bukan flag); tidak memblokir emisi.
    pub warnings: Vec<MvWarning>,
}

/// Satu item input batch transpile (F43): sumber + nama base + flag header.
/// `header = true` untuk sumber `.mvh` — wajib hanya berisi definisi bersama,
/// output-nya `.svh` saja.
#[derive(Debug, Clone)]
pub struct MvItem {
    pub src: String,
    pub base: String,
    pub header: bool,
    /// `mgen --package <nama>`: bungkus typedef level file dalam package
    /// bernama tsb (MIVON-HDL.md §11). `None` = emisi apa adanya ($unit).
    pub package: Option<String>,
}

impl MvItem {
    /// Item sumber `.mv` biasa (module/testbench → `.sv` + `.svh`).
    pub fn new(src: impl Into<String>, base: impl Into<String>) -> Self {
        MvItem {
            src: src.into(),
            base: base.into(),
            header: false,
            package: None,
        }
    }

    /// Item sumber `.mvh` (header Mivon HDL → `.svh` saja).
    pub fn header(src: impl Into<String>, base: impl Into<String>) -> Self {
        MvItem {
            src: src.into(),
            base: base.into(),
            header: true,
            package: None,
        }
    }

    /// Set flag header (F43) pada item yang sudah dibangun.
    pub fn with_header(mut self, header: bool) -> Self {
        self.header = header;
        self
    }
}

/// Transpile source `.mv` → `.sv` + `.svh`.
/// `base` = nama file tanpa ekstensi (mis. `counter` dari `counter.mv`).
/// Type-check dijalankan SEBELUM emisi — error E2001–E2007 muncul di level
/// `.mv`, bukan di SV hasil generate (MIVON-HDL.md §9, prinsip desain #4).
/// Hazard checker §9A jalan bawaan di dalam `check` (E30xx blokir) +
/// warning W3xxx di `warnings` (non-blokir).
pub fn transpile(src: &str, base: &str) -> Result<TranspileResult, MvError> {
    let file = parser::parse(src)?;
    check::check(&file)?;
    let warnings = check::hazard_warnings(&file);
    let mut r = generate_from(&file, base, &[], "mv", None, &[])?;
    r.warnings = warnings;
    Ok(r)
}

/// Transpile source `.mvh` (header Mivon HDL, F43) → `.svh` saja.
/// Kontrak: sumber `.mvh` HANYA boleh berisi definisi bersama (typedef/
/// package/interface). Konten fungsional (module/program/class/func/task)
/// → error **E2008** berposisi di nama pelanggar (MIVON-HDL.md §9).
pub fn transpile_header(src: &str, base: &str) -> Result<TranspileResult, MvError> {
    let file = parser::parse(src)?;
    check::check(&file)?;
    validate_header_only(&file)?;
    let warnings = check::hazard_warnings(&file);
    let mut r = generate_from(&file, base, &[], "mvh", None, &[])?;
    r.warnings = warnings;
    Ok(r)
}

/// Transpile TANPA type-check (escape hatch `mgen --no-check` — untuk kode
/// yang memakai konstruk eksternal yang belum dipahami checker).
/// Validasi header-only `.mvh` (E2008) TETAP dijalankan — kontrak ekstensi,
/// bukan type-check. Hazard §9A juga dilewati (hindari false positive).
pub fn transpile_no_check(src: &str, base: &str) -> Result<TranspileResult, MvError> {
    let file = parser::parse(src)?;
    generate_from(&file, base, &[], "mv", None, &[])
}

/// `transpile_no_check` untuk sumber `.mvh` — validate E2008 tetap jalan.
pub fn transpile_header_no_check(src: &str, base: &str) -> Result<TranspileResult, MvError> {
    let file = parser::parse(src)?;
    validate_header_only(&file)?;
    generate_from(&file, base, &[], "mvh", None, &[])
}

/// Transpile BEBERAPA file `.mv`/`.mvh` sekaligus dengan KONTEKS GABUNGAN
/// (F9): tipe/package/konstanta dari semua file terlihat oleh semua file,
/// sehingga `use pkg::*` antar-file (`types.mvh` → `counter.mv`) lolos
/// type-check.
///
/// Hasil sejajar dengan `items`. Error pertama di-return bersama indeks item
/// asalnya — pemanggil menyertakan path-nya dalam pesan error.
pub fn transpile_many_items(items: &[MvItem]) -> Result<Vec<TranspileResult>, (usize, MvError)> {
    let files = parse_all(items)?;
    let refs: Vec<&ast::MvFile> = files.iter().collect();
    check::check_many(&refs)?;
    for (i, it) in items.iter().enumerate() {
        if it.header {
            validate_header_only(&files[i]).map_err(|e| (i, e))?;
        }
    }
    let mut out = generate_all(items, &files)?;
    // Hazard warning bawaan §9A.2 — non-blokir, per file.
    for (r, f) in out.iter_mut().zip(files.iter()) {
        r.warnings = check::hazard_warnings(f);
    }
    Ok(out)
}

/// `transpile_many_items` tanpa type-check (padanan `--no-check` untuk
/// batch). Validasi header-only `.mvh` (E2008) tetap dijalankan.
pub fn transpile_many_items_no_check(
    items: &[MvItem],
) -> Result<Vec<TranspileResult>, (usize, MvError)> {
    let files = parse_all(items)?;
    for (i, it) in items.iter().enumerate() {
        if it.header {
            validate_header_only(&files[i]).map_err(|e| (i, e))?;
        }
    }
    generate_all(items, &files)
}

/// Transpile batch gaya lama — pasangan (sumber, base), semua `.mv`.
/// Lihat `transpile_many_items` bila campur `.mvh`.
pub fn transpile_many(
    items: &[(String, String)],
) -> Result<Vec<TranspileResult>, (usize, MvError)> {
    let owned: Vec<MvItem> = items
        .iter()
        .map(|(src, base)| MvItem::new(src.clone(), base.clone()))
        .collect();
    transpile_many_items(&owned)
}

/// `transpile_many` tanpa type-check (padanan `--no-check` untuk batch).
pub fn transpile_many_no_check(
    items: &[(String, String)],
) -> Result<Vec<TranspileResult>, (usize, MvError)> {
    let owned: Vec<MvItem> = items
        .iter()
        .map(|(src, base)| MvItem::new(src.clone(), base.clone()))
        .collect();
    transpile_many_items_no_check(&owned)
}

/// Validasi kontrak header `.mvh` (F43, E2008): sumber header hanya boleh
/// berisi definisi bersama (typedef/package/interface). Konten fungsional
/// pertama → error berposisi (line, col) di nama pelanggarnya.
fn validate_header_only(file: &MvFile) -> Result<(), MvError> {
    let offender = file
        .modules
        .first()
        .map(|m| ("module", m.name.as_str(), m.line, m.col))
        .or_else(|| {
            file.programs
                .first()
                .map(|m| ("program", m.name.as_str(), m.line, m.col))
        })
        .or_else(|| {
            file.classes
                .first()
                .map(|c| ("class", c.name.as_str(), c.line, c.col))
        })
        .or_else(|| {
            file.funcs
                .first()
                .map(|f| ("function", f.name.as_str(), f.line, f.col))
        })
        .or_else(|| {
            file.tasks
                .first()
                .map(|t| ("task", t.name.as_str(), t.line, t.col))
        });
    if let Some((kind, name, line, col)) = offender {
        return Err(MvError::new(
            line,
            col,
            format!(
                "[E2008] file .mvh hanya berisi definisi bersama (typedef/package/interface) — ditemukan {kind} '{name}'"
            ),
        ));
    }
    Ok(())
}

fn parse_all(items: &[MvItem]) -> Result<Vec<ast::MvFile>, (usize, MvError)> {
    let mut files = Vec::with_capacity(items.len());
    for (i, it) in items.iter().enumerate() {
        let f = parser::parse(&it.src).map_err(|e| (i, e))?;
        files.push(f);
    }
    Ok(files)
}

fn generate_all(
    items: &[MvItem],
    files: &[ast::MvFile],
) -> Result<Vec<TranspileResult>, (usize, MvError)> {
    // F26 fix review: nama interface dari SEMUA file (konteks gabungan) —
    // port module bertipe interface yang didefinisikan di file lain tetap
    // di-emit tanpa arah (konsisten dgn check_many). Definisi interface
    // sendiri tetap keluar hanya di .svh file asalnya.
    let all_ifaces: Vec<&str> = files
        .iter()
        .flat_map(|f| f.interfaces.iter().map(|i| i.name.as_str()))
        .collect();
    // F77: owner definisi bersama — file yang me-refer definisi file LAIN
    // mendapat `include "<base>.svh"` supaya output mandiri di tool EDA.
    // Resolusi meniru prioritas check: definisi file sendiri menang atas
    // nama luar; anggota package via `use` ditutup oleh include package-nya.
    let owners = build_owners(files);
    // Base per file untuk emisi include (sejajar dgn items/files).
    let bases: Vec<&str> = items.iter().map(|it| it.base.as_str()).collect();
    let mut out = Vec::with_capacity(items.len());
    for (i, it) in items.iter().enumerate() {
        let src_ext = if it.header { "mvh" } else { "mv" };
        let includes = cross_file_includes(&files[i], i, &owners, &bases);
        let inc_refs: Vec<&str> = includes.iter().map(|s| s.as_str()).collect();
        let r = generate_from(
            &files[i],
            &it.base,
            &all_ifaces,
            src_ext,
            it.package.as_deref(),
            &inc_refs,
        )
        .map_err(|e| (i, e))?;
        out.push(r);
    }
    Ok(out)
}

/// F77: indeks owner definisi bersama lintas-file.
/// - `pkg_owner`: nama package → file pemilik.
/// - `pkg_members`: nama package → nama typedef anggotanya (untuk membedakan
///   `State` via `use traffic_pkg::*` dari typedef file-level bernama sama).
/// - `filedef_owner`: typedef level file + interface → file pemilik (referensi
///   bare tanpa `use`). Anggota package SENGAJA tidak masuk sini.
/// First-wins bila nama ganda (check_many menolak E2007 lintas-file; jalur
/// no-check konservatif).
///
///   First-wins bila nama ganda (check_many menolak E2007 lintas-file; jalur
///   no-check konservatif).
#[allow(clippy::doc_lazy_continuation)]
struct Owners<'a> {
    pkg_owner: std::collections::HashMap<&'a str, usize>,
    pkg_members: std::collections::HashMap<&'a str, std::collections::HashSet<&'a str>>,
    filedef_owner: std::collections::HashMap<&'a str, usize>,
}

fn build_owners(files: &[ast::MvFile]) -> Owners<'_> {
    let mut o = Owners {
        pkg_owner: std::collections::HashMap::new(),
        pkg_members: std::collections::HashMap::new(),
        filedef_owner: std::collections::HashMap::new(),
    };
    for (i, f) in files.iter().enumerate() {
        for td in &f.typedefs {
            o.filedef_owner.entry(td_name(td)).or_insert(i);
        }
        for p in &f.packages {
            o.pkg_owner.entry(p.name.as_str()).or_insert(i);
            let members = o.pkg_members.entry(p.name.as_str()).or_default();
            for td in &p.typedefs {
                members.insert(td_name(td));
            }
        }
        for ifc in &f.interfaces {
            o.filedef_owner.entry(ifc.name.as_str()).or_insert(i);
        }
    }
    o
}

fn td_name(td: &crate::ast::Typedef) -> &str {
    match td {
        crate::ast::Typedef::Alias { name, .. }
        | crate::ast::Typedef::Struct { name, .. }
        | crate::ast::Typedef::Union { name, .. }
        | crate::ast::Typedef::Enum { name, .. } => name.as_str(),
    }
}

/// F77: base file LAIN yang definisi bersamanya di-refer file ini.
/// Urutan = urutan batch (deterministik), tanpa self, tanpa duplikat.
fn cross_file_includes(
    file: &ast::MvFile,
    self_idx: usize,
    owners: &Owners,
    bases: &[&str],
) -> Vec<String> {
    use std::collections::HashSet;
    // Definisi file sendiri selalu menang (prioritas check).
    let mut own_pkgs: HashSet<&str> = HashSet::new();
    let mut own_filedefs: HashSet<&str> = HashSet::new();
    for p in &file.packages {
        own_pkgs.insert(p.name.as_str());
    }
    for td in &file.typedefs {
        own_filedefs.insert(td_name(td));
    }
    for ifc in &file.interfaces {
        own_filedefs.insert(ifc.name.as_str());
    }
    // Review F77: typedef LOKAL module juga milik file ini — referensi bare
    // di module itu resolve lokal (check/module.rs), bukan ke file lain.
    // Over-aproksimasi: nama lokal dianggap own untuk SEMUA module file ini
    // (referensi ambigu antar-module file sama praktis tak terjadi; check
    // menolak duplikat yang benar-benar bentrok). Termasuk di dalam generate
    // (under-approx di sana = false include).
    for m in file.modules.iter().chain(file.programs.iter()) {
        mv_collect::collect_local_typedefs(&m.items, &mut own_filedefs);
    }
    // Package yang di-`use` file ini (termasuk di dalam generate).
    let mut used_pkgs: HashSet<&str> = HashSet::new();
    for m in file.modules.iter().chain(file.programs.iter()) {
        mv_collect::collect_used_pkgs_in_items(&m.items, &mut used_pkgs);
    }
    let mut type_refs = Vec::new();
    mv_collect::collect_file_refs(file, &mut type_refs);

    let mut seen = HashSet::new();
    let mut found: Vec<(usize, String)> = Vec::new();
    let add = |owner: usize, seen: &mut HashSet<usize>, found: &mut Vec<(usize, String)>| {
        if owner != self_idx && seen.insert(owner) {
            found.push((owner, bases[owner].to_string()));
        }
    };
    // `use pkg::*` → include pemilik package (kecuali milik sendiri).
    for pkg in &used_pkgs {
        if own_pkgs.contains(pkg) {
            continue;
        }
        if let Some(&owner) = owners.pkg_owner.get(pkg) {
            add(owner, &mut seen, &mut found);
        }
    }
    for r in &type_refs {
        if let Some((pkg, _)) = r.split_once("::") {
            // `pkg::item` → pemilik package (kecuali milik sendiri).
            if own_pkgs.contains(pkg) {
                continue;
            }
            if let Some(&owner) = owners.pkg_owner.get(pkg) {
                add(owner, &mut seen, &mut found);
            }
            continue;
        }
        // Nama bare: milik sendiri → skip; anggota package yang di-`use`
        // (milik sendiri maupun luar) → ditutup include package-nya.
        if own_filedefs.contains(r.as_str()) {
            continue;
        }
        let via_use = used_pkgs.iter().any(|pkg| {
            owners
                .pkg_members
                .get(*pkg)
                .is_some_and(|m| m.contains(r.as_str()))
        });
        if via_use {
            continue;
        }
        if let Some(&owner) = owners.filedef_owner.get(r.as_str()) {
            add(owner, &mut seen, &mut found);
        }
    }
    // Urutan batch (indeks owner) — deterministik mengikuti urutan input.
    found.sort_by_key(|(idx, _)| *idx);
    found.into_iter().map(|(_, b)| b).collect()
}

fn generate_from(
    file: &MvFile,
    base: &str,
    iface_names: &[&str],
    src_ext: &str,
    package: Option<&str>,
    includes: &[&str],
) -> Result<TranspileResult, MvError> {
    let opts = codegen::GenOpts {
        package,
        includes: includes.to_vec(),
    };
    let out = codegen::generate_src_ext_opts(file, base, iface_names, src_ext, &opts);
    Ok(TranspileResult {
        sv: out.sv,
        svh: out.svh,
        warnings: Vec::new(),
    })
}

