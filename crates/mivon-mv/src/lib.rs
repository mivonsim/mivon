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
        collect_local_typedefs(&m.items, &mut own_filedefs);
    }
    // Package yang di-`use` file ini (termasuk di dalam generate).
    let mut used_pkgs: HashSet<&str> = HashSet::new();
    for m in file.modules.iter().chain(file.programs.iter()) {
        collect_used_pkgs_in_items(&m.items, &mut used_pkgs);
    }
    let mut type_refs = Vec::new();
    collect_file_refs(file, &mut type_refs);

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

/// F77: kumpulkan nama typedef lokal (di body module/program, termasuk di
/// dalam generate) — resolve lokal menang atas nama file-level file lain.
fn collect_local_typedefs<'a>(
    items: &'a [crate::ast::MItem],
    out: &mut std::collections::HashSet<&'a str>,
) {
    use crate::ast::MItem;
    for it in items {
        match it {
            MItem::Typedef(td) => {
                out.insert(td_name(td));
            }
            MItem::GenFor { body, .. } => collect_local_typedefs(body, out),
            MItem::GenIf { then, els, .. } => {
                collect_local_typedefs(then, out);
                collect_local_typedefs(els, out);
            }
            MItem::GenCase { items, default, .. } => {
                for (_, body) in items {
                    collect_local_typedefs(body, out);
                }
                collect_local_typedefs(default, out);
            }
            _ => {}
        }
    }
}

/// F77: kumpulkan package yang di-`use` (`use pkg::*`), termasuk di dalam
/// blok generate.
fn collect_used_pkgs_in_items<'a>(
    items: &'a [crate::ast::MItem],
    out: &mut std::collections::HashSet<&'a str>,
) {
    use crate::ast::MItem;
    for it in items {
        match it {
            MItem::Use { pkg, .. } => {
                out.insert(pkg.as_str());
            }
            MItem::GenFor { body, .. } => collect_used_pkgs_in_items(body, out),
            MItem::GenIf { then, els, .. } => {
                collect_used_pkgs_in_items(then, out);
                collect_used_pkgs_in_items(els, out);
            }
            MItem::GenCase { items, default, .. } => {
                for (_, body) in items {
                    collect_used_pkgs_in_items(body, out);
                }
                collect_used_pkgs_in_items(default, out);
            }
            _ => {}
        }
    }
}

/// F77: kumpulkan semua referensi nama tipe/package dalam satu file:
/// `use pkg::*` + setiap `MvType::Named` di port/sig/reg/wire/const/typedef/
/// func/task/class/interface.
fn collect_file_refs(file: &ast::MvFile, out: &mut Vec<String>) {
    use crate::ast::{MItem, MvType};
    for td in &file.typedefs {
        collect_typedef_refs(td, out);
    }
    for p in &file.packages {
        for td in &p.typedefs {
            collect_typedef_refs(td, out);
        }
        for (_, ty, value) in &p.consts {
            if let Some(t) = ty {
                collect_type_refs(t, out);
            }
            collect_expr_refs(value, out);
        }
    }
    for ifc in &file.interfaces {
        for port in &ifc.ports {
            collect_type_refs(&port.ty, out);
        }
        for (_, ty, _, _) in &ifc.sigs {
            collect_type_refs(ty, out);
        }
    }
    for m in file.modules.iter().chain(file.programs.iter()) {
        for param in &m.params {
            if let Some(t) = &param.ty {
                // Marker `Named("type")` bukan referensi.
                if !matches!(t, MvType::Named(s, ..) if s == "type") {
                    collect_type_refs(t, out);
                }
            }
            if let Some(t) = &param.type_default {
                collect_type_refs(t, out);
            }
            if let Some(d) = &param.default {
                collect_expr_refs(d, out);
            }
        }
        for item in &m.items {
            match item {
                MItem::Port(p) => collect_type_refs(&p.ty, out),
                MItem::Typedef(td) => collect_typedef_refs(td, out),
                MItem::Sig { ty, init, .. }
                | MItem::Reg { ty, init, .. }
                | MItem::Wire { ty, init, .. } => {
                    collect_type_refs(ty, out);
                    if let Some(e) = init {
                        collect_expr_refs(e, out);
                    }
                }
                MItem::Const { ty, value, .. } => {
                    if let Some(t) = ty {
                        collect_type_refs(t, out);
                    }
                    collect_expr_refs(value, out);
                }
                MItem::Defparam { value, .. } => {
                    collect_expr_refs(value, out);
                }
                MItem::VirtualInterface { .. } => {}
                MItem::Use { pkg, .. } => out.push(pkg.clone()),
                MItem::Seq(_, body)
                | MItem::Comb(body)
                | MItem::Latch(body)
                | MItem::Initial(body)
                | MItem::Final(body) => collect_stmt_type_refs(body, out),
                MItem::Always { body, .. } => collect_stmt_type_refs(body, out),
                MItem::GenFor {
                    from,
                    to,
                    step,
                    body,
                    ..
                } => {
                    collect_expr_refs(from, out);
                    collect_expr_refs(to, out);
                    if let Some(st) = step {
                        collect_expr_refs(st, out);
                    }
                    for it in body {
                        collect_mitem_refs(it, out);
                    }
                }
                MItem::GenIf {
                    cond, then, els, ..
                } => {
                    collect_expr_refs(cond, out);
                    for it in then.iter().chain(els.iter()) {
                        collect_mitem_refs(it, out);
                    }
                }
                MItem::GenCase {
                    expr,
                    items,
                    default,
                    ..
                } => {
                    collect_expr_refs(expr, out);
                    for (labels, body) in items {
                        for l in labels {
                            collect_expr_refs(l, out);
                        }
                        for it in body {
                            collect_mitem_refs(it, out);
                        }
                    }
                    for it in default {
                        collect_mitem_refs(it, out);
                    }
                }
                MItem::Func(f) => {
                    for (_, ty, _, def) in &f.args {
                        collect_type_refs(ty, out);
                        if let Some(e) = def {
                            collect_expr_refs(e, out);
                        }
                    }
                    if let Some(t) = &f.ret {
                        collect_type_refs(t, out);
                    }
                    for s in &f.body {
                        collect_stmt_type_refs(s, out);
                    }
                }
                MItem::Task(t) => {
                    for (_, ty, _, def) in &t.args {
                        collect_type_refs(ty, out);
                        if let Some(e) = def {
                            collect_expr_refs(e, out);
                        }
                    }
                    for s in &t.body {
                        collect_stmt_type_refs(s, out);
                    }
                }
                MItem::Inst {
                    dims,
                    params,
                    conns,
                    ..
                } => {
                    if let Some(d) = dims {
                        collect_expr_refs(d, out);
                    }
                    for (_, e) in params {
                        collect_expr_refs(e, out);
                    }
                    for c in conns {
                        match c {
                            crate::ast::Conn::Named { expr: Some(e), .. } => {
                                collect_expr_refs(e, out)
                            }
                            crate::ast::Conn::Positional(e) => collect_expr_refs(e, out),
                            _ => {}
                        }
                    }
                }
                MItem::Bind {
                    dims,
                    params,
                    conns,
                    ..
                } => {
                    // Target hierarkis (`dut`, `top.u_mem`) bukan referensi
                    // definisi bersama — hanya koneksi/param yang di-walk.
                    if let Some(d) = dims {
                        collect_expr_refs(d, out);
                    }
                    for (_, e) in params {
                        collect_expr_refs(e, out);
                    }
                    for c in conns {
                        match c {
                            crate::ast::Conn::Named { expr: Some(e), .. } => {
                                collect_expr_refs(e, out)
                            }
                            crate::ast::Conn::Positional(e) => collect_expr_refs(e, out),
                            _ => {}
                        }
                    }
                }
                MItem::Covergroup(cg) => {
                    // F81: coverpoint + bins bisa merujuk `pkg::ITEM`.
                    for cp in &cg.points {
                        collect_expr_refs(&cp.expr, out);
                        for b in &cp.bins {
                            for it in &b.items {
                                collect_inside_item_refs(it, out);
                            }
                        }
                    }
                }
                MItem::Specify(spec) => {
                    collect_specify_refs(spec, out);
                }
                MItem::Assign { lhs, rhs, .. } => {
                    collect_expr_refs(lhs, out);
                    collect_expr_refs(rhs, out);
                }
                MItem::AssertProperty(_)
                | MItem::AssumeProperty(_)
                | MItem::CoverProperty(_)
                | MItem::AssertPropertyStruct { .. }
                | MItem::AssumePropertyStruct { .. }
                | MItem::CoverPropertyStruct { .. }
                | MItem::SequenceDecl { .. }
                | MItem::PropertyDecl { .. }
                | MItem::ClockingBlock { .. }
                | MItem::Timescale { .. }
                | MItem::Preprocessor(_) => {}
            }
        }
    }
    for c in &file.classes {
        for (_, ty, _) in &c.fields {
            collect_type_refs(ty, out);
        }
        // Review F77 putaran 2: constraint `seed < p::MAX` membawa referensi.
        for (_, items) in &c.constraints {
            for it in items {
                collect_constraint_item_refs(it, out);
            }
        }
        for f in &c.funcs {
            for (_, ty, _, def) in &f.args {
                collect_type_refs(ty, out);
                if let Some(e) = def {
                    collect_expr_refs(e, out);
                }
            }
            if let Some(t) = &f.ret {
                collect_type_refs(t, out);
            }
            for s in &f.body {
                collect_stmt_type_refs(s, out);
            }
        }
        for t in &c.tasks {
            for (_, ty, _, def) in &t.args {
                collect_type_refs(ty, out);
                if let Some(e) = def {
                    collect_expr_refs(e, out);
                }
            }
            for s in &t.body {
                collect_stmt_type_refs(s, out);
            }
        }
    }
    for f in &file.funcs {
        for (_, ty, _, def) in &f.args {
            collect_type_refs(ty, out);
            if let Some(e) = def {
                collect_expr_refs(e, out);
            }
        }
        if let Some(t) = &f.ret {
            collect_type_refs(t, out);
        }
        for s in &f.body {
            collect_stmt_type_refs(s, out);
        }
    }
    for t in &file.tasks {
        for (_, ty, _, def) in &t.args {
            collect_type_refs(ty, out);
            if let Some(e) = def {
                collect_expr_refs(e, out);
            }
        }
        for s in &t.body {
            collect_stmt_type_refs(s, out);
        }
    }
}

fn collect_mitem_refs(item: &crate::ast::MItem, out: &mut Vec<String>) {
    use crate::ast::MItem;
    match item {
        MItem::Port(p) => collect_type_refs(&p.ty, out),
        MItem::Typedef(td) => collect_typedef_refs(td, out),
        MItem::Sig { ty, init, .. }
        | MItem::Reg { ty, init, .. }
        | MItem::Wire { ty, init, .. } => {
            collect_type_refs(ty, out);
            if let Some(e) = init {
                collect_expr_refs(e, out);
            }
        }
        MItem::Const { ty, value, .. } => {
            if let Some(t) = ty {
                collect_type_refs(t, out);
            }
            collect_expr_refs(value, out);
        }
        MItem::Defparam { value, .. } => {
            collect_expr_refs(value, out);
        }
        MItem::VirtualInterface { .. } => {}
        MItem::ClockingBlock { .. } => {}
        MItem::Use { pkg, .. } => out.push(pkg.clone()),
        MItem::Timescale { .. } => {}
        MItem::Preprocessor(_) => {}
        MItem::Seq(_, body)
        | MItem::Comb(body)
        | MItem::Latch(body)
        | MItem::Initial(body)
        | MItem::Final(body) => collect_stmt_type_refs(body, out),
        MItem::Always { body, .. } => collect_stmt_type_refs(body, out),
        MItem::GenFor {
            from,
            to,
            step,
            body,
            ..
        } => {
            collect_expr_refs(from, out);
            collect_expr_refs(to, out);
            if let Some(st) = step {
                collect_expr_refs(st, out);
            }
            for it in body {
                collect_mitem_refs(it, out);
            }
        }
        MItem::GenIf {
            cond, then, els, ..
        } => {
            collect_expr_refs(cond, out);
            for it in then.iter().chain(els.iter()) {
                collect_mitem_refs(it, out);
            }
        }
        MItem::GenCase {
            expr,
            items,
            default,
            ..
        } => {
            collect_expr_refs(expr, out);
            for (labels, body) in items {
                for l in labels {
                    collect_expr_refs(l, out);
                }
                for it in body {
                    collect_mitem_refs(it, out);
                }
            }
            for it in default {
                collect_mitem_refs(it, out);
            }
        }
        MItem::Func(f) => {
            for (_, ty, _, def) in &f.args {
                collect_type_refs(ty, out);
                if let Some(e) = def {
                    collect_expr_refs(e, out);
                }
            }
            if let Some(t) = &f.ret {
                collect_type_refs(t, out);
            }
            for s in &f.body {
                collect_stmt_type_refs(s, out);
            }
        }
        MItem::Task(t) => {
            for (_, ty, _, def) in &t.args {
                collect_type_refs(ty, out);
                if let Some(e) = def {
                    collect_expr_refs(e, out);
                }
            }
            for s in &t.body {
                collect_stmt_type_refs(s, out);
            }
        }
        MItem::Inst {
            dims,
            params,
            conns,
            ..
        } => {
            if let Some(d) = dims {
                collect_expr_refs(d, out);
            }
            for (_, e) in params {
                collect_expr_refs(e, out);
            }
            for c in conns {
                match c {
                    crate::ast::Conn::Named { expr: Some(e), .. } => collect_expr_refs(e, out),
                    crate::ast::Conn::Positional(e) => collect_expr_refs(e, out),
                    _ => {}
                }
            }
        }
        MItem::Bind {
            dims,
            params,
            conns,
            ..
        } => {
            if let Some(d) = dims {
                collect_expr_refs(d, out);
            }
            for (_, e) in params {
                collect_expr_refs(e, out);
            }
            for c in conns {
                match c {
                    crate::ast::Conn::Named { expr: Some(e), .. } => collect_expr_refs(e, out),
                    crate::ast::Conn::Positional(e) => collect_expr_refs(e, out),
                    _ => {}
                }
            }
        }
        MItem::Covergroup(cg) => {
            for cp in &cg.points {
                collect_expr_refs(&cp.expr, out);
                for b in &cp.bins {
                    for it in &b.items {
                        collect_inside_item_refs(it, out);
                    }
                }
            }
        }
        MItem::Specify(spec) => {
            collect_specify_refs(spec, out);
        }
        MItem::Assign { lhs, rhs, .. } => {
            collect_expr_refs(lhs, out);
            collect_expr_refs(rhs, out);
        }
        MItem::AssertProperty(_)
        | MItem::AssumeProperty(_)
        | MItem::CoverProperty(_)
        | MItem::AssertPropertyStruct { .. }
        | MItem::AssumePropertyStruct { .. }
        | MItem::CoverPropertyStruct { .. }
        | MItem::SequenceDecl { .. }
        | MItem::PropertyDecl { .. } => {}
    }
}

fn collect_typedef_refs(td: &crate::ast::Typedef, out: &mut Vec<String>) {
    use crate::ast::Typedef;
    match td {
        Typedef::Alias { ty, .. } => collect_type_refs(ty, out),
        Typedef::Struct { fields, .. } | Typedef::Union { fields, .. } => {
            for f in fields {
                collect_type_refs(&f.ty, out);
            }
        }
        Typedef::Enum { width, members, .. } => {
            if let Some(w) = width {
                collect_expr_refs(w, out);
            }
            for m in members {
                if let Some(v) = &m.value {
                    collect_expr_refs(v, out);
                }
            }
        }
    }
}

fn collect_type_refs(ty: &crate::ast::MvType, out: &mut Vec<String>) {
    use crate::ast::MvType;
    match ty {
        MvType::Named(n, ..) => {
            out.push(n.clone());
        }
        MvType::Signed(inner) => collect_type_refs(inner, out),
        // Review F77: bound dimensi/range adalah Expr — bisa memuat `pkg::N`.
        MvType::Array(inner, dims) => {
            collect_type_refs(inner, out);
            for d in dims {
                collect_expr_refs(d, out);
            }
        }
        MvType::Logic(Some((hi, lo))) => {
            collect_expr_refs(hi, out);
            collect_expr_refs(lo, out);
        }
        MvType::Queue(inner) => collect_type_refs(inner, out),
        _ => {}
    }
}

/// F77 follow-up: kumpulkan referensi package dari EKSPRESI — `pkg::item`
/// sebagai nilai (`y = other_pkg::RED`, `w = p::MAX + 1`) valid tanpa `use`
/// (check E2001 hanya menuntut package-nya dikenal) sehingga walk tipe saja
/// miss. Bentuk `Named` ident tanpa scope SENGAJA diabaikan: bisa sinyal
/// lokal (false include). Cast `T'(x)` membawa referensi tipe di `ty`.
fn collect_expr_refs(e: &crate::ast::Expr, out: &mut Vec<String>) {
    use crate::ast::{Expr, InsideItem};
    match e {
        Expr::Scoped(p, i, ..) => out.push(format!("{p}::{i}")),
        Expr::Cast { ty, expr, .. } => {
            collect_type_refs(ty, out);
            collect_expr_refs(expr, out);
        }
        Expr::Unary(_, inner) | Expr::Paren(inner) => collect_expr_refs(inner, out),
        Expr::IncDec { expr, .. } => collect_expr_refs(expr, out),
        Expr::Binary(_, l, r) => {
            collect_expr_refs(l, out);
            collect_expr_refs(r, out);
        }
        Expr::Ternary(c, t, f) => {
            collect_expr_refs(c, out);
            collect_expr_refs(t, out);
            collect_expr_refs(f, out);
        }
        Expr::Call(name, args, ..) => {
            // Review F77: `pkg::func(args)` di-parse sebagai Call bernama
            // scoped — callee-nya referensi package.
            if name.contains("::") {
                out.push(name.clone());
            }
            for a in args {
                collect_expr_refs(a, out);
            }
        }
        Expr::NamedArg { expr, .. } => collect_expr_refs(expr, out),
        Expr::MethodCall {
            obj,
            args,
            with_clause,
            ..
        } => {
            collect_expr_refs(obj, out);
            for a in args {
                collect_expr_refs(a, out);
            }
            if let Some(wc) = with_clause {
                collect_expr_refs(wc, out);
            }
        }
        Expr::Member(o, ..) | Expr::Index(o, _) => {
            // Member/Index base bisa Scoped (`pkg::arr[i]`); index di-walk.
            collect_expr_refs(o, out);
            if let Expr::Index(_, i) = e {
                collect_expr_refs(i, out);
            }
        }
        Expr::Range(o, hi, lo) => {
            collect_expr_refs(o, out);
            collect_expr_refs(hi, out);
            collect_expr_refs(lo, out);
        }
        Expr::PartSelect {
            base, from, width, ..
        } => {
            collect_expr_refs(base, out);
            collect_expr_refs(from, out);
            collect_expr_refs(width, out);
        }
        Expr::Concat(parts) | Expr::ArrayLit(parts) => {
            for p in parts {
                collect_expr_refs(p, out);
            }
        }
        Expr::StructLit { fields, .. } => {
            for (_, val, _, _) in fields {
                collect_expr_refs(val, out);
            }
        }
        Expr::Replicate(n, inner) => {
            collect_expr_refs(n, out);
            collect_expr_refs(inner, out);
        }
        Expr::Inside { expr, items } => {
            collect_expr_refs(expr, out);
            for it in items {
                match it {
                    InsideItem::Value(v) => collect_expr_refs(v, out),
                    InsideItem::Range(lo, hi) => {
                        collect_expr_refs(lo, out);
                        collect_expr_refs(hi, out);
                    }
                }
            }
        }
        Expr::Dist { expr, items } => {
            collect_expr_refs(expr, out);
            for it in items {
                collect_dist_item_refs(it, out);
            }
        }
        _ => {}
    }
}

fn collect_dist_item_refs(it: &crate::ast::DistItem, out: &mut Vec<String>) {
    collect_expr_refs(&it.value, out);
    if let Some((lo, hi)) = &it.range {
        collect_expr_refs(lo, out);
        collect_expr_refs(hi, out);
    }
    collect_expr_refs(&it.weight, out);
}

/// F82: limit + data specify bisa merujuk `pkg::ITEM`.
/// Clock `pkg::CLK` juga referensi package bila mengandung `::`.
fn collect_specify_refs(spec: &crate::ast::Specify, out: &mut Vec<String>) {
    for it in &spec.items {
        match it {
            crate::ast::SpecifyItem::Specparam { value, .. } => collect_expr_refs(value, out),
            crate::ast::SpecifyItem::Setup {
                data, clock, limit, ..
            } => {
                collect_expr_refs(data, out);
                collect_expr_refs(limit, out);
                if clock.contains("::") {
                    out.push(clock.clone());
                }
            }
            crate::ast::SpecifyItem::Hold {
                clock, data, limit, ..
            } => {
                collect_expr_refs(data, out);
                collect_expr_refs(limit, out);
                if clock.contains("::") {
                    out.push(clock.clone());
                }
            }
        }
    }
}

fn collect_inside_item_refs(it: &crate::ast::InsideItem, out: &mut Vec<String>) {
    match it {
        crate::ast::InsideItem::Value(v) => collect_expr_refs(v, out),
        crate::ast::InsideItem::Range(lo, hi) => {
            collect_expr_refs(lo, out);
            collect_expr_refs(hi, out);
        }
    }
}

fn collect_constraint_item_refs(it: &crate::ast::ConstraintItem, out: &mut Vec<String>) {
    match it {
        crate::ast::ConstraintItem::Expr(e) => collect_expr_refs(e, out),
        crate::ast::ConstraintItem::If { cond, then, els } => {
            collect_expr_refs(cond, out);
            for x in then.iter().chain(els.iter()) {
                collect_constraint_item_refs(x, out);
            }
        }
        crate::ast::ConstraintItem::Solve { .. } => {}
    }
}

fn collect_stmt_type_refs(s: &crate::ast::Stmt, out: &mut Vec<String>) {
    use crate::ast::Stmt;
    match s {
        Stmt::Block(stmts)
        | Stmt::Fork {
            branches: stmts, ..
        } => {
            for x in stmts {
                collect_stmt_type_refs(x, out);
            }
        }
        Stmt::NamedBlock { stmts, .. } => {
            for x in stmts {
                collect_stmt_type_refs(x, out);
            }
        }
        Stmt::Assign { lhs, rhs, .. } | Stmt::CompoundAssign { lhs, rhs, .. } => {
            collect_expr_refs(lhs, out);
            collect_expr_refs(rhs, out);
        }
        Stmt::IncDec { lhs, .. } => collect_expr_refs(lhs, out),
        Stmt::VarDecl { ty, init, .. } => {
            collect_type_refs(ty, out);
            if let Some(e) = init {
                collect_expr_refs(e, out);
            }
        }
        Stmt::If {
            cond, then, els, ..
        } => {
            collect_expr_refs(cond, out);
            collect_stmt_type_refs(then, out);
            if let Some(e) = els {
                collect_stmt_type_refs(e, out);
            }
        }
        Stmt::Case {
            expr,
            items,
            default,
            ..
        } => {
            collect_expr_refs(expr, out);
            for (vals, b) in items {
                for v in vals {
                    collect_expr_refs(v, out);
                }
                collect_stmt_type_refs(b, out);
            }
            if let Some(d) = default {
                collect_stmt_type_refs(d, out);
            }
        }
        Stmt::CaseInside {
            expr,
            items,
            default,
            ..
        } => {
            collect_expr_refs(expr, out);
            for (vals, b) in items {
                for v in vals {
                    collect_inside_item_refs(v, out);
                }
                collect_stmt_type_refs(b, out);
            }
            if let Some(d) = default {
                collect_stmt_type_refs(d, out);
            }
        }
        Stmt::For {
            from,
            to,
            step,
            body,
            ..
        } => {
            collect_expr_refs(from, out);
            collect_expr_refs(to, out);
            if let Some(st) = step {
                collect_expr_refs(st, out);
            }
            collect_stmt_type_refs(body, out);
        }
        Stmt::While { cond, body, .. } | Stmt::DoWhile { cond, body, .. } => {
            collect_expr_refs(cond, out);
            collect_stmt_type_refs(body, out);
        }
        Stmt::Repeat { count, body, .. } => {
            collect_expr_refs(count, out);
            collect_stmt_type_refs(body, out);
        }
        Stmt::Forever(body) => collect_stmt_type_refs(body, out),
        Stmt::Wait { cond, body, .. } => {
            collect_expr_refs(cond, out);
            collect_stmt_type_refs(body, out);
        }
        Stmt::Event { expr, body, .. } => {
            collect_expr_refs(expr, out);
            if let Some(b) = body {
                collect_stmt_type_refs(b, out);
            }
        }
        Stmt::EventTrigger(e) | Stmt::ExprStmt(e) => collect_expr_refs(e, out),
        Stmt::Delay { amt, body, .. } => {
            collect_expr_refs(amt, out);
            collect_stmt_type_refs(body, out);
        }
        Stmt::Foreach { body, .. } => collect_stmt_type_refs(body, out),
        Stmt::Return(Some(e), ..) => collect_expr_refs(e, out),
        Stmt::Return(None, ..) => {}
        Stmt::Assert { cond, pass, fail } | Stmt::Assume { cond, pass, fail } => {
            collect_expr_refs(cond, out);
            if let Some(p) = pass {
                collect_stmt_type_refs(p, out);
            }
            if let Some(f) = fail {
                collect_stmt_type_refs(f, out);
            }
        }
        Stmt::Cover { cond, pass } => {
            collect_expr_refs(cond, out);
            if let Some(p) = pass {
                collect_stmt_type_refs(p, out);
            }
        }
        Stmt::Force { lhs, rhs, .. } => {
            collect_expr_refs(lhs, out);
            collect_expr_refs(rhs, out);
        }
        Stmt::Release { target } => collect_expr_refs(target, out),
        _ => {}
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transpile_counter_roundtrip() {
        let src = r#"
module counter #(WIDTH = 8) {
    in  clk, rst_n : bit
    in  enable     : bit
    out count      : logic[WIDTH-1:0]

    seq(clk, rst_n) {
        if (!rst_n) {
            count <= '0
        } else if (enable) {
            count <= count + 1
        }
    }
}
"#;
        let r = transpile(src, "counter").expect("transpile");
        assert!(r.sv.contains("module counter"));
        // Tanpa package/typedef → `.svh` kosong & `.sv` berdiri sendiri
        // (tidak ada baris `include) — fix: svh hanya digenerate jika perlu.
        assert!(r.svh.is_empty(), "svh harus kosong: {}", r.svh);
        assert!(!r.sv.contains("`include"), "sv tidak boleh include svh");
    }

    #[test]
    fn bare_sysname_operand_rejected() {
        // REGRESI fuzz bug_0473: `$finis2 ** 31` — nama system tanpa `()`
        // dipakai sebagai OPERAN ekspresi menghasilkan SV invalid
        // (`$finis2 ** 31` → "expected Semi, found StarStar") saat
        // di-transpile → roundtrip mismatch. MV harus menolaknya bersih.
        let src = r#"
module m {
    out y : logic[7:0]
    comb {
        y = $finis2 ** 31
    }
}
"#;
        assert!(
            transpile(src, "m").is_err(),
            "bare system-name sebagai operan harus error bersih (bukan SV rusak)"
        );

        // System task ber-`()` tetap valid; bare `$finish` sebagai statement
        // (bukan operan) tetap diizinkan. CATATAN: statement .mv tanpa `;`.
        let ok = r#"
module m {
    out y : logic[7:0]
    initial {
        y = 8'hFF
        $finish
    }
}
"#;
        match transpile(ok, "m") {
            Ok(r) => assert!(
                r.sv.contains("$finish"),
                "sv harus berisi $finish: {}",
                r.sv
            ),
            Err(e) => panic!("bare $finish error: {e}"),
        }
    }

    #[test]
    fn bare_comparison_stmt_rejected() {
        // REGRESI fuzz (mv roundtrip_mismatch bug_0000): `r != r + 1` sbg
        // statement lolos parser → transpiler emit `r != r + 1;` → SV invalid
        // ("expected expression, found Neq"). Perbandingan telanjang tak
        // bermakna sbg statement: MV harus menolaknya bersih ber-lokasi.
        let src = r#"
module m {
    out y : logic[7:0]
    comb {
        y = 1
        y != 2
    }
}
"#;
        let err = transpile(src, "m").expect_err("perbandingan telanjang harus error bersih");
        assert!(err.line > 0, "error wajib ber-lokasi: {err}");
    }

    #[test]
    fn transpile_error_position() {
        let err = transpile("module {", "m").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.msg.contains("identifier"));
    }

    #[test]
    fn f11_format_error_shows_snippet_and_caret() {
        // F11: error type-check kini berposisi; format_error menampilkan
        // baris sumber + caret menunjuk kolom persis (gaya rustc).
        let src = "module m {\n    in clk : bit\n    out y : bit\n    comb { y = foo }\n}\n";
        let err = transpile(src, "m").unwrap_err();
        assert_eq!(err.line, 4);
        let rendered = format_error("counter.mv", src, &err);
        assert!(
            rendered.contains("counter.mv: 4:16: [E2001]"),
            "got: {rendered}"
        );
        assert!(rendered.contains("comb { y = foo }"), "got: {rendered}");
        assert!(rendered.contains("^"), "caret harus ada: {rendered}");
        // Caret menunjuk kolom `foo` (16): baris caret = `     | ` (7 char)
        // + (col-1)=15 spasi + '^' → index 7+15=22.
        let caret_line = rendered.lines().find(|l| l.contains('^')).unwrap();
        assert_eq!(caret_line.find('^').unwrap(), 22, "caret col: {rendered}");
    }

    #[test]
    fn transpile_error_unclosed() {
        let err = transpile("module m {\n    in clk : bit\n", "m").unwrap_err();
        assert!(err.msg.contains("tidak ditutup"));
    }

    #[test]
    fn atsv_escape_hatch_verbatim() {
        // `@sv { ... }` — teks SV mentah di-emit verbatim; body isolasi dari
        // lexer .mv (karakter `|->`, `"`, `$`, `;` bebas DI DALAM body).
        // CATATAN: statement .mv di luar `@sv` TIDAK memakai `;` (mirip Python);
        // hanya isi `@sv` yang bebas menulis `;` SV.
        let src = r#"
module m {
    in clk : bit
    out y  : logic[3:0]
    initial {
        @sv {
            // SV mentah — bisa apa pun
            $monitor("t=%0t y=%0d", $time, y);
            assert property (@(posedge clk) y == $past(y) + 1);
        }
        y = 4'h0
    }
}
"#;
        let r = transpile(src, "m").expect("transpile @sv");
        assert!(
            r.sv.contains("$monitor(\"t=%0t y=%0d\", $time, y);"),
            "SV mentah harus di-emit verbatim: {}",
            r.sv
        );
        assert!(
            r.sv.contains("assert property (@(posedge clk) y == $past(y) + 1);"),
            "operator SVA dalam @sv harus lolos: {}",
            r.sv
        );
        // statement setelah @sv tetap di-emit
        assert!(r.sv.contains("y = 4'h0;"), "stmts setelah @sv: {}", r.sv);
    }

    #[test]
    fn atsv_brace_balance_and_string() {
        // Brace di dalam string `@sv` tidak menghitung kedalaman; brace
        // bersarang di luar string dihitung.
        let src = r#"
module m {
    out y : logic[7:0]
    comb {
        @sv {
            // string berisi { tak memengaruhi
            `SV_MACRO("{a}") 
            y = 8'hFF;
        }
    }
}
"#;
        let r = transpile(src, "m").expect("transpile @sv brace balance");
        assert!(
            r.sv.contains("`SV_MACRO(\"{a}\")"),
            "string berisi brace harus lolos verbatim: {}",
            r.sv
        );
        assert!(r.sv.contains("y = 8'hFF;"), "body @sv: {}", r.sv);
    }

    #[test]
    fn array_lit_unpacked_init() {
        // F42: `'{e0, e1, ...}` — array literal (assignment pattern unpacked)
        // di-emit `'{...}` (bukan concat `{...}`), untuk deklarasi ROM/LUT.
        let src = r#"
module m {
    in clk : bit
    out rom0 : logic[7:0]
    out rom3 : logic[7:0]
    sig rom : logic[8][4] = '{1, 2, 3, 4}
    comb {
        rom0 = rom[0]
        rom3 = rom[3]
    }
}
"#;
        let r = transpile(src, "m").expect("transpile array literal");
        assert!(
            r.sv.contains("[0:3] = '{1, 2, 3, 4};"),
            "emisi array init: {}",
            r.sv
        );
        // concat biasa tetap `{...}` tanpa quote
        let r2 = transpile(
            "module m2 {\n out y : logic[15:0]\n comb { y = {8'h01, 8'h02} } }",
            "m2",
        )
        .expect("concat tetap");
        assert!(r2.sv.contains("y = {8'h01, 8'h02};"), "concat: {}", r2.sv);
    }

    #[test]
    fn for_step_generate_and_behavioral() {
        // `for i in 0..N step 2` — increment `i = i + 2` di generate &
        // behavioral; tanpa step tetap `i = i + 1`.
        let src = r#"
module m {
    in clk : bit
    out acc : logic[7:0]
    sig a : logic[7:0]
    sig b : logic[7:0]
    sig c : logic[7:0]
    // generate dengan step
    for i in 0..8 step 2 {
        sig a_int : logic[7:0]
        comb { a = 1 }
    }
    // behavioral dengan step (hanya genap)
    comb {
        for j in 0..8 step 2 {
            b[j] = 1
        }
    }
    // behavioral tanpa step
    comb {
        for k in 0..4 {
            c[k] = 0
        }
    }
    comb {
        acc = a + b + c
    }
}
"#;
        let r = transpile(src, "m").expect("transpile for step");
        assert!(
            r.sv.contains("for (genvar i = 0; i < 8; i = i + 2) begin : gen_i"),
            "generate step: {}",
            r.sv
        );
        assert!(
            r.sv.contains("for (int j = 0; j < 8; j = j + 2) begin"),
            "behavioral step: {}",
            r.sv
        );
        assert!(
            r.sv.contains("for (int k = 0; k < 4; k = k + 1) begin"),
            "tanpa step default +1: {}",
            r.sv
        );
    }

    #[test]
    fn transpile_many_cross_file() {
        // F9: `types.mv` + `counter.mv` di-transpile bersama — package dari
        // file pertama terlihat oleh file kedua (konteks gabungan).
        let items = vec![
            (
                "package types_pkg {\n type Addr = logic[15:0]\n enum State { IDLE, RUN }\n}\nmodule types_dummy {\n in clk : bit\n}\n".to_string(),
                "types".to_string(),
            ),
            (
                "module counter {\n use types_pkg::*\n in clk, rst_n : bit\n out addr : Addr\n out st : State\n seq(clk, rst_n) {\n if (!rst_n) {\n addr <= '0\n st <= IDLE\n } else {\n addr <= addr + 1\n st <= RUN\n }\n }\n}\n".to_string(),
                "counter".to_string(),
            ),
        ];
        let results = transpile_many(&items).expect("transpile batch lintas-file");
        // counter.sv memakai tipe dari package (bukan typedef lokal)
        assert!(results[1].sv.contains("module counter"));
        assert!(results[1].sv.contains("import types_pkg::*;"));
        // types.svh berisi package types_pkg
        assert!(results[0].svh.contains("package types_pkg;"));
        assert!(results[0].svh.contains("typedef logic [15:0] Addr;"));
    }

    #[test]
    fn transpile_many_solo_still_errors() {
        // Satu file yang memakai tipe dari file lain (tanpa file definisinya)
        // tetap error E2005 — konsisten dengan perilaku per-file.
        let items = vec![(
            "module counter {\n use types_pkg::*\n in clk : bit\n out addr : Addr\n comb { addr = 1 }\n}\n".to_string(),
            "counter".to_string(),
        )];
        let (idx, e) = transpile_many(&items).unwrap_err();
        assert_eq!(idx, 0);
        assert!(e.msg.contains("E2005"), "msg: {}", e.msg);
    }

    #[test]
    fn transpile_package_svh() {
        let src = r#"
package pkt {
    type Addr = logic[15:0]
    enum State { IDLE, RUN }
}
module top {
    use pkt::*
    in clk : bit
    out a  : Addr
    out s  : State
}
"#;
        let r = transpile(src, "top").unwrap();
        assert!(r.svh.contains("package pkt;"));
        assert!(r.svh.contains("typedef logic [15:0] Addr;"));
        assert!(r.sv.contains("`include \"top.svh\""));
        assert!(r.sv.contains("import pkt::*;"));
    }

    // ── F43: `.mvh` (header Mivon HDL → `.svh` saja) ──

    #[test]
    fn mvh_header_transpiles_to_svh_only() {
        // `.mvh` valid (typedef + package + interface) → `.svh` lengkap
        // dgn include guard, `.sv` kosong, header komentar menyebut `.mvh`.
        let src = r#"
type Addr = logic[15:0]
package hdr_pkg {
    enum State { IDLE, RUN }
}
interface bus_if {
    in clk : bit
}
"#;
        let r = transpile_header(src, "defs").expect("transpile .mvh");
        assert!(r.svh.contains("`ifndef DEFS_SVH"), "guard: {}", r.svh);
        assert!(r.svh.contains("typedef logic [15:0] Addr;"));
        assert!(r.svh.contains("package hdr_pkg;"));
        assert!(r.svh.contains("interface bus_if;"));
        assert!(r.svh.contains("Sumber    : defs.mvh"), "header: {}", r.svh);
        assert!(r.svh.contains("mivon mgen defs.mvh"));
        assert!(r.sv.is_empty(), ".sv harus kosong: {}", r.sv);
    }

    #[test]
    fn mvh_rejects_module_with_position() {
        // E2008: konten fungsional di `.mvh` ditolak, berposisi line:col.
        let src = "type Addr = logic[7:0]\nmodule bad {\n in clk : bit\n}\n";
        let e = transpile_header(src, "defs").unwrap_err();
        assert!(e.msg.contains("E2008"), "msg: {}", e.msg);
        assert!(e.msg.contains("module 'bad'"), "msg: {}", e.msg);
        assert_eq!(e.line, 2, "posisi line nama module");
        assert!(e.col > 0);
    }

    #[test]
    fn mvh_rejects_func_class_task() {
        for (src, want) in [
            ("func f() -> int {\n    return 1\n}\n", "function 'f'"),
            ("task t() {\n    #1\n}\n", "task 't'"),
            ("class c {\n    field x : int\n}\n", "class 'c'"),
            ("program p {\n    in clk : bit\n}\n", "program 'p'"),
        ] {
            let e = transpile_header(src, "h").unwrap_err();
            assert!(e.msg.contains("E2008"), "src {src:?}: {}", e.msg);
            assert!(e.msg.contains(want), "src {src:?}: {}", e.msg);
        }
    }

    #[test]
    fn mvh_no_check_still_validates_header() {
        // `--no-check` melewatkan type-check TAPI kontrak header tetap (E2008).
        let src = "module m {\n in clk : bit\n}\n";
        let e = transpile_header_no_check(src, "h").unwrap_err();
        assert!(e.msg.contains("E2008"), "msg: {}", e.msg);
        // Type-check memang dilewati: sumber dgn tipe tak dikenal lolos.
        let r = transpile_header_no_check("type A = Nope[3]\n", "h");
        assert!(r.is_ok(), "no-check harus lewati E2005: {:?}", r.err());
    }

    #[test]
    fn mvh_batch_mixed_with_mv() {
        // Batch gabungan: `defs.mvh` (header) + `counter.mv` (desain) —
        // package dari file header terlihat oleh desain (konteks F9),
        // flag `header` menghasilkan output sejajar per item.
        let items = vec![
            MvItem::header(
                "package hdr_pkg {\n type Addr = logic[15:0]\n}\n",
                "defs",
            ),
            MvItem::new(
                "module counter {\n use hdr_pkg::*\n in clk : bit\n out a : Addr\n comb { a = 0 }\n}\n",
                "counter",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch .mvh+.mv");
        assert!(results[0].svh.contains("package hdr_pkg;"));
        assert!(results[0].sv.is_empty(), ".mvh tanpa .sv");
        assert!(results[0].svh.contains("defs.mvh"));
        assert!(results[1].sv.contains("module counter"));
        assert!(results[1].sv.contains("import hdr_pkg::*;"));
        assert!(results[1].sv.contains("Sumber    : counter.mv"));
    }

    #[test]
    fn mvh_batch_error_carries_index() {
        // E2008 di batch → indeks item asal + posisi.
        let items = vec![
            MvItem::new("module ok {\n in clk : bit\n}\n", "ok"),
            MvItem::header("module bad {\n in clk : bit\n}\n", "bad"),
        ];
        let (idx, e) = transpile_many_items(&items).unwrap_err();
        assert_eq!(idx, 1);
        assert!(e.msg.contains("E2008"), "msg: {}", e.msg);
    }

    #[test]
    fn mv_legacy_batch_api_still_works() {
        // API lama `transpile_many((src, base))` tetap berfungsi (semua .mv).
        let items = vec![(
            "module m {\n in clk : bit\n out y : bit\n comb { y = 1 }\n}\n".to_string(),
            "m".to_string(),
        )];
        let results = transpile_many(&items).expect("legacy batch");
        assert!(results[0].sv.contains("module m"));
        assert!(results[0].sv.contains("Sumber    : m.mv"));
    }

    #[test]
    fn f77_cross_file_include_in_sv() {
        // F77: file yang memakai package file LAIN mendapat
        // `` `include "<base>.svh" `` supaya output mandiri di tool EDA.
        let items = vec![
            MvItem::new(
                "package types_pkg {\n type Addr = logic[15:0]\n}\nmodule types_dummy {\n in clk : bit\n}\n",
                "types",
            ),
            MvItem::new(
                "module counter {\n use types_pkg::*\n in clk : bit\n out addr : Addr\n comb { addr = 0 }\n}\n",
                "counter",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch F77");
        assert!(
            results[1].sv.contains("`include \"types.svh\""),
            "counter.sv harus include types.svh: {}",
            results[1].sv
        );
        // Pemilik definisi hanya include .svh-nya sendiri (perilaku lama),
        // bukan file lain.
        assert!(
            !results[0].sv.contains("`include \"counter.svh\""),
            "types.sv tak boleh include counter.svh: {}",
            results[0].sv
        );
    }

    #[test]
    fn f77_no_include_without_cross_ref() {
        // Tanpa referensi lintas-file → tidak ada include tambahan
        // (output lama tak berubah).
        let items = vec![
            MvItem::new(
                "module a {\n in clk : bit\n out y : bit\n comb { y = 1 }\n}\n",
                "a",
            ),
            MvItem::new(
                "module b {\n in clk : bit\n out y : bit\n comb { y = 0 }\n}\n",
                "b",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch tanpa cross-ref");
        assert!(
            !results[0].sv.contains("`include"),
            "a.sv: {}",
            results[0].sv
        );
        assert!(
            !results[1].sv.contains("`include"),
            "b.sv: {}",
            results[1].sv
        );
    }

    #[test]
    fn f77_interface_typedef_cross_ref() {
        // Referensi via tipe port interface & typedef scoped `pkg::T`
        // juga memicu include.
        let items = vec![
            MvItem::new(
                "package p {\n type W = logic[7:0]\n}\ninterface bus_if {\n in clk : bit\n}\nmodule d1 {\n in clk : bit\n}\n",
                "defs",
            ),
            MvItem::new(
                "module dut {\n use p::*\n in b : bus_if\n out y : p::W\n comb { y = 0 }\n}\n",
                "dut",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch iface/typedef");
        assert!(
            results[1].sv.contains("`include \"defs.svh\""),
            "dut.sv: {}",
            results[1].sv
        );
    }

    #[test]
    fn f77r1_scoped_expr_value_triggers_include() {
        // Follow-up review: `other_pkg::RED` sebagai NILAI (bukan tipe) valid
        // tanpa `use` (check E2001 hanya menuntut package dikenal) — walk
        // ekspresi wajib memicunya, bukan hanya walk tipe.
        let items = vec![
            MvItem::new(
                "package epkg {\n enum E { RED, GREEN }\n}\nmodule d1 {\n in clk : bit\n}\n",
                "edefs",
            ),
            MvItem::new(
                "module user {\n in clk : bit\n out y : bit\n sig s : bit\n comb { s = epkg::RED == 1 }\n assign y = s\n}\n",
                "user",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch scoped-expr");
        assert!(
            results[1].sv.contains("`include \"edefs.svh\""),
            "user.sv: {}",
            results[1].sv
        );
    }

    #[test]
    fn f77r2_local_typedef_shadows_external() {
        // Follow-up review: typedef LOKAL module menang atas nama file-level
        // file lain — tidak ada include palsu.
        let items = vec![
            MvItem::new("type State = logic[1:0]\nmodule d1 {\n in clk : bit\n}\n", "ext"),
            MvItem::new(
                "module m {\n type State = logic[3:0]\n in clk : bit\n out s : State\n comb { s = 0 }\n}\n",
                "m",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch local-shadow");
        assert!(
            !results[1].sv.contains("`include \"ext.svh\""),
            "typedef lokal menang, tanpa include: {}",
            results[1].sv
        );
    }

    #[test]
    fn f77r3_func_body_in_generate_walked() {
        // Follow-up review: body func/task DI DALAM generate ikut di-walk —
        // referensi scoped di sana memicu include.
        let items = vec![
            MvItem::new(
                "package gp {\n const K = 3\n}\nmodule d1 {\n in clk : bit\n}\n",
                "gdefs",
            ),
            MvItem::new(
                "module m {\n in clk : bit\n for i in 0..2 {\n func h() -> int {\n var v : int = gp::K\n return v\n }\n }\n}\n",
                "m",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch gen-func");
        assert!(
            results[1].sv.contains("`include \"gdefs.svh\""),
            "m.sv: {}",
            results[1].sv
        );
    }

    #[test]
    fn f77r4_call_init_bound_defaultarg_walked() {
        // Follow-up review putaran 2: referensi package di posisi ekspresi
        // non-tipe — callee `q::f()`, init `= q::K`, bound `logic[q::W-1:0]`,
        // default-arg `= q::K` — semuanya memicu include.
        let items = vec![
            MvItem::new(
                "package q {\n const K = 2\n const W = 8\n}\nfunc f() -> int {\n return 1\n}\nmodule d1 {\n in clk : bit\n}\n",
                "qdefs",
            ),
            MvItem::new(
                "module m {\n in clk : bit\n out y : logic[q::W-1:0]\n sig s : logic[7:0] = q::K\n comb { y = q::f() + s }\n}\n",
                "m",
            ),
            MvItem::new(
                "module n {\n in clk : bit\n func h(x : int = q::K) -> int {\n return x\n }\n comb { }\n}\n",
                "n",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch expr-refs");
        assert!(
            results[1].sv.contains("`include \"qdefs.svh\""),
            "m.sv: {}",
            results[1].sv
        );
        assert!(
            results[2].sv.contains("`include \"qdefs.svh\""),
            "n.sv: {}",
            results[2].sv
        );
    }

    #[test]
    fn f77r5_class_constraint_walked() {
        // Review F77 putaran 2: `constraint c { seed < p::MAX }` membawa
        // referensi package — wajib memicu include.
        let items = vec![
            MvItem::new("package p {\n const MAX = 200\n}\nmodule d1 {\n in clk : bit\n}\n", "pdefs"),
            MvItem::new(
                "class my_item {\n field seed : int\n constraint c { seed < p::MAX }\n}\nmodule m {\n in clk : bit\n}\n",
                "m",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch constraint");
        assert!(
            results[1].sv.contains("`include \"pdefs.svh\""),
            "m.sv: {}",
            results[1].sv
        );
    }

    #[test]
    fn f78_bind_conns_walked_for_includes() {
        // F78 + F77: koneksi `bind` dengan referensi scoped (`q::W`) ikut
        // di-walk — memicu include pemiliknya.
        let items = vec![
            MvItem::new(
                "package q {\n type W = logic[7:0]\n}\nmodule chk {\n in clk : bit\n in v : W\n}\nmodule d1 {\n in clk : bit\n}\n",
                "qdefs",
            ),
            MvItem::new(
                "module tb {\n use q::*\n sig clk : bit\n sig v : W\n inst chk u (.clk, .v)\n bind u chk ub (.clk, .v(v))\n}\n",
                "tb",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch bind");
        assert!(
            results[1].sv.contains("bind u chk ub ("),
            "bind: {}",
            results[1].sv
        );
        assert!(
            results[1].sv.contains("`include \"qdefs.svh\""),
            "tb.sv: {}",
            results[1].sv
        );
    }

    #[test]
    fn f81_covergroup_scoped_refs_walked() {
        // F81 + F77: coverpoint/bins dengan referensi scoped (`q::W`,
        // `q::HI`) ikut di-walk — memicu include pemiliknya.
        let items = vec![
            MvItem::new(
                "package q {\n type W = logic[7:0]\n const HI = 10\n}\nmodule d1 {\n in clk : bit\n}\n",
                "qdefs",
            ),
            MvItem::new(
                "module tb {\n use q::*\n sig clk : bit\n sig x : W\n covergroup cg @(posedge clk) {\n coverpoint x {\n bins hi = {q::HI}\n }\n }\n}\n",
                "tb",
            ),
        ];
        let results = transpile_many_items(&items).expect("batch covergroup");
        assert!(
            results[1].sv.contains("`include \"qdefs.svh\""),
            "tb.sv: {}",
            results[1].sv
        );
    }

    #[test]
    fn transpile_package_func_task() {
        // E2E: package func/task di-transpile ke .svh dengan function/task SV.
        let src = r#"
package utils_pkg {
    const MAX = 16

    func clog2(x : int) -> int {
        var r : int = 0
        var n : int = x - 1
        while (n > 0) {
            r = r + 1
            n = n >> 1
        }
        return r
    }

    task send(data : logic[7:0], out ok : bit) {
        #10
        ok = 1
    }
}
"#;
        let r = transpile(src, "utils_pkg").expect("transpile package func/task");
        assert!(
            r.svh.contains("package utils_pkg;"),
            "svh package: {}",
            r.svh
        );
        assert!(
            r.svh.contains("function int clog2(input int x);"),
            "svh function: {}",
            r.svh
        );
        assert!(r.svh.contains("endfunction"), "svh endfunction: {}", r.svh);
        assert!(
            r.svh
                .contains("task send(inout logic [7:0] data, output bit ok);"),
            "svh task: {}",
            r.svh
        );
        assert!(r.svh.contains("endtask"), "svh endtask: {}", r.svh);
        assert!(r.svh.contains("endpackage"), "svh endpackage: {}", r.svh);
        assert!(r.sv.is_empty(), "sv harus kosong: {}", r.sv);
    }

    #[test]
    fn transpile_package_func_task_with_module() {
        // E2E: package func dipanggil dari module — .sv include .svh + import.
        let src = r#"
package utils_pkg {
    func clog2(x : int) -> int {
        var r : int = 0
        var n : int = x - 1
        while (n > 0) {
            r = r + 1
            n = n >> 1
        }
        return r
    }
}

module m {
    use utils_pkg::*
    out y : logic[7:0]
    comb {
        y = clog2(8)
    }
}
"#;
        let r = transpile(src, "m").expect("transpile package func + module");
        assert!(
            r.svh.contains("function int clog2(input int x);"),
            "svh function: {}",
            r.svh
        );
        assert!(r.sv.contains("`include \"m.svh\""), "sv include: {}", r.sv);
        assert!(r.sv.contains("import utils_pkg::*;"), "sv import: {}", r.sv);
        assert!(r.sv.contains("module m"), "sv module: {}", r.sv);
        assert!(r.sv.contains("always_comb"), "sv comb: {}", r.sv);
    }

    #[test]
    fn transpile_package_use_star() {
        // E2E: package `use base_pkg::*` → .svh berisi `import base_pkg::*;`.
        let src = r#"
package base_pkg {
    func clog2(x : int) -> int {
        return 0
    }
}
package user_pkg {
    use base_pkg::*
    func use_it(x : int) -> int {
        return clog2(x)
    }
}
"#;
        let r = transpile(src, "user_pkg").expect("transpile package use *");
        assert!(
            r.svh.contains("import base_pkg::*;"),
            "svh import star: {}",
            r.svh
        );
        assert!(
            r.svh.contains("function int clog2(input int x);"),
            "svh imported func: {}",
            r.svh
        );
        assert!(
            r.svh.contains("function int use_it(input int x);"),
            "svh own func: {}",
            r.svh
        );
    }

    #[test]
    fn transpile_package_use_item() {
        // E2E: package `use base_pkg::clog2` → .svh berisi `import base_pkg::clog2;`.
        let src = r#"
package base_pkg {
    func clog2(x : int) -> int {
        return 0
    }
}
package user_pkg {
    use base_pkg::clog2
    func use_it(x : int) -> int {
        return clog2(x)
    }
}
"#;
        let r = transpile(src, "user_pkg").expect("transpile package use item");
        assert!(
            r.svh.contains("import base_pkg::clog2;"),
            "svh import item: {}",
            r.svh
        );
        assert!(
            r.svh.contains("function int use_it(input int x);"),
            "svh own func: {}",
            r.svh
        );
    }

    // ── E2E integration tests: file .mv nyata → output .sv/.svh valid ──
    // Setiap contoh di examples/mv/ harus transpile tanpa error dan menghasilkan
    // output yang sama dengan golden file *.sv / *.svh.

    fn read_example(base: &str) -> String {
        let path = format!("{}/../../examples/mv/{base}.mv", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("example {path} tidak ditemukan"))
    }

    fn read_golden(base: &str) -> Option<String> {
        let path = format!("{}/../../examples/mv/{base}.sv", env!("CARGO_MANIFEST_DIR"));
        std::fs::read_to_string(&path).ok()
    }

    #[test]
    fn e2e_transpile_all_examples_produce_valid_sv() {
        // Semua .mv di examples/mv/ (kecuali subdirektori negative/)
        // harus transpile tanpa error.
        let examples: Vec<&str> = vec![
            "always_latch",
            "array_item_field",
            "array_lit",
            "array_methods",
            "assume_demo",
            "axi_interface",
            "bind_check",
            "case_inside",
            "case_qualifiers",
            "cast",
            "cast_queue",
            "chained_methods",
            "class_model",
            "compound",
            "counter",
            "cover_demo",
            "cover",
            "disable_label",
            "dowhile",
            "dsl_demo",
            "escape_hatch",
            "features_new",
            "fib",
            "force_release",
            "fork_ctrl",
            "forkjoin",
            "for_step",
            "func_local",
            "gen_case",
            "logic_chain",
            "multidim",
            "nets",
            "param_counter",
            "prefix_incdec",
            "queue",
            "queue_slice",
            "queue_typedef",
            "string_methods",
            "string_mutate",
            "struct_field_width",
            "sva_demo",
            "tb_counter",
            "traffic",
            "type_param",
            "unique_if",
            "wait_example",
            "wire_assign",
        ];
        for base in &examples {
            let src = read_example(base);
            let r =
                transpile(&src, base).unwrap_or_else(|e| panic!("{base}: transpile gagal: {e}"));
            // Harus punya module/program/class (bukan hanya definisi-only)
            assert!(
                !r.sv.is_empty() || !r.svh.is_empty(),
                "{base}: output kosong (sv dan svh)"
            );
            // .sv harus berisi `module`/`program`/`class` bila ada konten
            if !r.sv.is_empty() {
                assert!(
                    r.sv.contains("module ")
                        || r.sv.contains("program ")
                        || r.sv.contains("class "),
                    "{base}: .sv tak berisi construct utama: {}",
                    r.sv
                );
            }
        }
    }

    #[test]
    fn e2e_golden_match_all_examples() {
        // Output transpile harus byte-identik dengan golden *.sv.
        let examples: Vec<&str> = vec![
            "array_methods",
            "counter",
            "traffic",
            "sva_demo",
            "queue",
            "fib",
            "class_model",
            "cast",
        ];
        for base in &examples {
            let src = read_example(base);
            let r =
                transpile(&src, base).unwrap_or_else(|e| panic!("{base}: transpile gagal: {e}"));
            if let Some(golden) = read_golden(base) {
                assert_eq!(
                    r.sv, golden,
                    "{base}: .sv tidak match golden — jalankan `mivon gen examples/mv/{base}.mv --stdout > examples/mv/{base}.sv`"
                );
            }
        }
    }

    #[test]
    fn e2e_traffic_fsm_output_structure() {
        // traffic.mv → struktur FSM yang benar (state enum, seq+comb).
        let src = read_example("traffic");
        let r = transpile(&src, "traffic").expect("traffic transpile");
        assert!(r.sv.contains("always_ff"), "traffic: seq → always_ff");
        assert!(r.sv.contains("always_comb"), "traffic: comb → always_comb");
        assert!(r.sv.contains("case (state)"), "traffic: case state");
        assert!(
            r.svh.contains("package traffic_pkg"),
            "traffic: package di svh"
        );
        assert!(
            r.sv.contains("import traffic_pkg::*;"),
            "traffic: import di scope file"
        );
    }

    #[test]
    fn e2e_counter_output_structure() {
        // counter.mv → parameter module dengan reset dan enable.
        let src = read_example("counter");
        let r = transpile(&src, "counter").expect("counter transpile");
        assert!(r.sv.contains("parameter WIDTH = 8"), "counter: param WIDTH");
        assert!(r.sv.contains("parameter MOD = 100"), "counter: param MOD");
        assert!(
            r.sv.contains("always_ff @(posedge clk or negedge rst_n)"),
            "counter: reset async"
        );
        assert!(
            r.svh.contains("package counter_pkg"),
            "counter: package di svh"
        );
    }

    #[test]
    fn e2e_mvh_batch_includes_sv() {
        // F43: `.mvh` → hanya `.svh`, tidak ada `.sv`.
        let src = "type Addr = logic[15:0]\npackage hdr {\n enum St { A, B }\n}\n";
        let r = transpile_header(src, "hdr").expect("mvh transpile");
        assert!(r.svh.contains("package hdr;"));
        assert!(r.sv.is_empty(), "mvh: .sv harus kosong");
    }

    #[test]
    fn e2e_no_check_still_parses() {
        // `--no-check` masih melakukan parse + codegen (lewati type-check).
        let src = "module m {\n in clk : bit\n out y : UnknownType\n comb { y = 1 }\n}\n";
        let r = transpile_no_check(src, "m").expect("no-check transpile");
        assert!(r.sv.contains("module m"));
        assert!(
            r.sv.contains("UnknownType"),
            "no-check: tipe tak dikenal tetap di-emit"
        );
    }

    // ── E2E test untuk fitur constraint lanjutan (F12) ──
    // inside / dist / solve tidak ada contoh .mv terpisah di examples/mv/,
    // jadi uji langsung lewat transpile.

    #[test]
    fn e2e_constraint_inside_dist_solve() {
        // F12: constraint dengan inside, dist, dan solve.
        let src = r#"
class my_item {
    field addr : int
    field data : int
    constraint c {
        addr inside {[1:10], 20, 30},
        data dist { 0 := 1, [1:5] :/ 9 },
        if (addr == 1) { data > 5 } else { data < 100 },
        solve addr before data
    }
}
"#;
        let r = transpile(src, "my_item").expect("constraint transpile");
        assert!(r.sv.contains("class my_item"), "sv: {}", r.sv);
        assert!(r.sv.contains("constraint c"), "sv: {}", r.sv);
        assert!(r.sv.contains("inside"), "sv: {}", r.sv);
        assert!(r.sv.contains("dist"), "sv: {}", r.sv);
        assert!(r.sv.contains("solve addr before data"), "sv: {}", r.sv);
        assert!(r.sv.contains("endclass"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_constraint_inside_range() {
        // F12: inside dengan range [lo:hi] dan nilai tunggal.
        let src = r#"
class item {
    field x : int
    constraint c { x inside {[0:15], 100} }
}
"#;
        let r = transpile(src, "item").expect("constraint inside transpile");
        assert!(r.sv.contains("inside"), "sv: {}", r.sv);
        assert!(r.sv.contains("endclass"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_constraint_dist_weighted() {
        // F12: dist dengan bobot := dan :/.
        let src = r#"
class item {
    field x : int
    constraint c { x dist { 0 := 10, [1:5] :/ 50 } }
}
"#;
        let r = transpile(src, "item").expect("constraint dist transpile");
        assert!(r.sv.contains("dist"), "sv: {}", r.sv);
        assert!(r.sv.contains(":="), "sv: {}", r.sv);
        assert!(r.sv.contains(":/"), "sv: {}", r.sv);
        assert!(r.sv.contains("endclass"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_constraint_solve_order() {
        // F12: solve var before a, b.
        let src = r#"
class item {
    field a : int
    field b : int
    constraint c { solve a before b }
}
"#;
        let r = transpile(src, "item").expect("constraint solve transpile");
        assert!(r.sv.contains("solve a before b"), "sv: {}", r.sv);
        assert!(r.sv.contains("endclass"), "sv: {}", r.sv);
    }

    // ── E2E test untuk SVA sequence/property declarations (F85) ──
    // sva_demo.mv sudah ada di examples/mv/ dan dicakup e2e_golden_match_all_examples,
    // tapi tambah test langsung untuk structured assertions.

    #[test]
    fn e2e_sva_structured_assertion() {
        // F85: assert property (prop) [action] [else action] dengan SvaPropExpr terstruktur.
        let src = r#"
module m {
    in clk : bit
    in req : bit
    in ack : bit
    property p = req |-> ##[1:5] ack;
    assert property (p) $info("ok") else $error("fail")
}
"#;
        let r = transpile(src, "m").expect("sva structured assertion transpile");
        assert!(r.sv.contains("property p"), "sv: {}", r.sv);
        assert!(r.sv.contains("assert property"), "sv: {}", r.sv);
        assert!(r.sv.contains("endmodule"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_sva_sequence_declaration() {
        // F85: sequence declaration.
        let src = r#"
module m {
    in clk : bit
    in req : bit
    in ack : bit
    sequence s = req ##1 ack;
    assert property (s) $info("ok") else $error("fail")
}
"#;
        let r = transpile(src, "m").expect("sva sequence transpile");
        assert!(r.sv.contains("sequence s"), "sv: {}", r.sv);
        assert!(r.sv.contains("##[1]"), "sv: {}", r.sv);
        assert!(r.sv.contains("endmodule"), "sv: {}", r.sv);
    }

    // ── E2E test untuk StructLit (F50: struct assignment pattern) ──
    // Dokumen mengklaim `'{field: value, ...}` didukung, tetapi parser
    // sebelumnya hanya menerima positional `'{e0, e1, ...}`.

    #[test]
    fn e2e_struct_lit_named() {
        // F50: named struct assignment pattern `'{field: value, ...}`.
        let src = r#"
package spkg {
    packed struct Point {
        x : logic[7:0]
        y : logic[7:0]
    }
}
module m {
    use spkg::*
    in  clk, rst_n : bit
    out p : Point
    reg p : Point
    seq(clk, rst_n) {
        if (!rst_n) {
            p <= '{x: 0, y: 0}
        } else {
            p <= '{x: 0, y: 0}
        }
    }
}
"#;
        let r = transpile(src, "m").expect("struct lit named transpile");
        assert!(r.sv.contains("'{x: 0, y: 0}"), "struct lit named: {}", r.sv);
    }

    #[test]
    fn e2e_struct_lit_mixed_expr() {
        // F50: struct lit dengan ekspresi sebagai nilai field.
        let src = r#"
package spkg2 {
    packed struct Point {
        x : logic[7:0]
        y : logic[7:0]
    }
}
module m2 {
    use spkg2::*
    in  clk, rst_n : bit
    out p : Point
    reg p : Point
    seq(clk, rst_n) {
        if (!rst_n) {
            p <= '{x: 0, y: 0}
        } else {
            p <= '{x: p.x + 1, y: p.y + 1}
        }
    }
}
"#;
        let r = transpile(src, "m2").expect("struct lit mixed expr transpile");
        assert!(
            r.sv.contains("'{x: p.x + 1, y: p.y + 1}"),
            "struct lit mixed expr: {}",
            r.sv
        );
    }

    #[test]
    fn e2e_struct_lit_positional_still_works() {
        // ArrayLit positional tetap berfungsi (tidak regresi).
        let src = r#"
module m3 {
    out rom : logic[8][4]
    sig rom : logic[8][4] = '{1, 2, 3, 4}
}
"#;
        let r = transpile(src, "m3").expect("array lit positional transpile");
        assert!(
            r.sv.contains("'{1, 2, 3, 4}"),
            "array lit positional: {}",
            r.sv
        );
    }

    // ── E2E test untuk fitur yang diverifikasi lewat demo .mv ──
    // Setiap test memverifikasi bahwa fitur yang ditemukan melalui demo
    // .mv dapat di-transpile tanpa error dan menghasilkan output SV yang benar.

    #[test]
    fn e2e_packed_union() {
        // Packed union (F50) — didukung setelah perbaikan parser.
        let src = r#"
package upkg {
    packed union U32 {
        word : logic[31:0]
        bytes : logic[7:0][4]
    }
}
module m {
    use upkg::*
    in  clk, rst_n : bit
    out u : U32
    reg u : U32
    seq(clk, rst_n) {
        if (!rst_n) {
            u.word <= '0
        } else {
            u.word <= 32'hDEADBEEF
        }
    }
}
"#;
        let r = transpile(src, "m").expect("packed union transpile");
        // Package definition di .svh, penggunaan tipe di .sv
        assert!(r.svh.contains("union"), "svh: {}", r.svh);
        assert!(r.sv.contains("U32"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_fork_join() {
        // Fork/join (F45) — concurrent execution di initial block.
        let src = r#"
module m {
    reg a : logic[7:0] = 0
    reg b : logic[7:0] = 0
    reg done : bit = 0
    initial {
        fork {
            #10
            a = 8'h10
        } {
            #20
            b = 8'h20
        } join_none
        done = 1
        $finish
    }
}
"#;
        let r = transpile(src, "m").expect("fork join transpile");
        assert!(r.sv.contains("fork"), "sv: {}", r.sv);
        assert!(r.sv.contains("join_none"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_interface_port_type() {
        // Interface sebagai tipe port (F26/F27/F28).
        let src = r#"
interface iface {
    sig clk : bit
    sig awvalid : bit
    sig awready : bit
    modport master {
        out awvalid
        in  awready
    }
}
module m {
    in  clk : bit
    out awready : bit
    in  if_master : iface
    seq(clk) {
        if (if_master.awvalid) {
            awready <= 1
        }
    }
    comb {
        if_master.awready = awready
    }
}
"#;
        let r = transpile(src, "m").expect("interface port transpile");
        assert!(r.sv.contains("iface"), "sv: {}", r.sv);
        assert!(r.svh.contains("modport"), "svh: {}", r.svh);
    }

    #[test]
    fn e2e_generate_for() {
        // Generate for loop (F79) — menggunakan sinyal terpisah untuk
        // output generate agar tidak bentrok dgn driver utama (E3001).
        let src = r#"
module m #(N = 4) {
    in  clk, rst_n : bit
    in  d : bit
    out q : logic[N-1:0]
    out q_gen : logic[N-1:0]
    reg q : logic[N-1:0]
    reg q_gen_r : logic[N-1:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            q <= '0
        } else {
            q[0] <= d
        }
    }
    for i in 1..N {
        seq(clk, rst_n) {
            if (!rst_n) {
                q_gen_r[i] <= 0
            } else {
                q_gen_r[i] <= q[i-1]
            }
        }
    }
    comb {
        q_gen = q_gen_r
    }
}
"#;
        let r = transpile(src, "m").expect("generate for transpile");
        assert!(r.sv.contains("generate"), "sv: {}", r.sv);
        assert!(r.sv.contains("genvar"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_covergroup() {
        // Cover group (F81).
        let src = r#"
module m {
    in  clk : bit
    in  x   : logic[7:0]
    covergroup cg @(posedge clk) {
        coverpoint x {
            bins lo = {0, 1}
            bins hi = {[2:10]}
        }
    }
}
"#;
        let r = transpile(src, "m").expect("covergroup transpile");
        assert!(r.sv.contains("covergroup"), "sv: {}", r.sv);
        assert!(r.sv.contains("coverpoint"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_queue_methods() {
        // Queue methods (F40) — push_back, pop_front, size, exists.
        let src = r#"
package qpkg {
    type Q = logic[7:0][$]
}
module m {
    use qpkg::*
    in  clk, rst_n : bit
    out q_out : Q
    reg q : Q = '0
    reg q_out_r : Q
    seq(clk, rst_n) {
        if (!rst_n) {
            q <= '0
        } else {
            q.push_back(8'h10)
            q.push_front(8'h05)
            q.pop_back()
            q_out_r <= q
        }
    }
    comb {
        q_out = q_out_r
    }
}
"#;
        let r = transpile(src, "m").expect("queue methods transpile");
        assert!(r.sv.contains("push_back"), "sv: {}", r.sv);
        assert!(r.sv.contains("push_front"), "sv: {}", r.sv);
        assert!(r.sv.contains("pop_back"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_array_methods_with_clause() {
        // Array manipulation methods with `with` clause (F41).
        let src = r#"
package apkg {
    type Arr = logic[7:0][8]
}
module m {
    use apkg::*
    in  clk, rst_n : bit
    out sum_r : logic[7:0]
    reg arr : Arr = '{10, 20, 30, 40, 50, 60, 70, 80}
    reg sum_r_r : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            sum_r_r <= 0
        } else {
            sum_r_r <= arr.sum() with (item * 2)
        }
    }
    comb {
        sum_r = sum_r_r
    }
}
"#;
        let r = transpile(src, "m").expect("array methods with transpile");
        assert!(r.sv.contains("sum()"), "sv: {}", r.sv);
        assert!(r.sv.contains("with"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_sva_property() {
        // SVA sequence/property declaration (F85).
        let src = r#"
module m {
    in  clk : bit
    in  req : bit
    in  ack : bit
    sequence s = req ##1 ack;
    property p = req |-> ##[1:5] ack;
    assert property (p) $info("ok") else $error("fail")
}
"#;
        let r = transpile(src, "m").expect("sva property transpile");
        assert!(r.sv.contains("sequence s"), "sv: {}", r.sv);
        assert!(r.sv.contains("property p"), "sv: {}", r.sv);
        assert!(r.sv.contains("assert property"), "sv: {}", r.sv);
    }

    #[test]
    fn e2e_sysfunc_specify() {
        // System functions + specify timing checks (F82).
        let src = r#"
module m {
    in  clk : bit
    in  data_in : logic[7:0]
    out data_out : logic[7:0]
    reg data_out : logic[7:0]
    specify {
        specparam t_setup = 2
        setup(data_in, posedge clk, t_setup)
    }
    seq(clk) {
        data_out <= data_in
    }
}
"#;
        let r = transpile(src, "m").expect("specify transpile");
        assert!(r.sv.contains("specify"), "sv: {}", r.sv);
        assert!(r.sv.contains("specparam"), "sv: {}", r.sv);
    }

    // ── E2E test untuk fitur tambahan dari demo .mv ──
    // F56: tipe real, string.
    #[test]
    fn e2e_realtime_types() {
        let src = r#"
package rtspkg {
    const DELAY_NS = 10
    const PI = 3.14159
}
module m {
    use rtspkg::*
    in  clk : bit
    in  trig : bit
    out val_r : real
    out val_t : logic[63:0]
    out val_s : string
    reg val_r_r : real
    reg val_t_r : logic[63:0]
    reg val_s_r : string
    seq(clk) {
        if (trig) {
            val_r_r <= 3.14
            val_t_r <= 64'd10
            val_s_r <= "hello"
        }
    }
    comb {
        val_r = val_r_r
        val_t = val_t_r
        val_s = val_s_r
    }
}
"#;
        let r = transpile(src, "m").expect("realtime transpile");
        assert!(r.sv.contains("real"), "sv: {}", r.sv);
        assert!(r.sv.contains("\"hello\""), "sv: {}", r.sv);
    }

    // F7: class inheritance.
    #[test]
    fn e2e_class_inheritance() {
        let src = r#"
class base_item {
    field id : logic[7:0]
    func set_id(v : logic[7:0]) { id = v }
    func get_id() -> logic[7:0] { return id }
}
class derived_item extends base_item {
    field prio : logic[1:0]
    func new() { super.new() }
    func set_priority(p : logic[1:0]) { prio = p }
}
module m {
    in  clk, rst_n : bit
    out item_id : logic[7:0]
    reg item : derived_item
    reg item_id_r : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            item.id <= 0
            item_id_r <= 0
        } else {
            item.set_id(8'h42)
            item_id_r <= item.get_id()
        }
    }
    comb {
        item_id = item_id_r
    }
}
"#;
        let r = transpile(src, "m").expect("class inherit transpile");
        assert!(r.sv.contains("derived_item"), "sv: {}", r.sv);
        assert!(r.sv.contains("base_item"), "sv: {}", r.sv);
    }

    // F46: force / release.
    #[test]
    fn e2e_force_release() {
        let src = r#"
module m {
    in  clk : bit
    in  d : bit
    out q : bit
    reg q : bit = '0
    initial {
        #10
        force q = 1
        #20
        release q
        #30
        $finish
    }
    seq(clk) {
        q <= d
    }
}
"#;
        let r = transpile(src, "m").expect("force release transpile");
        assert!(r.sv.contains("force"), "sv: {}", r.sv);
        assert!(r.sv.contains("release"), "sv: {}", r.sv);
    }

    // F79: case di dalam seq (behavioral case, generate case di docs 6.8.1).
    #[test]
    fn e2e_generate_case() {
        let src = r#"
module m #(SEL = 1) {
    in  clk : bit
    in  rst_n : bit
    in  d : logic[7:0]
    out y : logic[7:0]
    reg y : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            y <= '0
        } else {
            case (SEL) {
                0: { y <= d }
                1, 2: { y <= d + 1 }
                default: { y <= 8'd99 }
            }
        }
    }
}
"#;
        let r = transpile(src, "m").expect("generate case transpile");
        assert!(r.sv.contains("case"), "sv: {}", r.sv);
        assert!(r.sv.contains("default"), "sv: {}", r.sv);
    }

    // Multi-dimensional array.
    #[test]
    fn e2e_md_array() {
        let src = r#"
package mdpkg {
    type Mat = logic[7:0][4][4]
}
module m {
    use mdpkg::*
    in  clk, rst_n : bit
    out sum_r : logic[7:0]
    reg mat : Mat = '{'{1,2,3,4},'{5,6,7,8},'{9,10,11,12},'{13,14,15,16}}
    reg sum_r_r : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            sum_r_r <= 0
        } else {
            sum_r_r <= mat[0][0] + mat[1][1] + mat[2][2] + mat[3][3]
        }
    }
    comb {
        sum_r = sum_r_r
    }
}
"#;
        let r = transpile(src, "m").expect("md array transpile");
        assert!(r.sv.contains("mat[0][0]"), "sv: {}", r.sv);
        assert!(r.sv.contains("mat[3][3]"), "sv: {}", r.sv);
    }

    // Nested struct.
    #[test]
    fn e2e_nested_struct() {
        let src = r#"
package nspkg {
    packed struct Point {
        x : logic[7:0]
        y : logic[7:0]
    }
    packed struct Rect {
        tl : Point
        br : Point
    }
}
module m {
    use nspkg::*
    in  clk, rst_n : bit
    out rect_out : Rect
    reg rect : Rect
    seq(clk, rst_n) {
        if (!rst_n) {
            rect <= '{tl: '{x: 0, y: 0}, br: '{x: 10, y: 10}}
        } else {
            rect.tl.x <= rect.tl.x + 1
            rect.tl.y <= rect.tl.y + 1
            rect.br.x <= rect.br.x + 1
            rect.br.y <= rect.br.y + 1
        }
    }
    comb {
        rect_out = rect
    }
}
"#;
        let r = transpile(src, "m").expect("nested struct transpile");
        assert!(r.svh.contains("struct packed"), "svh: {}", r.svh);
        assert!(r.sv.contains("rect.tl.x"), "sv: {}", r.sv);
    }

    // F12 constraint with inside/dist/solve in UVM-style class.
    #[test]
    fn e2e_uvm_constraint() {
        let src = r#"
class uvm_object {
    func new(name : string) {}
}
class my_seq_item extends uvm_object {
    rand field addr : logic[7:0]
    constraint c_addr { addr inside {[1:10], 20, 30} }
    func new(name : string) {
        super.new(name)
    }
}
module m {
    in  clk, rst_n : bit
    out item_addr : logic[7:0]
    reg item : my_seq_item
    reg item_addr_r : logic[7:0]
    seq(clk, rst_n) {
        if (!rst_n) {
            item.addr <= 0
            item_addr_r <= 0
        } else {
            item_addr_r <= item.addr
        }
    }
    comb {
        item_addr = item_addr_r
    }
}
"#;
        let r = transpile(src, "m").expect("uvm constraint transpile");
        assert!(r.sv.contains("inside"), "sv: {}", r.sv);
        assert!(r.sv.contains("my_seq_item"), "sv: {}", r.sv);
    }

    // ── E2E test untuk $stop system task (IEEE 1800 §20.8) ──
    // $stop menyimulasi/menghentikan eksekusi, serupa dengan $finish dalam
    // konteks non-interaktif CLI.

    #[test]
    fn e2e_dollar_stop() {
        // $stop sebagai statement tunggal di initial block.
        let src = r#"
module m {
    in  clk : bit
    initial {
        #10
        $stop
    }
}
"#;
        let r = transpile(src, "m").expect("$stop transpile");
        assert!(r.sv.contains("$stop"), "sv harus berisi $stop: {}", r.sv);
    }

    #[test]
    fn e2e_dollar_stop_with_parens() {
        // $stop() dengan kurung juga valid.
        let src = r#"
module m {
    in  clk : bit
    initial {
        #10
        $stop()
    }
}
"#;
        let r = transpile(src, "m").expect("$stop() transpile");
        assert!(r.sv.contains("$stop"), "sv harus berisi $stop: {}", r.sv);
    }

    #[test]
    fn e2e_dollar_stop_after_assert() {
        // $stop setelah assert dalam initial block.
        let src = r#"
module m {
    in  clk : bit
    in  trig : bit
    initial {
        clk = 0
        #20
        assert (trig) $info("trig OK") else $error("trig FAIL")
        $stop
    }
}
"#;
        let r = transpile(src, "m").expect("$stop after assert transpile");
        assert!(r.sv.contains("$stop"), "sv harus berisi $stop: {}", r.sv);
        assert!(r.sv.contains("assert"), "sv harus berisi assert: {}", r.sv);
    }

    // ── E2E test untuk Clocking Block (SV LRM §14) ──
    // Clocking block digunakan untuk sinkronisasi testbench terhadap clock.

    #[test]
    fn e2e_clocking_block() {
        // Clocking block di level file dengan input/output/inout.
        let src = r#"
clocking cb_driver @(posedge clk) {
    in a;
    out b;
    inout c;
}

module m {
    in  clk : bit
    in  a   : bit
    out b   : bit
    inout c : bit

    seq(clk) {
        b <= a
    }
}
"#;
        let r = transpile(src, "m").expect("clocking block transpile");
        assert!(r.sv.contains("clocking cb_driver"), "sv: {}", r.sv);
        assert!(r.sv.contains("@(posedge clk)"), "sv: {}", r.sv);
        assert!(r.sv.contains("input a;"), "sv: {}", r.sv);
        assert!(r.sv.contains("output b;"), "sv: {}", r.sv);
        assert!(r.sv.contains("inout c;"), "sv: {}", r.sv);
        assert!(r.sv.contains("endclocking"), "sv: {}", r.sv);
    }

    // ── E2E test untuk $exit system task (IEEE 1800 §20.8) ──
    // $exit segera menghentikan simulasi, berbeda dengan $finish yang
    // menjalankan final block terlebih dahulu.

    #[test]
    fn e2e_dollar_exit() {
        // $exit sebagai statement tunggal di initial block.
        let src = r#"
module m {
    in  clk : bit
    initial {
        #10
        $exit
    }
}
"#;
        let r = transpile(src, "m").expect("$exit transpile");
        assert!(r.sv.contains("$exit"), "sv harus berisi $exit: {}", r.sv);
    }

    #[test]
    fn e2e_dollar_exit_with_parens() {
        // $exit() dengan kurung juga valid.
        let src = r#"
module m {
    in  clk : bit
    initial {
        #10
        $exit()
    }
}
"#;
        let r = transpile(src, "m").expect("$exit() transpile");
        assert!(r.sv.contains("$exit"), "sv harus berisi $exit: {}", r.sv);
    }

    // ── E2E test untuk $sformat system function (IEEE 1800 §20.9) ──
    // $sformat memformat string dan mengembalikan sebagai logic vector.
    // Mirip $sprintf dalam C.

    #[test]
    fn e2e_dollar_sformat() {
        // $sformat sebagai ekspresi dengan argumen format dan variabel.
        let src = r#"
module m {
    sig s : logic[64:0]
    sig x : logic[7:0]
    initial {
        x = 8'h42
        s = $sformat("x = %0h", x)
        $finish
    }
}
"#;
        let r = transpile(src, "m").expect("$sformat transpile");
        assert!(
            r.sv.contains("$sformat"),
            "sv harus berisi $sformat: {}",
            r.sv
        );
    }

    #[test]
    fn e2e_dollar_sformat_multiple_args() {
        // $sformat dengan multiple arguments dan different radix.
        let src = r#"
module m {
    sig s : logic[64:0]
    sig a : logic[7:0]
    sig b : logic[7:0]
    initial {
        a = 8'd10
        b = 8'd20
        s = $sformat("a=%0d b=%0d hex=%0h", a, b, a + b)
        $finish
    }
}
"#;
        let r = transpile(src, "m").expect("$sformat multiple args transpile");
        assert!(
            r.sv.contains("$sformat"),
            "sv harus berisi $sformat: {}",
            r.sv
        );
    }

    #[test]
    fn e2e_dollar_sformat_empty() {
        // $sformat tanpa argumen mengembalikan 0.
        let src = r#"
module m {
    sig s : logic[64:0]
    initial {
        s = $sformat()
        $finish
    }
}
"#;
        let r = transpile(src, "m").expect("$sformat empty transpile");
        assert!(
            r.sv.contains("$sformat"),
            "sv harus berisi $sformat: {}",
            r.sv
        );
    }

    // ── E2E test untuk $expect SVA statement (IEEE 1800 §16.14) ──
    // $expect adalah concurrent assertion statement prosedural yang
    // menunggu properti terjadi.

    #[test]
    fn e2e_dollar_expect_raw() {
        // $expect dengan properti berbentuk event control (raw SVA).
        let src = r#"
module m {
    in  clk : bit
    in  req : bit
    in  ack : bit
    initial {
        expect property (@(posedge clk) req |-> ##[1:5] ack) $info("OK") else $error("FAIL")
    }
}
"#;
        let r = transpile(src, "m").expect("$expect raw transpile");
        assert!(
            r.sv.contains("expect property"),
            "sv harus berisi expect property: {}",
            r.sv
        );
        assert!(
            r.sv.contains("req |-> ##[1:5] ack"),
            "sv harus berisi property: {}",
            r.sv
        );
    }

    #[test]
    fn e2e_dollar_expect_structured() {
        // $expect dengan SvaPropExpr terstruktur (non-event control).
        let src = r#"
module m {
    in  clk : bit
    in  req : bit
    in  ack : bit
    initial {
        expect property (req |-> ##1 ack) $info("OK") else $error("FAIL")
    }
}
"#;
        let r = transpile(src, "m").expect("$expect structured transpile");
        assert!(
            r.sv.contains("expect property"),
            "sv harus berisi expect property: {}",
            r.sv
        );
        assert!(
            r.sv.contains("req |->"),
            "sv harus berisi property: {}",
            r.sv
        );
        assert!(
            r.sv.contains("##[1] ack"),
            "sv harus berisi delay: {}",
            r.sv
        );
    }

    #[test]
    fn e2e_dollar_expect_no_pass() {
        // $expect tanpa pass block.
        let src = r#"
module m {
    in  clk : bit
    in  req : bit
    initial {
        expect property (@(posedge clk) req)
    }
}
"#;
        let r = transpile(src, "m").expect("$expect no pass transpile");
        assert!(
            r.sv.contains("expect property"),
            "sv harus berisi expect property: {}",
            r.sv
        );
    }

    // ── E2E test untuk $scale system function (IEEE 1800 §20.17) ──
    // $scale mengembalikan timescale multiplier sebagai real number.
    // Untuk `timescale 1ns/1ps`, mengembalikan 1e-9.

    #[test]
    fn e2e_dollar_scale() {
        // $scale() tanpa argumen mengembalikan timescale multiplier.
        let src = r#"
`timescale 1ns/1ps
module m {
    sig s : logic[63:0]
    initial {
        s = $scale()
        $finish
    }
}
"#;
        let r = transpile(src, "m").expect("$scale transpile");
        assert!(r.sv.contains("$scale"), "sv harus berisi $scale: {}", r.sv);
        assert!(
            r.sv.contains("`timescale 1ns 1ps"),
            "sv harus berisi timescale directive: {}",
            r.sv
        );
    }

    #[test]
    fn e2e_dollar_scale_default() {
        // $scale() tanpa `timescale directive mengembalikan default 1e-9 (1ns).
        let src = r#"
module m {
    sig s : logic[63:0]
    initial {
        s = $scale()
        $finish
    }
}
"#;
        let r = transpile(src, "m").expect("$scale default transpile");
        assert!(r.sv.contains("$scale"), "sv harus berisi $scale: {}", r.sv);
    }

    // ── E2E test untuk $fgetc system function (IEEE 1800 §20.9) ──
    // $fgetc(fd) membaca satu karakter dari file handle, kembali
    // sebagai integer 0-255, atau 0xFFFFFFFF (-1) untuk EOF.

    #[test]
    fn e2e_dollar_fgetc() {
        // $fgetc(fd) dengan file handle.
        let src = r#"
module m {
    sig fd : int
    sig ch : logic[31:0]
    initial {
        fd = $fopen("/tmp/kilo/test.txt", "r")
        ch = $fgetc(fd)
        $fclose(fd)
        $finish
    }
}
"#;
        let r = transpile(src, "m").expect("$fgetc transpile");
        assert!(r.sv.contains("$fgetc"), "sv harus berisi $fgetc: {}", r.sv);
    }

    #[test]
    fn e2e_dollar_fgetc_eof() {
        // $fgetc(fd) dengan handle yang tidak valid mengembalikan -1.
        let src = r#"
module m {
    sig ch : logic[31:0]
    initial {
        ch = $fgetc(0)
        $finish
    }
}
"#;
        let r = transpile(src, "m").expect("$fgetc invalid fd transpile");
        assert!(r.sv.contains("$fgetc"), "sv harus berisi $fgetc: {}", r.sv);
    }
}
