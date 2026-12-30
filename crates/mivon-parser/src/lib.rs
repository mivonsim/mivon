// Module declarations: submodule files dari restrukturisasi parser/
#![allow(clippy::result_large_err, clippy::type_complexity)]
pub mod class;
pub mod config;
pub mod cst;
pub mod decl;
pub mod expr;
pub mod incremental;
pub mod instance;
pub mod lexer;
pub mod package;
pub mod preprocessor;
pub mod proc;
pub mod specify;
pub mod stmt;
pub mod udp;
pub mod util;
use crate::lexer::*;
use mivon_ast::*;
use mivon_core::diagnostics::cumulative_to_file_line;
use mivon_core::diagnostics::diagnostic::{
    DiagCode, DiagLevel, DiagSpan, Diagnostic, FixItHint, SourceSnippet,
};
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;

pub struct Parser {
    tokens: Vec<(Token, usize, usize)>,
    pos: std::cell::Cell<usize>,
    source_file: String,
    source_lines: Vec<String>,
    /// Peta isi per-file (dari `line directive di combined source_lines):
    /// rel_line → teks baris. Dipakai snippet utk file INCLUDE (display_file
    /// ≠ source_file — combined ≠ file fisik, index source_lines salah).
    file_lines: std::collections::HashMap<String, std::collections::HashMap<usize, String>>,
    class_names: std::collections::HashSet<Symbol>,
    typedef_names: std::collections::HashSet<Symbol>,
    /// Nama class GLOBAL (lintas file) dari discovery pass CompileSession.
    /// Disimpan terpisah dari `class_names` (yang di-clear di parse_design)
    /// agar tetap tersedia saat module/interface body di-parse — tanpanya
    /// `ClassType var;` dari file lain (class UVM dsb.) salah di-parse sebagai
    /// instance module (`type inst;`).
    global_class_names: std::collections::HashSet<Symbol>,
    /// Nama typedef GLOBAL (lintas file) — simetris dengan global_class_names.
    global_typedef_names: std::collections::HashSet<Symbol>,
    /// Type parameter names di scope module (dari `parameter type T = ...`),
    /// agar `T x;` diparse sebagai deklarasi, bukan instance.
    module_type_params: std::collections::HashSet<Symbol>,
    package_tdefs: std::collections::HashMap<Symbol, Vec<Symbol>>,
    type_param_names: Vec<Symbol>,
    file_line_map: Vec<(usize, usize, String)>,
    /// Offset cumulative line untuk konversi token line → file-relative line.
    /// Dihitung dari total baris combined source file sebelumnya. Dipakai saat
    /// file_line_map kosong (FastLexer tidak handle `line directive).
    line_base: usize,
    recursion_depth: usize,
    /// Safety counter: total tokens consumed. Reset per `parse_design()` call.
    /// If this exceeds MAX_PARSE_STEPS, parsing aborts to prevent infinite loops.
    parse_steps: usize,
    /// Safety counter: consecutive peek() calls without advance().
    /// Catches loops that check peek() without calling advance().
    /// Uses Cell for interior mutability (peek() takes &self).
    peek_count: std::cell::Cell<usize>,
    /// Segmen `` `timescale `` dari preprocessor (F84, LRM §19.8), koordinat
    /// baris output preprocessed. Dipakai `parse_module` untuk menempelkan
    /// timescale per-module. Kosong = caller tidak mengisinya; semua module
    /// memakai satuan global `Design::timescale`.
    pub timescale_segments: Vec<(usize, (String, String))>,
    /// Timescale aktif untuk module yang SEDANG di-parse — diisi di awal
    /// `parse_module` dari segmen, dipakai saat membuat `Module`.
    pub(crate) timescale_at_line: Option<(String, String)>,
    /// Antrean assign tambahan dari `assign a=b, c=d;` (LRM §10.3: comma-
    /// separated continuous assignments). `parse_assign` isi antrean ini;
    /// `parse_module_item` drain dulu sebelum parse item baru. Tanpa ini
    /// assignment ke-2+ jatuh ke E1005 "skipping unknown construct" (cva6).
    pub(crate) pending_assigns: std::cell::RefCell<Vec<ModuleItem>>,
    /// LANG-57: flag class virtual yang sedang diparse — di-set bila deklarasi
    /// didahului kata kunci `virtual` (`virtual class C ... endclass`, LRM
    /// 1800-2017 §8.23) sebelum parse_class dipanggil.
    pub(crate) current_class_is_virtual: bool,
    /// LANG-42: deklarasi SVA bernama `sequence`/`property` (nama → parameter
    /// formal + body `Sequence`). Dipakai `assert property (...)` untuk
    /// me-resolve referensi nama (dengan substitusi argumen) di scope module
    /// maupun compilation-unit. Deklarasi harus mendahului pemakaian.
    pub(crate) named_sequences: std::collections::HashMap<
        Symbol,
        (
            Vec<Symbol>,
            crate::types::Sequence,
            Option<crate::types::ClockEvent>,
        ),
    >,
    pub(crate) named_properties: std::collections::HashMap<
        Symbol,
        (
            Vec<Symbol>,
            crate::types::Sequence,
            Option<crate::types::ClockEvent>,
        ),
    >,
    pub errors: Vec<Diagnostic>,
}
/// (F84, LRM §19.8). Ini basis tick elaborator — harus sehalus mungkin
/// supaya tidak ada delay yang terpotong.
fn finest_timescale(segments: &[(usize, (String, String))]) -> Option<(String, String)> {
    let mut best: Option<(i32, &(String, String))> = None;
    for (_, ts) in segments {
        let Some(exp) = timescale_unit_exponent(&ts.0) else {
            continue;
        };
        match best {
            Some((e, _)) if e <= exp => {}
            _ => best = Some((exp, ts)),
        }
    }
    best.map(|(_, ts)| ts.clone())
}

/// Eksponen basis-10 satuan `timescale` (`1ns` → -9, `10ps` → -11).
/// Nol/negatif tak sah (LRM butuh > 0); satuan tak dikenal → `None`.
fn timescale_unit_exponent(unit: &str) -> Option<i32> {
    let u = unit.trim();
    let digits: String = u.chars().take_while(|c| c.is_ascii_digit()).collect();
    let mag: i32 = if digits.is_empty() {
        1
    } else {
        digits.parse().ok()?
    };
    if mag <= 0 {
        return None;
    }
    let mut exp: i32 = match u[digits.len()..].trim() {
        "s" => 0,
        "ms" => -3,
        "us" => -6,
        "ns" => -9,
        "ps" => -12,
        "fs" => -15,
        _ => return None,
    };
    let mut m = mag;
    while m > 1 {
        if m % 10 == 0 {
            m /= 10;
            exp += 1;
        } else if m % 2 == 0 {
            m /= 2;
            exp -= 1;
        } else {
            return None;
        }
    }
    Some(exp)
}

// Sama seperti `mivon_elaboration::util::generate::time_unit_exponent` dan
// `mivon_compiler::frontend::compile_session::timescale_unit_exponent` —
// tiga salinan karena ketiga crate berada pada posisi dependensi berbeda
// (parser tidak bergantung ke elaborator/compiler, dan sebaliknya). Semua
// tiga harus menghasilkan nilai sama; `timescale_tests` di mivon-tests
// menguji hasil akhirnya, dan ketiga sisi diuji lewat test yang sama itu
// (nilai delay yang benar hanya mungkin bila ketiganya sepakat).

// Sub-modul dari restrukturisasi `impl Parser` (tanggung jawab per-tahap).
mod parser_core;
mod parser_design;
mod parser_module_item;
mod parser_stmt;
mod parser_skip;
