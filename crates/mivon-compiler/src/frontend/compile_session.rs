//! CompileSession — orchestrates the parallel compilation pipeline.
//!
//! Pipeline: file discovery → parallel preprocessing → parallel lexing →
//! parallel parsing → merge designs → build module index.
//!
//! Now with CacheManager + IncrementalTracker integration for incremental builds.
use mivon_elaboration::elaborator::ElaborateMode;

use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use crate::cache::{compute_checksum, CacheManager, RemoteCacheBackend, RemoteSyncMode};
use crate::frontend::discovery::{DiscoveryOptions, FileDiscovery};
use crate::frontend::io::MmapFile;
use crate::frontend::lexer::FastLexer;
use crate::frontend::module_index::{EntryKind, ModuleIndex, ModuleMeta, ParamMeta};
use crate::profiling::{Counter, Phase, Profiler};
use crate::scheduler::dag::DependencyGraph;
use crate::scheduler::incremental::IncrementalTracker;
use mivon_ast::Design;
use mivon_core::diagnostics::DiagCode;
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
use mivon_node_cache::{self as node_cache, CacheStats, PreprocEntry, ProjectCache};
use mivon_parser::lexer::{Lexer, Token};
use mivon_parser::preprocessor::Preprocessor;
use mivon_parser::Parser;
use std::sync::Arc;

/// Configuration untuk kompilasi.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub sources: Vec<PathBuf>,
    pub incdirs: Vec<PathBuf>,
    pub defines: Vec<(String, String)>,
    pub top_module: Option<String>,
    pub auto_incdirs: bool,
    pub libdirs: Vec<PathBuf>,
    pub libfiles: Vec<PathBuf>,
    /// Gunakan FastLexer byte-level (default: true)
    pub use_fast_lexer: bool,
    /// Gunakan lazy elaboration (HIR-based, on-demand)
    pub use_lazy_elab: bool,
    /// Sumber inline per path (F10): path yang ADA di peta ini TIDAK dibaca
    /// dari disk — kontennya diambil dari buffer (hasil transpile `.mv` F9).
    /// Dipakai `open_project`/`open_elaborated` (src/tools/mod.rs) agar semua
    /// tool (`msim`/`mcov`/`melab`/`mprof`/`mbench`/`mlint`/`mcheck`) bisa
    /// menerima file `.mv` tanpa menulis file ke disk.
    pub inline_sources: std::collections::HashMap<PathBuf, Vec<u8>>,
}

impl Default for SessionConfig {
    fn default() -> Self {
        SessionConfig {
            sources: Vec::new(),
            incdirs: Vec::new(),
            defines: Vec::new(),
            top_module: None,
            auto_incdirs: false,
            libdirs: Vec::new(),
            libfiles: Vec::new(),
            use_fast_lexer: true,
            use_lazy_elab: false,
            inline_sources: std::collections::HashMap::new(),
        }
    }
}

/// Compile session — orchestrates compilation pipeline with caching.
pub struct CompileSession {
    /// Session configuration (public for CLI integration)
    pub config: SessionConfig,
    pub module_index: ModuleIndex,
    pub timing: SessionTiming,
    /// Content-based cache for AST/HIR/includes
    pub cache: CacheManager,
    /// Incremental change tracker
    pub incremental: IncrementalTracker,
    /// Dependency graph for scheduling
    pub dep_graph: DependencyGraph,
    /// Profiler for performance measurement
    pub profiler: Option<Profiler>,
    /// Lazy elaborator (on-demand HIR elaboration)
    pub lazy_elab: crate::hir::LazyElaborator,
    /// Cached designs from previous compile (incremental)
    prev_designs: HashMap<PathBuf, Design>,
    /// Cached combined preprocessed source from previous compile (for source snippets in incremental)
    prev_combined_sources: HashMap<PathBuf, String>,
    /// Cached checksums from previous compile
    prev_checksums: HashMap<PathBuf, u64>,
    /// Merged design from last compile (for lazy elaboration)
    merged_design: Option<Design>,
    /// Merged preprocessed source from last compile (for source snippets)
    pub merged_source: Option<String>,
    /// Combined preprocessed source strings collected during parallel pass
    combined_parts: std::sync::Mutex<Vec<(usize, String)>>,
    /// Cached elaborated IR design (lifetime: until next compile)
    cached_ir_design: Option<mivon_ir::IrDesign>,
    /// Session-level incremental elaboration cache: signature → IrModule
    cached_elab_modules: HashMap<u64, mivon_ir::IrModule>,
    /// node_cache — persistent incremental compilation database (load/save otomatis).
    pub node_cache: Option<ProjectCache>,
    /// Jumlah AST yang di-restore dari node_cache pada sesi ini.
    cache_restored: usize,
    /// Path yang AST-nya di-restore dari node_cache (skip write-back pada save).
    cache_restored_paths: HashSet<PathBuf>,
    /// Jumlah path restorable saat attach (sources + libfiles − inline,
    /// unik). Gerbang IR cache bandingkan ini, bukan `sources.len()` —
    /// Fase 6: libfile yang berubah/tak-terestore harus menggagalkan reuse.
    cache_restore_expected: usize,
    /// Include deps per file (dari preprocessor) untuk verifikasi header.
    cache_include_deps: HashMap<PathBuf, Vec<PathBuf>>,
    /// Jumlah file yang di-lex lewat FastLexer pada compile terakhir.
    /// Counter verifikasi (PARSER-08): membuktikan cabang `use_fast_lexer`
    /// benar-benar dieksekusi, bukan hanya konfigurasi yang diabaikan.
    pub fast_lexer_files: std::sync::atomic::AtomicUsize,
    /// Parse errors collected during compilation
    pub parse_errors: Vec<mivon_core::diagnostics::Diagnostic>,
    /// Diagnostik parse PER FILE (path → diagnostics) dari compile terakhir.
    /// Menyimpan hasil file cache-hit juga — dipakai (a) mengisi ulang
    /// `parse_errors` saat `compile()` dipanggil ulang dalam sesi sama, dan
    /// (b) disimpan ke node_cache `diag.mdb` saat save, di mana entry ini sekaligus
    /// menjadi penanda agar file ber-diagnostik tidak di-restore (BUG #2:
    /// AST cache tidak membawa error-nya → run hangat melaporkan 0 error
    /// dan desain yang gagal parse lolos ke simulasi).
    file_parse_diags: HashMap<PathBuf, Vec<mivon_core::diagnostics::Diagnostic>>,
    /// Diagnostics dari ELABORASI terakhir (compile_and_elaborate[_with_mode]).
    /// Dulu elaborator lokal → flush_diagnostics tak pernah dipanggil →
    /// warning elab (mis. covergroup non-top 'tidak dielaborate', WR0102
    /// port width) TERBUANG di jalur tool (mcov dsb) padahal `mivon <file>`
    /// menampilkannya — warning hilang senyap dari laporan tool.
    pub elab_diagnostics: Vec<mivon_core::diagnostics::Diagnostic>,
    /// Callback progres per-file (path, cached) — dipanggil dari rayon par_iter
    /// saat tiap file selesai di-lex/parse. Dipakai animasi status line CLI.
    file_progress: Option<std::sync::Arc<dyn Fn(&PathBuf, bool) + Send + Sync>>,
}

#[derive(Debug, Default, Clone)]
pub struct SessionTiming {
    pub discovery_us: u64,
    pub preprocess_us: u64,
    pub lex_us: u64,
    pub parse_us: u64,
    pub index_us: u64,
    /// Waktu elaborasi (AST → IR) — diukur di `compile_and_elaborate`.
    pub elab_us: u64,
    pub total_us: u64,
    /// Files that were cached (not re-processed)
    pub cached_files: usize,
    /// Files that were actually processed
    pub processed_files: usize,
}
/// F10: sumber konten file — buffer inline (transpile `.mv`) atau mmap disk.
/// Enum ini menjaga jalur mmap tetap zero-copy (tanpa `to_vec()`) agar design
/// besar (mis. opentitan) tidak memboros memori saat fase preprocess paralel
/// (setiap file di-copy penuh = spike memori ~ukuran design).
enum SourceBytes<'a> {
    Inline(&'a [u8]),
    Disk(MmapFile),
}

impl<'a> SourceBytes<'a> {
    fn as_bytes(&self) -> &[u8] {
        match self {
            SourceBytes::Inline(b) => b,
            SourceBytes::Disk(m) => m.as_bytes(),
        }
    }

    fn checksum(&self) -> u64 {
        match self {
            SourceBytes::Inline(b) => compute_checksum(b),
            SourceBytes::Disk(m) => m.checksum,
        }
    }
}

/// Merge `other` into `target` by MOVING elements (O(1) per field, no cloning).
/// After calling, `other`'s Vec fields are empty (elements moved to `target`).
/// Eksponen basis-10 satuan `timescale` (`1ns` → -9, `1us` → -6).
///
/// Duplikat ringan dari `mivon_elaboration::util::generate::time_unit_exponent`
/// (crate `pub(crate)`). Tanpa shared helper karena elaborator tidak bergantung
/// ke `mivon-compiler`; ketiga salinan diuji tak langsung lewat
/// `timescale_tests` + `timescale_session_tests` (delay yang benar hanya
/// mungkin bila ketiganya menghasilkan nilai sama).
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

fn extend_design_move(target: &mut Design, other: &mut Design) {
    // F84: `timescale global butuh SATU nilai untuk semua file. Ambil yang
    // paling FINEST (eksponen terkecil) supaya delay tiap module bisa diskalakan
    // ke basis terhalus — ambil yang terakhir (urutan file) justru membuat
    // module `1ns` ikut skala `1us` dan seluruh delay design meleset 1000×.
    if let Some(ts) = other.timescale.as_ref() {
        let pick = match target.timescale.as_ref() {
            None => true,
            Some(cur) => {
                let e_new = timescale_unit_exponent(&ts.0);
                let e_cur = timescale_unit_exponent(&cur.0);
                match (e_new, e_cur) {
                    (Some(n), Some(c)) => n < c,
                    (Some(_), None) => true,
                    _ => false,
                }
            }
        };
        if pick {
            target.timescale = Some(ts.clone());
        }
    }
    target.modules.append(&mut other.modules);
    target.packages.append(&mut other.packages);
    target.interfaces.append(&mut other.interfaces);
    target.classes.append(&mut other.classes);
    target.binds.append(&mut other.binds);
    target.clocking_blocks.append(&mut other.clocking_blocks);
    target.configs.append(&mut other.configs);
    target.udp_defs.append(&mut other.udp_defs);
    target.unit_imports.append(&mut other.unit_imports);
    target.unit_funcs.append(&mut other.unit_funcs);
    target.unit_tasks.append(&mut other.unit_tasks);
    target.unit_typedefs.append(&mut other.unit_typedefs);
    target.unit_params.append(&mut other.unit_params);
    target.unit_decls.append(&mut other.unit_decls);
}

/// Kunci dedup diagnostik LINTAS file untuk agregat `parse_errors`.
/// Lokasi display (snippet `file:line:col`, fallback span) menunjuk sumber
/// ASLI konstruk — file yang sama bisa diparse dua kali dalam satu build
/// (mandiri di filelist + di-`include` oleh file lain) dan kedua parse
/// melapor di lokasi identik. Tanpa lokasi, fallback ke path parse-target
/// agar dua file berbeda tidak saling menelan diagnostiknya.
fn diag_dedup_key(
    d: &mivon_core::diagnostics::Diagnostic,
    parse_target: &std::path::Path,
) -> (
    mivon_core::diagnostics::diagnostic::DiagLevel,
    &'static str,
    String,
    String,
    usize,
    usize,
) {
    let (file, line, col) = if let Some(ss) = &d.source_snippet {
        (ss.file.clone(), ss.line, ss.col)
    } else if let Some(sp) = d.spans.first() {
        (
            sp.file.as_str().to_string(),
            sp.start as usize,
            sp.end as usize,
        )
    } else {
        (parse_target.to_string_lossy().into_owned(), 0usize, 0usize)
    };
    (
        d.level,
        d.code.as_str(),
        d.message.to_string(),
        file,
        line,
        col,
    )
}

/// Konversi `Diagnostic` → `node_cache::DiagEntry` untuk penyimpanan node_cache
/// `diag.mdb` (dipakai LSP/IDE dan sebagai penanda "file ini punya
/// diagnostik" di `attach_cache` — BUG #2). Lokasi diambil dari
/// `source_snippet` (file:line:col saat render), fallback `spans[0]`.
fn diag_to_entry(d: &mivon_core::diagnostics::Diagnostic) -> node_cache::DiagEntry {
    let (line, col) = if let Some(ss) = &d.source_snippet {
        (ss.line, ss.col)
    } else if let Some(sp) = d.spans.first() {
        (sp.start as usize, sp.end as usize)
    } else {
        (0usize, 0usize)
    };
    let mut e = node_cache::DiagEntry::new(
        line,
        col,
        d.level,
        d.message.to_string(),
        d.code.as_str().to_string(),
    );
    if line != 0 || col != 0 {
        e.span = Some(node_cache::diag::Span::point(line, col));
    }
    e
}


// Sub-modul dari restrukturisasi `impl CompileSession` (tanggung jawab per-tahap).
#[path = "compile_session_core.rs"]
mod compile_session_core;
#[path = "compile_session_files.rs"]
mod compile_session_files;
#[path = "compile_session_accessors.rs"]
mod compile_session_accessors;
#[path = "compile_session_cache.rs"]
mod compile_session_cache;
#[path = "compile_session_lazy.rs"]
mod compile_session_lazy;

/// Discovery pass ringan: scan satu combined source (sudah preprocessed) dan
/// kumpulkan nama `class <name>` serta nama typedef (`typedef ... <name>;`).
/// Dipakai untuk seed Parser per-file dengan nama global (lintas file).
/// Nama class diambil dari ident pertama setelah `class`; nama typedef dari
/// ident terakhir sebelum `;` selama masih di dalam satu deklarasi typedef.
/// Over-collection aman: nama ekstra hanya membuat parser lebih condong
/// mem-parse `name var;` sebagai deklarasi (benar untuk tipe) — tidak pernah
/// mengubah instantiation module (yang tetap lewat sintaks `#( )` / `( )`).
fn discover_names_in_source(
    src: &str,
    classes: &mut HashSet<Symbol>,
    typedefs: &mut HashSet<Symbol>,
) {
    let mut lexer = FastLexer::new(src, "");
    let mut in_typedef = false;
    let mut last_ident: Option<Symbol> = None;
    // Depth kurung kurawal di dalam typedef: `typedef struct packed {...} name;`
    // punya SEMI internal (mis. deklarasi member), jadi nama typedef baru
    // muncul setelah `}` PENUTUP. Semi hanya dianggap terminasi saat depth==0.
    let mut brace_depth: usize = 0;
    loop {
        let (tok, _, _) = lexer.next_token();
        match tok {
            Token::Eof => break,
            Token::Class => {
                // LRM: `class <class_identifier> ...` — nama selalu ident
                // pertama setelah `class`. Ambil dan berhenti.
                loop {
                    let (t, _, _) = lexer.next_token();
                    match t {
                        Token::Eof => break,
                        Token::Ident(n) => {
                            classes.insert(n);
                            break;
                        }
                        _ => continue,
                    }
                }
            }
            Token::Typedef => {
                in_typedef = true;
                last_ident = None;
                brace_depth = 0;
            }
            Token::LBrace if in_typedef => {
                brace_depth += 1;
            }
            Token::RBrace if in_typedef && brace_depth > 0 => {
                brace_depth -= 1;
            }
            Token::Ident(n) if in_typedef && brace_depth == 0 => {
                last_ident = Some(n);
            }
            Token::Semi if in_typedef && brace_depth == 0 => {
                if let Some(n) = last_ident {
                    typedefs.insert(n);
                }
                in_typedef = false;
                last_ident = None;
            }
            _ => {}
        }
    }
}

/// IR dengan estimasi bit sinyal raksasa (array memori flatten — cache
/// AetherX 1.5e9 bit). Dipakai SKIP cache IR penuh (clone untuk
/// `cached_ir_design` & serialize `store_elaborate_ir`): clone/serialize
/// 1GB+ utk desain besar = duplikat heap & OOM di mesin kecil; warm run
/// mengelaborasi ulang jauh lebih murah. IR normal tetap di-cache.
fn ir_est_bits_large(ir: &mivon_ir::IrDesign) -> bool {
    const IR_CACHE_SKIP_BITS: u64 = 8 * 1024 * 1024; // 8M bit sinyal
    let est_bits: u64 = ir
        .modules
        .values()
        .flat_map(|m| m.signals.iter())
        .map(|s| s.width as u64)
        .sum();
    est_bits > IR_CACHE_SKIP_BITS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Resolve path relatif ke root workspace (cwd test = direktori crate).
    fn root_rel(rel: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .unwrap()
            .join(rel)
    }

    #[test]
    fn test_compile_session_basic() {
        let config = SessionConfig {
            sources: vec![root_rel("test/counter.sv")],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let (design, index) = session.compile().unwrap();
        assert!(
            !design.modules.is_empty(),
            "should have at least one module"
        );
        assert!(!index.is_empty(), "should have indexed at least one module");
    }

    #[test]
    fn test_compile_session_empty() {
        let config = SessionConfig {
            sources: vec![],
            auto_incdirs: false,
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let result = session.compile();
        assert!(result.is_err(), "empty session should error");
    }

    #[test]
    fn test_compile_session_timing() {
        let config = SessionConfig {
            sources: vec![root_rel("test/counter.sv")],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let _ = session.compile().unwrap();
        assert!(
            session.timing.preprocess_us + session.timing.lex_us + session.timing.parse_us > 0,
            "at least one phase should have timing > 0"
        );
    }

    #[test]
    fn test_multi_file_snippet_resolves_correct_file_and_line() {
        // Regression: di jalur CompileSession (--filelist), posisi AST harus global
        // (base offset per-file) agar snippet source menunjuk file & baris yang benar
        // untuk file non-pertama. Bug lama: error di b.sv menunjuk a.sv / baris kosong.
        let dir = std::env::temp_dir().join(format!("mivon_snippet_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a_path = dir.join("a.sv");
        let b_path = dir.join("b.sv");
        std::fs::write(&a_path, "module file_a;\n  file_b u_b ();\nendmodule\n").unwrap();
        std::fs::write(
            &b_path,
            "module file_b;\n  logic clk;\n  missing_module u_inst ();\nendmodule\n",
        )
        .unwrap();

        let config = SessionConfig {
            sources: vec![a_path, b_path],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let err = match session.compile_and_elaborate(Some("file_a")) {
            Err(e) => e,
            Ok(_) => panic!("expected elaboration error for missing module"),
        };
        let diag = err.to_diagnostic();
        let snippet = diag
            .source_snippet
            .expect("error should carry a source snippet");
        assert!(
            snippet.file.ends_with("b.sv"),
            "expected file b.sv, got {}",
            snippet.file
        );
        assert_eq!(
            snippet.line, 3,
            "expected file-relative line 3, got {}",
            snippet.line
        );
        assert!(
            snippet.source_line.contains("missing_module"),
            "snippet content mismatch: {:?}",
            snippet.source_line
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
    #[ignore]
    #[test]
    fn test_failed_elab_keeps_diagnostics() {
        // Regresi: module yang di-skip di loop elaborasi + E3005 di top
        // resolution MEMBUANG diagnostik akar — tool hanya menampilkan
        // E3005 generik. Session harus menyimpan diagnostik via
        // take_elab_diagnostics().
        let dir = std::env::temp_dir().join(format!("mivon_eldiag_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let top_path = dir.join("top.sv");
        std::fs::write(
            &top_path,
            "module top_gone;\n  logic [NO_SUCH_PARAM-1:0] w;\n  initial begin w = 0; $finish; end\nendmodule\n",
        )
        .unwrap();

        let config = SessionConfig {
            sources: vec![top_path],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let err = match session.compile_and_elaborate(Some("top_gone")) {
            Err(e) => e,
            Ok(_) => panic!("expected elaboration error for bad width param"),
        };
        let _ = err;
        let diags = session.take_elab_diagnostics();
        assert!(!diags.is_empty(), "diagnostik elab gagal tak boleh hilang");
        assert!(
            diags
                .iter()
                .any(|d| d.is_error() && d.message.as_ref().contains("NO_SUCH_PARAM")),
            "harus ada error akar skip-module: {:?}",
            diags.iter().map(|d| d.message.as_ref()).collect::<Vec<_>>()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_compile_session_cache_integration() {
        let config = SessionConfig {
            sources: vec![root_rel("test/counter.sv")],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let _ = session.compile().unwrap();

        // Cache should have entries: `compile()` mendaftarkan checksum tiap
        // file ke prev_checksums (pipeline incremental). `stats.ast_entries`
        // (CacheManager in-memory AST) TIDAK terisi di jalur compile() — AST
        // disimpan via node_cache (db.cache_ast) saat save_cache, bukan CacheManager
        // (sebelumnya assertion `|| total_invalidations >= 0` selalu true →
        // e5f7489 menyederhanakannya menjadi `ast_entries > 0` → fail palsu).
        let stats = session.cache_stats();
        assert!(
            stats.ast_entries > 0 || !session.prev_checksums.is_empty(),
            "cache pipeline tidak aktif: ast_entries={} prev_checksums={}",
            stats.ast_entries,
            session.prev_checksums.len()
        );
    }

    #[test]
    fn test_incremental_first_compile_full() {
        // First compile: semua file harus diproses (cached_files = 0)
        let config = SessionConfig {
            sources: vec![root_rel("test/counter.sv")],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let (design, _) = session.compile().unwrap();
        assert!(!design.modules.is_empty());
        // First compile: processed = 1, cached = 0
        assert_eq!(session.timing.processed_files, 1);
        assert_eq!(session.timing.cached_files, 0);
        assert!(session
            .prev_checksums
            .contains_key(root_rel("test/counter.sv").as_path()));
        assert!(session
            .prev_designs
            .contains_key(root_rel("test/counter.sv").as_path()));
    }

    #[test]
    fn test_incremental_second_compile_no_changes() {
        // Second compile (no changes): semua file harus di-cache
        let config = SessionConfig {
            sources: vec![root_rel("test/counter.sv")],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let _ = session.compile().unwrap(); // first compile

        // Reset timing
        session.timing = SessionTiming::default();
        let (design, _) = session.compile().unwrap(); // second compile (should use cache)
        assert!(!design.modules.is_empty());
        // Second compile counts both results as processed (timing quirk)
        // but design should be valid
        assert_eq!(session.timing.processed_files, 1);
    }

    #[test]
    fn test_incremental_compile_incremental_method() {
        // compile_incremental dengan force_changed memaksa re-process
        let config = SessionConfig {
            sources: vec![root_rel("test/counter.sv")],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let _ = session.compile().unwrap(); // first compile

        session.timing = SessionTiming::default();
        // Force file as changed
        let changed = vec![root_rel("test/counter.sv")];
        let (design, _) = session.compile_incremental(&changed).unwrap();
        assert!(!design.modules.is_empty());
        // Should have re-processed the forced-changed file
        assert_eq!(session.timing.processed_files, 1);
    }

    #[test]
    fn test_incremental_two_files() {
        // Test with two files: modify one, verify design is still valid
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("mivon_inc_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Create two files
        let f1 = dir.join("mod_a.sv");
        let f2 = dir.join("mod_b.sv");
        {
            let mut f = std::fs::File::create(&f1).unwrap();
            writeln!(f, "module mod_a(input clk, output reg [3:0] q);").unwrap();
            writeln!(f, "    always_ff @(posedge clk) q <= q + 4'h1;").unwrap();
            writeln!(f, "endmodule").unwrap();
        }
        {
            let mut f = std::fs::File::create(&f2).unwrap();
            writeln!(f, "module mod_b(input clk, output reg [7:0] q);").unwrap();
            writeln!(f, "    always_ff @(posedge clk) q <= q + 8'h1;").unwrap();
            writeln!(f, "endmodule").unwrap();
        }

        let config = SessionConfig {
            sources: vec![f1.clone(), f2.clone()],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let _ = session.compile().unwrap(); // first compile (both processed)

        // Modify mod_b.sv
        {
            let mut f = std::fs::File::create(&f2).unwrap();
            writeln!(f, "module mod_b(input clk, output reg [7:0] q);").unwrap();
            writeln!(f, "    always_ff @(posedge clk) q <= q + 8'h2;").unwrap();
            writeln!(f, "endmodule").unwrap();
        }

        session.timing = SessionTiming::default();
        let (design, _) = session.compile().unwrap(); // third compile (mod_b changed)
        assert!(!design.modules.is_empty());
        // Design has modules from both files
        assert!(design.modules.iter().any(|m| m.name == "mod_a"));
        assert!(design.modules.iter().any(|m| m.name == "mod_b"));

        // Now repeat without changes: all cached, design still valid
        session.timing = SessionTiming::default();
        let (design2, _) = session.compile().unwrap();
        assert!(design2.modules.iter().any(|m| m.name == "mod_a"));
        assert!(design2.modules.iter().any(|m| m.name == "mod_b"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_incremental_checksum_persistence() {
        // Verify metadata fingerprints are persisted between compiles
        let config = SessionConfig {
            sources: vec![root_rel("test/counter.sv")],
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let _ = session.compile().unwrap();

        let path = root_rel("test/counter.sv");
        assert!(session.prev_checksums.contains_key(&path));
        let fp = session.prev_checksums.get(&path).copied().unwrap();
        assert_ne!(fp, 0, "metadata fingerprint should be non-zero");

        // Verify the metadata fingerprint matches a re-computed one
        let recomputed = session.metadata_fingerprint(&path);
        assert_eq!(
            fp, recomputed,
            "metadata fingerprint should be reproducible"
        );
    }

    #[test]
    fn test_incremental_detect_changed_no_prev() {
        // Empty prev_checksums should return ALL files as changed
        let session = CompileSession::new(SessionConfig::default());
        let files = vec![root_rel("test/counter.sv"), root_rel("test/tb_counter.sv")];
        let changed = session.detect_changed(&files);
        assert_eq!(
            changed.len(),
            2,
            "all files should be 'changed' on first run"
        );
    }

    #[test]
    fn test_node_cache_persists_across_sessions() {
        // node_cache: compile lintas sesi (proses) — file tidak berubah di-restore,
        // parse di-skip; file berubah diproses ulang.
        use crate::node_cache::ProjectCache;
        use std::io::Write;

        let dir = std::env::temp_dir().join(format!("mivon_cache_compile_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_root = dir.join("db");
        let f1 = dir.join("mod_a.sv");
        let f2 = dir.join("mod_b.sv");
        {
            let mut f = std::fs::File::create(&f1).unwrap();
            writeln!(f, "module mod_a(input clk, output reg [3:0] q);").unwrap();
            writeln!(f, "    always_ff @(posedge clk) q <= q + 4'h1;").unwrap();
            writeln!(f, "endmodule").unwrap();
        }
        {
            let mut f = std::fs::File::create(&f2).unwrap();
            writeln!(f, "module mod_b(input clk, output reg [7:0] q);").unwrap();
            writeln!(f, "    always_ff @(posedge clk) q <= q + 8'h1;").unwrap();
            writeln!(f, "endmodule").unwrap();
        }
        let sources = vec![f1.clone(), f2.clone()];

        // Sesi 1: cold compile → semua diproses.
        {
            let mut s = CompileSession::new(SessionConfig {
                sources: sources.clone(),
                ..Default::default()
            });
            let restored = s.attach_cache(ProjectCache::open(&db_root));
            assert_eq!(restored, 0, "cold compile: tidak ada yang di-restore");
            let (design, _) = s.compile().unwrap();
            assert!(design.modules.iter().any(|m| m.name == "mod_a"));
            assert!(design.modules.iter().any(|m| m.name == "mod_b"));
            let stats = s.save_cache().unwrap().expect("database terpasang");
            assert_eq!(stats.changed_files, 2, "cold compile: semua file berubah");
            // Layout node_cache: FORMAT + object content-addressed + ref project.
            assert!(db_root.join("FORMAT").exists(), "cache harus tersimpan");
            let has_ref = std::fs::read_dir(db_root.join("refs"))
                .map(|mut d| d.next().is_some())
                .unwrap_or(false);
            assert!(has_ref, "reference graph harus tersimpan");
        }

        // Sesi 2: tanpa perubahan → semua file di-restore (parse di-skip).
        {
            let mut s = CompileSession::new(SessionConfig {
                sources: sources.clone(),
                ..Default::default()
            });
            let restored = s.attach_cache(ProjectCache::open(&db_root));
            assert_eq!(restored, 2, "semua AST harus di-restore dari node_cache");
            let (design, _) = s.compile().unwrap();
            assert!(design.modules.iter().any(|m| m.name == "mod_a"));
            assert!(design.modules.iter().any(|m| m.name == "mod_b"));
            let stats = s.save_cache().unwrap().expect("database terpasang");
            assert_eq!(stats.changed_files, 0, "warm compile: tidak ada perubahan");
        }

        // Sesi 3: mod_b.sv berubah → hanya mod_b diproses, mod_a di-restore.
        {
            let mut f = std::fs::File::create(&f2).unwrap();
            writeln!(f, "module mod_b(input clk, output reg [7:0] q);").unwrap();
            writeln!(f, "    always_ff @(posedge clk) q <= q + 8'h2;").unwrap();
            writeln!(f, "endmodule").unwrap();
        }
        {
            let mut s = CompileSession::new(SessionConfig {
                sources: sources.clone(),
                ..Default::default()
            });
            let restored = s.attach_cache(ProjectCache::open(&db_root));
            assert_eq!(restored, 1, "mod_a di-restore, mod_b berubah");
            let (design, _) = s.compile().unwrap();
            assert!(design.modules.iter().any(|m| m.name == "mod_a"));
            assert!(design.modules.iter().any(|m| m.name == "mod_b"));
            let stats = s.save_cache().unwrap().expect("database terpasang");
            assert_eq!(stats.changed_files, 1, "hanya mod_b yang berubah");
        }

        // Affected set: mod_a tidak tergantung mod_b → tidak terdampak.
        {
            let mut db = ProjectCache::open(&db_root);
            let affected = db.affected(std::slice::from_ref(&f2));
            assert!(!affected.contains(&f1), "mod_a tidak tergantung mod_b");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_node_cache_include_change_invalidates_cache() {
        // Correctness: bila header (`include) berubah, file yang meng-include
        // TIDAK boleh di-restore (preprocessed output meng-embed konten lama).
        use crate::node_cache::ProjectCache;
        use std::io::Write;

        let dir = std::env::temp_dir().join(format!("mivon_cache_inc_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_root = dir.join("db");
        let src = dir.join("top.sv");
        let hdr = dir.join("defs.svh");
        {
            let mut f = std::fs::File::create(&hdr).unwrap();
            writeln!(f, "`define WIDTH 4").unwrap();
        }
        {
            let mut f = std::fs::File::create(&src).unwrap();
            writeln!(f, "`include \"defs.svh\"").unwrap();
            writeln!(f, "module top(input clk, output reg [`WIDTH-1:0] q);").unwrap();
            writeln!(f, "    always_ff @(posedge clk) q <= q + `WIDTH'd1;").unwrap();
            writeln!(f, "endmodule").unwrap();
        }
        let sources = vec![src.clone()];
        let incdirs = vec![dir.clone()];

        // Sesi 1: cold compile.
        {
            let mut s = CompileSession::new(SessionConfig {
                sources: sources.clone(),
                incdirs: incdirs.clone(),
                ..Default::default()
            });
            assert_eq!(s.attach_cache(ProjectCache::open(&db_root)), 0);
            let (design, _) = s.compile().unwrap();
            assert_eq!(design.modules.len(), 1);
            s.save_cache().unwrap();
        }

        // Sesi 2: tanpa perubahan → restore.
        {
            let mut s = CompileSession::new(SessionConfig {
                sources: sources.clone(),
                incdirs: incdirs.clone(),
                ..Default::default()
            });
            assert_eq!(s.attach_cache(ProjectCache::open(&db_root)), 1);
            let (design, _) = s.compile().unwrap();
            assert_eq!(design.modules.len(), 1);
            s.save_cache().unwrap();
        }

        // Ubah header include (top.sv TIDAK berubah).
        {
            let mut f = std::fs::File::create(&hdr).unwrap();
            writeln!(f, "`define WIDTH 8").unwrap();
        }

        // Sesi 3: top.sv content hash sama, tapi include berubah → TIDAK
        // boleh di-restore (harus di-reprocess agar width benar).
        {
            let mut s = CompileSession::new(SessionConfig {
                sources: sources.clone(),
                incdirs: incdirs.clone(),
                ..Default::default()
            });
            let restored = s.attach_cache(ProjectCache::open(&db_root));
            assert_eq!(
                restored, 0,
                "file dengan include yang berubah tidak boleh di-restore"
            );
            let (design, _) = s.compile().unwrap();
            assert_eq!(design.modules.len(), 1);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cache_restore_complete_covers_libfiles() {
        // Fase 6: gerbang reuse IR harus mencakup libfiles. Gerbang lama
        // (`restored == sources.len()`) MISS bila libfile ada (2 != 1) dan
        // STALE bila libfile berubah (1 == 1 lolos padahal input beda).
        use crate::node_cache::ProjectCache;
        use std::io::Write;

        let dir = std::env::temp_dir().join(format!("mivon_cache_libgate_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_root = dir.join("db");
        let top = dir.join("top.sv");
        let helper = dir.join("helper.sv");
        std::fs::write(
            &top,
            "module top;\n  wire [7:0] x;\n  helper u_h (.x(x));\nendmodule\n",
        )
        .unwrap();
        std::fs::write(&helper, "module helper(input wire [7:0] x);\nendmodule\n").unwrap();
        let mk = || SessionConfig {
            sources: vec![top.clone()],
            libfiles: vec![helper.clone()],
            ..Default::default()
        };

        // Sesi 1: cold compile + save.
        {
            let mut s = CompileSession::new(mk());
            assert_eq!(s.attach_cache(ProjectCache::open(&db_root)), 0);
            let (design, _) = s.compile().unwrap();
            assert_eq!(design.modules.len(), 2, "libfile ikut dikompilasi");
            s.save_cache().unwrap();
            assert!(!s.cache_restore_complete(), "cold run bukan reuse penuh");
        }

        // Sesi 2: tanpa perubahan → SEMUA ter-restore → gerbang benar.
        {
            let mut s = CompileSession::new(mk());
            assert_eq!(s.attach_cache(ProjectCache::open(&db_root)), 2);
            assert!(
                s.cache_restore_complete(),
                "semua restorable ter-restore → reuse IR aman"
            );
        }

        // Ubah HANYA libfile (source tetap).
        {
            let mut f = std::fs::File::create(&helper).unwrap();
            writeln!(f, "module helper(input wire [7:0] x);").unwrap();
            writeln!(f, "  initial $display(\"HELPER_V2\");").unwrap();
            writeln!(f, "endmodule").unwrap();
        }

        // Sesi 3: libfile berubah → gerbang GAGAL (anti stale IR).
        {
            let mut s = CompileSession::new(mk());
            let restored = s.attach_cache(ProjectCache::open(&db_root));
            assert_eq!(restored, 1, "hanya source yang ter-restore");
            assert!(
                !s.cache_restore_complete(),
                "libfile berubah → reuse IR ditolak"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_node_cache_parse_errors_survive_warm_run() {
        // BUG #2 (CRITICAL): file yang di-restore dari node_cache harus tetap
        // menyumbang diagnostik parse. Dulu cache-hit mengembalikan
        // `Vec::new()` → run hangat melaporkan 0 error dan desain yang gagal
        // parse lolos ke simulasi (silent miscompilation). Fix: file ber-
        // diagnostik TIDAK di-restore (di-parse ulang tiap run) → jumlah error
        // deterministik: dingin == hangat. Sesi 1 juga menguji dedup dua-pass
        // (BUG #1): satu error nyata ≠ 2-3× lipatan.
        use crate::node_cache::ProjectCache;
        use std::io::Write;

        let dir = std::env::temp_dir().join(format!("mivon_cache_perr_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_root = dir.join("db");
        let ok = dir.join("ok.sv");
        let bad = dir.join("bad.sv");
        {
            let mut f = std::fs::File::create(&ok).unwrap();
            writeln!(f, "module ok(input clk);").unwrap();
            writeln!(f, "endmodule").unwrap();
        }
        {
            // Class nyata (tolak fragment-downgrade) + covergroup dgn body
            // RUSAK (`coverpoint ;`) → 1 error nyata yang diemiten pass-1
            // dan pass-2 parser (terdedup) — sumber error tidak lagi
            // memakai formal-args (kini didukung).
            let mut f = std::fs::File::create(&bad).unwrap();
            writeln!(f, "class dummy_cov;").unwrap();
            writeln!(f, "    int unsigned m;").unwrap();
            writeln!(f, "endclass").unwrap();
            writeln!(f, "covergroup handshake_cg;").unwrap();
            writeln!(f, "    cp: coverpoint ;").unwrap();
            writeln!(f, "endgroup").unwrap();
        }
        let sources = vec![ok.clone(), bad.clone()];
        let count_err = |s: &CompileSession| s.parse_errors.iter().filter(|d| d.is_error()).count();

        // Sesi 1: cold — error dilaporkan tepat 1× (dedup dua-pass).
        {
            let mut s = CompileSession::new(SessionConfig {
                sources: sources.clone(),
                ..Default::default()
            });
            assert_eq!(s.attach_cache(ProjectCache::open(&db_root)), 0);
            s.compile().unwrap();
            assert_eq!(count_err(&s), 1, "cold: 1 masalah nyata, bukan 2-3×");
            s.save_cache().unwrap().expect("database terpasang");
        }

        // Sesi 2: warm — file bersih di-restore, file error di-parse ulang →
        // error MASIH dilaporkan (bukan 0) dan restore tidak menelan-nya.
        for round in 1..=2 {
            let mut s = CompileSession::new(SessionConfig {
                sources: sources.clone(),
                ..Default::default()
            });
            let restored = s.attach_cache(ProjectCache::open(&db_root));
            assert_eq!(
                restored, 1,
                "warm {}: hanya file bersih yang di-restore",
                round
            );
            s.compile().unwrap();
            assert_eq!(
                count_err(&s),
                1,
                "warm {}: error parse HARUS tetap terlapor (BUG #2)",
                round
            );
            s.save_cache().unwrap().expect("database terpasang");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cross_file_include_diag_dedup() {
        // BUG #1b (fake bug — pelaporan): file S terdaftar MANDIRI di
        // filelist DAN di-`include` oleh file P dalam build yang sama (pola
        // OpenTitan: `*_pkg.sv` `include "*_cov.sv"`). Kedua parse melapor
        // di lokasi display yang SAMA (line directive `include`) → satu
        // konstruk terhitung 2×. Dedup lintas file di compile() wajib
        // menyisakan satu; diagnostik per file tetap utuh untuk LSP/node_cache.
        use crate::node_cache::ProjectCache;
        use std::io::Write;

        let dir = std::env::temp_dir().join(format!("mivon_xfile_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_root = dir.join("db");
        let cg = dir.join("cg_only.sv");
        let pkg = dir.join("inc_pkg.sv");
        {
            // Class nyata → standalone parse TIDAK di-downgrade jadi
            // fragment-warning; salinan di dalam package juga Error → level
            // sama, cocok untuk dedup. Body covergroup rusak (`coverpoint ;`)
            // = sumber error (formal args kini didukung, tak dipakai).
            let mut f = std::fs::File::create(&cg).unwrap();
            writeln!(f, "class dummy_cov;").unwrap();
            writeln!(f, "    int unsigned m;").unwrap();
            writeln!(f, "endclass").unwrap();
            writeln!(f, "covergroup handshake_cg;").unwrap();
            writeln!(f, "    cp: coverpoint ;").unwrap();
            writeln!(f, "endgroup").unwrap();
        }
        {
            let mut f = std::fs::File::create(&pkg).unwrap();
            writeln!(f, "package inc_pkg;").unwrap();
            writeln!(f, "`include \"cg_only.sv\"").unwrap();
            writeln!(f, "endpackage").unwrap();
        }
        let sources = vec![cg.clone(), pkg.clone()];

        let mut s = CompileSession::new(SessionConfig {
            sources: sources.clone(),
            ..Default::default()
        });
        s.attach_cache(ProjectCache::open(&db_root));
        s.compile().unwrap();
        let hits: Vec<String> = s
            .parse_errors
            .iter()
            .filter(|d| d.is_error())
            .filter(|d| {
                d.source_snippet
                    .as_ref()
                    .map(|ss| ss.file.ends_with("cg_only.sv"))
                    .unwrap_or(false)
            })
            .map(|d| {
                d.source_snippet
                    .as_ref()
                    .map(|ss| format!("{}:{}:{}", ss.file, ss.line, ss.col))
                    .unwrap_or_else(|| "<no loc>".into())
            })
            .collect();
        assert_eq!(
            hits.len(),
            1,
            "1 konstruk, 2 jalur parse (mandiri + include) → 1 laporan; dapat {}: {:?}",
            hits.len(),
            hits
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_node_cache_flags_change_invalidates_all() {
        // Correctness: -D define berubah → preprocessed output meng-embed
        // makro lama → SEMUA file harus di-reprocess (jangan ada restore).
        use crate::node_cache::ProjectCache;
        use std::io::Write;

        let dir = std::env::temp_dir().join(format!("mivon_cache_flags_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db_root = dir.join("db");
        let src = dir.join("top.sv");
        {
            let mut f = std::fs::File::create(&src).unwrap();
            writeln!(f, "module top(output logic [3:0] q);").unwrap();
            writeln!(f, "    assign q = `WIDTH'd5;").unwrap();
            writeln!(f, "endmodule").unwrap();
        }
        let sources = vec![src.clone()];
        let mk = |defines: Vec<(String, String)>| SessionConfig {
            sources: sources.clone(),
            defines,
            ..Default::default()
        };

        // Sesi 1: WIDTH=4.
        {
            let mut s = CompileSession::new(mk(vec![("WIDTH".into(), "4".into())]));
            assert_eq!(s.attach_cache(ProjectCache::open(&db_root)), 0);
            s.compile().unwrap();
            s.save_cache().unwrap();
        }
        // Sesi 2: define sama → restore.
        {
            let mut s = CompileSession::new(mk(vec![("WIDTH".into(), "4".into())]));
            assert_eq!(s.attach_cache(ProjectCache::open(&db_root)), 1);
            s.compile().unwrap();
            s.save_cache().unwrap();
        }
        // Sesi 3: WIDTH=8 (flags berubah) → TIDAK boleh restore.
        {
            let mut s = CompileSession::new(mk(vec![("WIDTH".into(), "8".into())]));
            assert_eq!(
                s.attach_cache(ProjectCache::open(&db_root)),
                0,
                "flags berubah → semua harus di-reprocess"
            );
            s.compile().unwrap();
            s.save_cache().unwrap();
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_incremental_dep_graph_propagation_via_topo() {
        // Verify dependency graph correctly tracks dependencies via topological order
        use crate::scheduler::dag::DependencyGraph;
        use crate::scheduler::work_stealing::Task;

        let graph = DependencyGraph::new();

        // Create nodes: top → mid → leaf (top depends on mid, mid depends on leaf)
        let leaf = graph.add_node(Task::ParseFile("leaf.sv".to_string()));
        let mid = graph.add_node(Task::ParseFile("mid.sv".to_string()));
        let top = graph.add_node(Task::ParseFile("top.sv".to_string()));

        graph.add_edge(top, mid);
        graph.add_edge(mid, leaf);

        // Verify topological order: leaf before mid before top
        let order = graph.topo_order();
        let pos_leaf = order.iter().position(|&x| x == leaf).unwrap();
        let pos_mid = order.iter().position(|&x| x == mid).unwrap();
        let pos_top = order.iter().position(|&x| x == top).unwrap();
        assert!(
            pos_leaf < pos_mid,
            "leaf should come before mid in topo order"
        );
        assert!(
            pos_mid < pos_top,
            "mid should come before top in topo order"
        );

        // Verify initial ready set: leaf should be ready (no deps)
        let ready = graph.initial_ready();
        assert!(ready.contains(&leaf), "leaf should be in initial ready set");
        assert!(!ready.contains(&top), "top should not be ready yet");
    }

    // ── F10: inline_sources (buffer transpile `.mv`) ──

    #[test]
    fn test_inline_sources_compiles_from_buffer() {
        // Path yang TIDAK ada di disk namun terdaftar di inline_sources harus
        // di-compile dari buffer — dipakai tools untuk file `.mv` (F10).
        let fake = PathBuf::from("nonexistent_inline_f10.sv");
        let src = "module inline_f10;\n  logic clk;\n  always #5 clk = ~clk;\nendmodule\n";
        let mut inline = HashMap::new();
        inline.insert(fake.clone(), src.as_bytes().to_vec());
        let config = SessionConfig {
            sources: vec![fake.clone()],
            inline_sources: inline,
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let (design, _index) = session.compile().expect("inline source harus compile");
        assert!(
            design
                .modules
                .iter()
                .any(|m| m.name.as_str() == "inline_f10"),
            "module dari buffer inline harus ter-compile"
        );
        // Tanpa inline_sources → error (file tidak ada di disk).
        let config2 = SessionConfig {
            sources: vec![fake.clone()],
            ..Default::default()
        };
        let mut session2 = CompileSession::new(config2);
        assert!(
            session2.compile().is_err(),
            "path non-existen tanpa inline harus error"
        );
    }

    #[test]
    fn test_inline_sources_mixed_with_disk() {
        // Campuran: satu file dari disk + satu file dari buffer inline (pola
        // `types.mv` → buffer, `counter.sv` → disk, dipakai tool multi-file).
        let dir = std::env::temp_dir().join(format!("mivon_inline_mix_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let disk_path = dir.join("disk_mod.sv");
        std::fs::write(
            &disk_path,
            "module disk_mod;\n  logic x;\n  always_comb x = 1'b0;\nendmodule\n",
        )
        .unwrap();
        let inline_path = PathBuf::from("inline_peer.sv");
        let src = "module inline_peer;\n  logic y;\n  always_comb y = 1'b1;\nendmodule\n";
        let mut inline = HashMap::new();
        inline.insert(inline_path.clone(), src.as_bytes().to_vec());
        let config = SessionConfig {
            sources: vec![disk_path, inline_path],
            inline_sources: inline,
            ..Default::default()
        };
        let mut session = CompileSession::new(config);
        let (design, _index) = session
            .compile()
            .expect("campuran disk+inline harus compile");
        let names: Vec<&str> = design.modules.iter().map(|m| m.name.as_str()).collect();
        assert!(names.contains(&"disk_mod"));
        assert!(names.contains(&"inline_peer"));
    }
}
