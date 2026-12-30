use std::collections::HashMap;

use super::util::*;
use mivon_ast::const_eval_ext::{eval_cval_full, eval_param_default_full, CVal, SField};
use mivon_ast::types::const_eval_with_params;
use mivon_ast::*;
use mivon_core::diagnostics::diagnostic::{
    DiagCode, DiagLevel, DiagSink, Diagnostic, RuntimeContext, SourceSnippet,
};
use mivon_core::error::SimError;
use mivon_core::intern::Symbol;
pub mod elab_core;
pub mod elab_orchestrate;
pub mod elab_params;
pub mod ext;
pub mod flatten;

/// Flatten nested array-literal `Concat` ke daftar elemen row-major (F39).
/// `elems` = elemen terluar `'{...}`; `dims` = seluruh dimensi unpacked
/// (`array_dims` sinyal). Contoh: dims [2,2] dan `'{'{1,2},'{3,4}}` →
/// [1,2,3,4]. Daftar datar (`'{1,2,3,4}` dengan len == produk dims) juga
/// diterima: flat index == elemen row-major. Struktur yang tidak cocok
/// (panjang salah / bercampur) → None (pemanggil jatuh ke write utuh).
fn flatten_array_init<'a>(elems: &'a [Expr], dims: &[usize]) -> Option<Vec<&'a Expr>> {
    if dims.is_empty() {
        return None;
    }
    if elems.len() == dims.iter().product::<usize>() {
        // Daftar datar menutupi semua elemen — flat langsung.
        return Some(elems.iter().collect());
    }
    if elems.len() != dims[0] {
        return None;
    }
    // Bersarang: tiap elemen = Concat untuk sisa dims.
    let mut out: Vec<&Expr> = Vec::with_capacity(dims.iter().product());
    for e in elems {
        match e {
            Expr::Concat(inner) => {
                let sub = flatten_array_init(inner, &dims[1..])?;
                out.extend(sub);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Format a prefix + integer counter into a Symbol without heap allocation.
/// Uses a stack buffer and writes the decimal number directly.
fn format_sym(prefix: &[u8], n: usize) -> Symbol {
    let mut buf = [0u8; 32];
    let plen = prefix.len().min(buf.len() - 1);
    buf[..plen].copy_from_slice(&prefix[..plen]);
    let mut i = n;
    let mut end = buf.len();
    loop {
        end -= 1;
        buf[end] = b'0' + (i % 10) as u8;
        i /= 10;
        if i == 0 {
            break;
        }
    }
    // Shift digits to right after prefix
    let dlen = buf.len() - end;
    let total = plen + dlen;
    buf.copy_within(end..end + dlen, plen);
    Symbol::intern(unsafe { std::str::from_utf8_unchecked(&buf[..total]) })
}

pub mod always;
pub mod classes;
pub mod diag;
pub mod elab_binary_unary;
pub mod elab_const_fold;
pub mod elab_expr_deep;
pub mod elab_expr_rest;
pub mod elab_imports;
pub mod elab_instance;
pub mod elab_package_func;
pub mod elab_randomize;
pub mod elab_stmt;
pub mod elab_substitute;
pub mod elab_sysfunc;
pub mod expr;
pub mod lvalue;
pub mod parallel_elab;
pub use parallel_elab::{ParallelElaborator, RayonElaborator, SerialElaborator};
pub mod params;
pub mod prepass;
pub mod sign;
pub mod stmt;
pub mod struct_lit;
pub mod timescale;
pub mod topo;
pub mod types;
pub mod vdhl;
pub mod vhdl;

#[cfg(test)]
mod elab_tests;

use mivon_ir::*;
use stmt::{lvalue_signal_id, propagate_context_width};

const BUILTIN_UVM_CLASSES: &[&str] = &[
    "uvm_object",
    "uvm_transaction",
    "uvm_component",
    "uvm_sequence_item",
    "uvm_tr_database",
    "uvm_tr_stream",
    "uvm_sequence",
    "uvm_sequencer",
    "uvm_driver",
    "uvm_monitor",
    "uvm_env",
    "uvm_agent",
    "uvm_scoreboard",
    "uvm_analysis_port",
    "uvm_analysis_imp",
    "uvm_analysis_export",
    "uvm_subscriber",
    "uvm_tlm_fifo",
    "uvm_seq_item_port",
    "uvm_test",
    "uvm_config_db",
    "uvm_report_object",
    "uvm_factory",
    "uvm_resource_db",
    // VERIF-03: uvm_cmdline_processor — singleton pembaca plusarg CLI.
    "uvm_cmdline_processor",
    // VERIF-12: uvm_printer / uvm_table_printer — format object jadi tabel.
    "uvm_printer",
    "uvm_table_printer",
    // VERIF-13: uvm_comparator / uvm_in_order_comparator — pembanding TLM.
    "uvm_comparator",
    "uvm_in_order_comparator",
    // VERIF-15: uvm_heartbeat — monitor liveness object.
    "uvm_heartbeat",
    // VERIF-04: uvm_root — singleton root + top-level component.
    "uvm_root",
    // VERIF-05: uvm_phase — handle phase (jump/get_name/skip).
    "uvm_phase",
    // VERIF-20 tahap 2: ovm_phase — alias OVM dikenali hierarchy.
    "ovm_phase",
    // VERIF-20: OVM compatibility — OVM class names map to UVM equivalents.
    "ovm_object",
    "ovm_component",
    "ovm_driver",
    "ovm_monitor",
    "ovm_sequencer",
    "ovm_sequence",
    "ovm_sequence_item",
    "ovm_env",
    "ovm_agent",
    "ovm_test",
    "ovm_scoreboard",
    "ovm_config_db",
    "ovm_factory",
    "ovm_report_object",
    "ovm_tlm_fifo",
    "ovm_analysis_port",
    "ovm_analysis_imp",
    "ovm_analysis_export",
    "ovm_subscriber",
];

/// Kumpulkan nama module yang diinstansiasi dari daftar ModuleItem,
/// MENURUNI generate block (If/For/Case/Items). Instansiasi di dalam
/// generate — raw AST maupun hasil partial expansion — wajib terlihat oleh
/// reachability analysis dari top; tanpa ini module yang sah (mis. ibex_decoder
/// di dalam ibex_id_stage) bisa salah di-flag unreachable dan di-prune.
/// LANG-08: ekstrak nama net (Ident polos / ScopedIdent sederhana) dari
/// ekspresi lhs/rhs `alias a = b;` → SignalId bila ada di top signal map.
/// Bit-select (`a[3]`) tidak didukung utk alias (bisa ditambah nanti).
fn net_expr_signal_id(expr: &mivon_ast::Expr, map: &HashMap<Symbol, SignalId>) -> Option<SignalId> {
    match expr {
        mivon_ast::Expr::Ident { name, .. } => map.get(name).copied(),
        // `pkg::net` scoped — peta signal top memakai nama polos; hanya
        // resolve bila nama cocok persis.
        mivon_ast::Expr::ScopedIdent { item, .. } => map.get(item).copied(),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElaborateMode {
    StrictSimulation,
    AnalysisRecovery,
}

/// ELAB-09: satu entri `defparam` terkumpul dari AST (IEEE 1800-2017 §23.11).
/// Dikumpulkan sekali di `elaborate()` (compilation-unit scope + semua
/// module body), diterapkan saat flatten per path instance absolut.
#[derive(Debug, Clone)]
pub struct DefParamEntry {
    /// `None` = compilation-unit scope (path absolut dari top module);
    /// `Some(M)` = dideklarasikan di module M (path relatif thd instance M).
    pub scope_module: Option<Symbol>,
    /// Segmen hierarki instance SEBELUM nama param
    /// (mis. `top.u_a[0]` → ["top", "u_a[0]"]; segmen indeks array disimpan
    /// sebagai teks `name[idx]` agar cocok dgn nama instance hasil ekspansi).
    pub path: Vec<Symbol>,
    /// Nama parameter yang di-override.
    pub param: Symbol,
    /// Nilai override — const-eval sederhana saat flatten.
    pub value: mivon_ast::Expr,
    /// Posisi deklarasi (diagnostic).
    pub line: usize,
    pub col: usize,
}

pub struct Elaborator {
    pub design: Design,
    pub modules: HashMap<Symbol, IrModule>,
    pub param_vals: HashMap<Symbol, i64>,
    /// Lebar bit parameter (ELAB-13): param_vals hanya menyimpan nilai,
    /// sehingga tanpa peta ini param 8'd1 di-emit sebagai Const 64 bit dan
    /// ekspresi seperti ~(a + P) melebar ke 64 bit. Diisi dari deklarasi
    /// param (range eksplisit > tipe eksplisit > lebar literal default);
    /// nama yang tidak ada di peta tetap 64 bit (perilaku lama).
    pub param_widths: HashMap<Symbol, usize>,
    /// ELAB-13 butir (7)/(15): lebar `$bits(param)` per module — aturan
    /// berbeda dari `param_widths` (tanpa cap 64, dtype via
    /// `DataType::width` sehingga `signed int` → 32, typedef → 64, range
    /// lebar → 128). Diisi dari deklarasi param saat elaborasi module.
    pub param_bits_widths: HashMap<Symbol, usize>,
    /// ELAB-13 (13): lebar ekspresi OVERRIDE param instance yang SEDANG
    /// dielaborasi (`#(.P(16'hABCD))` → P=16). Dipasang flatten dari
    /// `IrInstance.param_width_map` sebelum elaborasi child, dipulihkan
    /// sesudahnya. Hanya berlaku untuk param TANPA range/dtype — deklarasi
    /// eksplisit tetap mengikat lebar.
    pub instance_param_widths: HashMap<Symbol, usize>,
    /// ELAB-13 (13): signedness ekspresi OVERRIDE param instance
    /// (`#(.P(16'hABCD))` → unsigned). Paralel dengan `instance_param_widths`,
    /// dipakai `param_decl_signed` agar signedness param child ikut override
    /// (LRM 6.20.2) — termasuk saat IR (`param_is_signed`) dihitung.
    pub instance_param_signed: HashMap<Symbol, bool>,
    /// Lebar type param module yang SEDANG dielaborasi (nama → lebar bit
    /// efektif). Lihat inisialisasi di constructor untuk dokumentasi.
    pub cur_type_param_widths: HashMap<Symbol, usize>,
    pub cur_type_param_struct_fields: HashMap<Symbol, Vec<StructFieldInfo>>,
    /// Nama param bertipe SIGNED (int/integer/byte/.../sign-typed) pada module
    /// saat ini. IEEE 1800 §6.11 + §6.20: `localparam int X = -2` bersifat
    /// signed — tanpa ini, resolve param jadi `Const(u64,64)` UNSIGNED
    /// sehingga `X < 0` false dan `%0d` cetak 2^64-2 (probe p12f/p12g).
    pub param_is_signed: std::collections::HashSet<Symbol>,
    /// LANG-40: `let` declaration module saat ini (Symbol → LetDecl) — alias
    /// ekspresi scoped (IEEE 1800-2017 §11.12.2). Di-set per-module di
    /// elaborate_module_with_params_and_type; di-resolve elaborate_expr
    /// (ident untuk let tanpa parameter, FuncCall untuk let berparameter).
    pub let_decls: HashMap<Symbol, LetDecl>,
    /// LANG-10: deklarasi checker (nama → CheckerDecl) — dikumpulkan dari
    /// module items saat elaborate; instance checker di-resolve ke sini lalu
    /// assertion body di-drive dengan port binding.
    pub checker_decls: HashMap<Symbol, CheckerDecl>,
    /// ELAB-01 stage 3: paralel elaborator yang di-wire ke elab run loop.
    /// None = sequential baseline (SerialElaborator); Some(RayonElaborator)
    /// mengaktifkan evaluasi per-modul dengan rayon work-stealing.
    pub parallel_elaborator: Option<Box<dyn ParallelElaborator>>,
    /// ELAB-09: kumpulan `defparam` (IEEE 1800-2017 §23.11) — dikumpulkan
    /// dari compilation-unit scope (`scope_module = None`, path absolut dari
    /// top) dan module body (`scope_module = Some(M)`, path relatif terhadap
    /// instance M). Diterapkan saat flatten: path instance target dicocokkan
    /// dengan path hierarki penuh, lalu nilai di-merge ke `param_map`
    /// instance SEBELUM signature/needs_custom_params dihitung → child
    /// di-elaborasi ulang dengan override.
    pub defparams: Vec<DefParamEntry>,
    /// ELAB-09: dedup warning defparam per posisi (line, col). Module-scope
    /// defparam di-resolve per instance (module diinstansiasi N kali) →
    /// tanpa dedup, warning identik tercetak N kali (noise di desain besar).
    pub defparam_warned: std::collections::HashSet<(usize, usize)>,
    pub typedef_map: HashMap<Symbol, usize>,
    pub typedef_field_map: HashMap<Symbol, Vec<StructFieldInfo>>,
    /// Range + packed dims typedef module/package (untuk mengisi `packed_dims`
    /// signal bertipe UserDefined seperti `box_t` → `[4:0][4:0][W-1:0]`).
    pub typedef_dims: HashMap<Symbol, (Option<ExprRange>, Vec<ExprRange>)>,
    /// Nama typedef yang merupakan QUEUE (`typedef logic[7:0] Q [$];`) /
    /// DYNAMIC array (`typedef logic[7:0] A [];`). Dipakai saat membuat signal
    /// var/port bertipe `UserDefined(name)` agar dimodelkan sebagai queue/
    /// dynamic (storage bit-vector dinamis), bukan skalar.
    pub typedef_queue: std::collections::HashSet<Symbol>,
    pub typedef_dynamic: std::collections::HashSet<Symbol>,
    /// Sedang mengelaborasi `with` clause sebuah array manipulation method
    /// (`q.find with (item > 3)`, LRM 1800 §7.12.1). Saat true, identifier
    /// `item` di-resolve ke `IrExpr::HierRef("item")` (local runtime yang
    /// di-push evaluator ke `method_locals`), bukan E2001. Di-set/restore
    /// di `elaborate_with_clause`. `Cell` karena `elaborate_expr` bertipe
    /// `&self` (seperti `opt_stats`).
    pub with_item_bound: std::cell::Cell<bool>,
    /// Field struct dari TIPE ELEMEN receiver saat mengelaborasi `with`
    /// clause array method (`q.find with (item.x > 3)`). Di-set di
    /// `elaborate_with_clause` bila elemen queue/array adalah struct packed,
    /// lalu dipakai `MemberAccess` untuk mengubah `item.x` menjadi
    /// `ExprRangeSelect(HierRef("item"), msb, lsb)` (potong bit sesuai offset
    /// field, LRM 1800 §7.12.1). Kosong bila elemen bukan struct. `RefCell`
    /// karena `elaborate_expr` bertipe `&self`.
    pub with_item_fields: std::cell::RefCell<Vec<StructFieldInfo>>,
    pub package_symbols: HashMap<Symbol, HashMap<Symbol, PackageItem>>,
    /// Konstanta package ter-evaluasi (kualifikasi `pkg::name`): skalar & array.
    pub pkg_const_scalars: HashMap<Symbol, i64>,
    pub pkg_const_arrays: HashMap<Symbol, Vec<i64>>,
    /// Array-of-struct package parameter (key qualified `pkg::name` →
    /// vec of struct fields per element). Dipakai saat array indexing
    /// `pkg::ARRAY[idx]` untuk mengembalikan struct utuh, bukan scalar 0.
    pub pkg_array_structs: HashMap<Symbol, Vec<Vec<SField>>>,
    /// Index konstanta STRUCT package per base name (`name` → fields),
    /// dibangun SEKALI dari `pkg_const_scalars` (key `pkg::name.<field>`).
    /// Dipakai body-param loop untuk default param berbentuk ident
    /// (`Info = PartInfoDefault`) — lookup O(1), bukan scan map per param
    /// (bottleneck ~30k key × ribuan param di OpenTitan).
    pub pkg_struct_ref_index: HashMap<Symbol, Vec<SField>>,
    /// Context package global (qualified `pkg::name` + enum members) yang
    /// dihitung SEKALI per compile. Tidak bergantung pada module sehingga bisa
    /// dipakai bersama (clone) oleh semua module — menghindari rescan semua
    /// package + fixed-point 64 iterasi untuk tiap module (bottleneck di
    /// desain besar seperti OpenTitan).
    pub pkg_param_ctx: HashMap<Symbol, i64>,
    /// Context hasil `import pkg::*` / `import pkg::item` level $unit
    /// (unit_imports). Juga konstan antar-module sehingga dihitung sekali.
    pub unit_import_ctx: HashMap<Symbol, i64>,
    /// Nilai plain param per package (dengan base = context global package).
    /// Dipakai untuk `import pkg::item`/`pkg::*` milik module — menghindari
    /// evaluasi ulang default param package untuk tiap module.
    pub pkg_plain_params: HashMap<Symbol, HashMap<Symbol, i64>>,
    pub specialized_classes: std::cell::RefCell<Vec<ClassDecl>>,
    pub diag_sink: DiagSink,
    /// F28: job alias hier port interface (port_name, iface_name, inst_name)
    /// yang dikumpulkan saat flatten — diproses POST-pass di flatten_instances
    /// agar tidak bergantung pada urutan sub_instances (instance interface
    /// boleh muncul setelah child module di AST).
    pub iface_alias_jobs: std::cell::RefCell<Vec<(Symbol, Symbol, Symbol)>>,
    /// Package tempat function sedang di-inline. Dipakai untuk resolve fungsi
    /// saudara plain-name di body function (mis. `mubi4_and` dipanggil di dalam
    /// `mubi4_and_hi`) tanpa perlu import eksplisit di module.
    pub inline_func_pkg: std::cell::Cell<Option<Symbol>>,
    /// Peta (nama function → package asal) untuk fungsi package yang disalin ke
    /// body module via `import pkg::func`. Dipakai resolve fungsi saudara yang
    /// dipanggil di dalam body function yang di-inline (AST inline pass).
    pub func_source_pkg: HashMap<Symbol, HashMap<Symbol, Symbol>>,
    pub source_lines: Vec<String>,
    pub source_file: String,
    /// Cache hasil `find_name_in_source` per nama (pure function dari
    /// source_lines). Nama yang sama di-query berkali-kali (mis. pesan error
    /// `'X' not found in parameter context` untuk parameter yang sama di
    /// banyak module) — tanpa cache, setiap query meng-scan 1.1M baris merged
    /// source (~1.5-2s) yang menjadi bottleneck terbesar di desain besar.
    pub source_name_loc: std::cell::RefCell<HashMap<Symbol, (usize, usize)>>,
    /// Cache hasil `find_literal_in_source` — hasilnya KONSTAN per source
    /// (targets literal tetap, message tidak memengaruhi hasil). Sebelumnya
    /// dihitung ulang untuk SETIAP panggilan fallback error-path
    /// (elab_diag_at line=0,col=0 → nama tidak plausibel → literal scan):
    /// desain besar (OpenTitan) memicu ribuan panggilan × scan penuh 1.1M
    /// baris merged source (~1.5-2s per panggilan) → run terlihat hang
    /// (100% CPU, tidak pernah selesai). Memoize SEKALI per Elaborator
    /// (source_lines immutable selama elaborasi).
    pub source_literal_loc: std::cell::RefCell<Option<(usize, usize)>>,
    /// SIM-29: peta baris statement untuk line coverage exclusion — key
    /// `format!("{}.{:?}", process_name, discriminant)` SAMA dengan key
    /// `record_line_hit` di engine. Diisi saat menerjemahkan statement
    /// (elaborate_stmt) dari AST via `expr_location`; disalin ke IrDesign
    /// di akhir `elaborate`. RefCell karena `elaborate_stmt` menerima `&self`.
    pub stmt_lines: std::cell::RefCell<HashMap<Symbol, usize>>,
    /// SIM-29: nama proses yang sedang dielaborasi (untuk key stmt_lines).
    pub current_proc_name: std::cell::RefCell<Option<Symbol>>,
    pub current_module: Option<Symbol>,
    /// Faktor skala delay per module (LRM 1800-2017 §19.8).
    ///
    /// Tick simulasi mivon memakai satuan DASAR (finest) design. Dulu
    /// `design.timescale` diambil dari directive TERAKHIR, jadi `#5` di module
    /// `1us/1ns` ikut diskalakan seolah 5 tick basis `1us` (atau `1ns`),
    /// padahal LRM: satuan delay milik module itu sendiri.
    ///
    /// `module_delay_scale: module → faktor` (1 = sudah basis). Delay
    /// `IrStmt::Delay` dikali faktor ini saat elaborasi. Key `None`/tak
    /// terdaftar = 1 (fallback kompatibilitas).
    pub module_delay_scale: std::collections::HashMap<Symbol, u64>,
    /// Set module reachable dari top (F38). Error elaborasi di module yang
    /// TIDAK ada di set ini (TB/DV terpisah, dependensi hilang) di-downgrade
    /// ke warning agar tidak memblokir cone RTL yang valid.
    pub reachable: std::collections::HashSet<Symbol>,
    /// Module yang di-instansiasi minimal sekali TANPA override parameter
    /// (default param dipakai) — hanya module inilah yang IR default-nya
    /// benar-benar dipakai simulasi. Module di LUAR set ini hanya pernah
    /// di-elaborasi ulang dengan override instance saat flatten; error
    /// elaborasi default-nya (mis. `CVA6Cfg` kosong → `VpnLen/PtLevels` =
    /// 0/0 di `cva6_tlb`) bersifat palsu dan di-downgrade ke warning agar
    /// tidak memblokir simulasi. Diisi di `elaborate()` sebelum loop topo.
    pub default_used_modules: std::collections::HashSet<Symbol>,
    /// Top-level tidak bisa di-resolve secara unik (multiple candidate tops,
    /// circular hierarchy, atau root module tidak ada) dan fallback recovery
    /// terpaksa dipakai. Dipakai main.rs untuk menonaktifkan simulasi/VCD:
    /// mode analisis berhasil (diagnostik dilaporkan), tapi desain tidak
    /// boleh disimulasikan dari modul tebakan.
    pub recovered: bool,
    // ── Incremental elaboration cache ──
    /// Global cache: signature → cached IrModule (session-wide)
    pub module_cache: HashMap<u64, IrModule>,
    /// Stats for profiling
    pub cache_hits: usize,
    pub cache_misses: usize,
    // ── Instance param-IR cache (flatten) ──
    /// Cache IR hasil `elaborate_module_with_params_and_type` per
    /// (module_name, param override signature). OpenTitan punya ribuan
    /// instance dengan override IDENTIK (mis. `prim_buf #(.W(8))` dipakai
    /// puluhan kali) — tanpa cache, setiap instance meng-clone AST + resolve
    /// 62k-ctx + elaborasi penuh ulang. Dengan cache, pekerjaan berat hanya
    /// dilakukan SEKALI per signature unik. Dibatasi (bounded) agar memori
    /// tidak membengkak pada desain dengan ribuan signature berbeda.
    pub param_ir_cache: HashMap<(Symbol, u64), IrModule>,
    /// AST modul SEBELUM expand generate (hanya untuk modul yang punya param
    /// DAN generate block). `expand_all_generates` memutasi
    /// `design.modules` in-place memakai nilai param DEFAULT — sehingga
    /// instance dengan override (`.W(8)`) meng-clone AST yang generate-nya
    /// sudah ter--expand dengan nilai default (bug: `gen_sub #(.W(8))` dgn
    /// `for (gi=0; gi<W...)` hanya ter-expand 4 iterasi). Snapshot ini
    /// dipakai flatten saat re-elaborasi per signature param.
    pub pristine_param_modules: HashMap<Symbol, Module>,
    /// Statistik optimasi untuk cache pipeline (db.md "6. optimize/",
    /// "10. expression/") — const fold, loop unroll, evaluasi ekspresi.
    pub opt_stats: super::util::OptStats,
    // Debug per-module (DBG_ELAB_STEP): kumulatif assign-context-width utk
    // mengidentifikasi bottleneck 221ms/assign rv_core_ibex (10 assign ~2s).
    pub(crate) dbg_apply_us: std::cell::Cell<u64>,
    pub(crate) dbg_apply_n: std::cell::Cell<u64>,
    /// Cache nama DPI import dari design (dihitung SEKALI di constructor).
    /// Dipakai oleh is_dpi check di expr.rs/stmt.rs untuk menentukan apakah
    /// function tak dikenal harus di-degrade ke DPI stub. Tanpa cache ini,
    /// mem::take(&mut self.design.modules) di elaboration loop mengosongkan
    /// modules → is_dpi selalu false → semua DPI function jadi hard error E3001.
    pub dpi_import_names: std::collections::HashSet<Symbol>,
    /// Index `module name → index di design.modules`, dibangun SEKALI di
    /// `elaborate()` sebelum loop elaborasi. design.modules TIDAK berubah
    /// selama loop, jadi index aman di-reuse. Sebelumnya di-rebuild untuk
    /// SETIAP module di `elaborate_module_with_params_and_type` → O(n²)
    /// (4002 module × 4002 insert = 16M hash insert ≈ 62% total instruction
    /// elaborate di desain besar — confirmed callgrind demo3200 4.8G instr).
    pub module_idx: HashMap<Symbol, usize>,
    /// Named sequence declarations: name → (args, SvaSeqExpr)
    pub sequence_decls: HashMap<Symbol, (Vec<ParamDecl>, SvaSeqExpr)>,
    /// Named property declarations: name → (args, SvaPropExpr)
    pub property_decls: HashMap<Symbol, (Vec<ParamDecl>, SvaPropExpr)>,
}

/// Traverse statements secara rekursif dan kumpulkan deklarasi procedural lokal
/// (`int index_x1;` di dalam always/initial block). Parser menyimpannya sebagai
/// `Stmt::NamedBlock` dengan `decls` — variabel ini wajib terdaftar di
/// signal_map agar referensi di dalam loop yang di-unroll bisa di-resolve.
pub(crate) fn collect_procedural_decls(stmts: &[Stmt], out: &mut Vec<Decl>) {
    for s in stmts {
        match s {
            Stmt::NamedBlock { stmts, decls, .. } => {
                out.extend(decls.iter().cloned());
                collect_procedural_decls(stmts, out);
            }
            Stmt::Block { stmts } => collect_procedural_decls(stmts, out),
            Stmt::IfElse {
                true_branch,
                false_branch,
                ..
            }
            | Stmt::UniqueIf {
                true_branch,
                false_branch,
                ..
            }
            | Stmt::PriorityIf {
                true_branch,
                false_branch,
                ..
            } => {
                collect_procedural_decls(std::slice::from_ref(true_branch), out);
                if let Some(fb) = false_branch {
                    collect_procedural_decls(std::slice::from_ref(fb), out);
                }
            }
            Stmt::Case { items, default, .. }
            | Stmt::CaseX { items, default, .. }
            | Stmt::CaseZ { items, default, .. }
            | Stmt::StmtCase { items, default, .. }
            | Stmt::UniqueCase { items, default, .. }
            | Stmt::PriorityCase { items, default, .. }
            | Stmt::Unique0Case { items, default, .. }
            | Stmt::CaseInside { items, default, .. } => {
                for item in items {
                    collect_procedural_decls(std::slice::from_ref(&item.stmt), out);
                }
                if let Some(d) = default {
                    collect_procedural_decls(std::slice::from_ref(d), out);
                }
            }
            Stmt::LoopForever { stmts } | Stmt::LoopWhile { stmts, .. } => {
                collect_procedural_decls(stmts, out);
            }
            Stmt::DoWhile { stmts, .. } => collect_procedural_decls(stmts, out),
            Stmt::LoopFor { stmts, .. } => collect_procedural_decls(stmts, out),
            Stmt::Repeat { stmts, .. } => collect_procedural_decls(stmts, out),
            Stmt::Delay { stmt, .. } => collect_procedural_decls(std::slice::from_ref(stmt), out),
            Stmt::Wait { stmt: Some(s), .. } => {
                collect_procedural_decls(std::slice::from_ref(s), out);
            }
            Stmt::EventControl { stmt: Some(s), .. } => {
                collect_procedural_decls(std::slice::from_ref(s), out);
            }
            Stmt::ForeachLoop { stmts, .. } => collect_procedural_decls(stmts, out),
            Stmt::Assert {
                pass_stmt,
                fail_stmt,
                ..
            }
            | Stmt::Assume {
                pass_stmt,
                fail_stmt,
                ..
            }
            | Stmt::Expect {
                pass_stmt,
                fail_stmt,
                ..
            } => {
                if let Some(p) = pass_stmt {
                    collect_procedural_decls(std::slice::from_ref(p), out);
                }
                if let Some(f) = fail_stmt {
                    collect_procedural_decls(std::slice::from_ref(f), out);
                }
            }
            Stmt::Cover {
                pass_stmt: Some(p), ..
            } => {
                collect_procedural_decls(std::slice::from_ref(p), out);
            }
            Stmt::WaitOrder {
                fail_stmt: Some(f), ..
            } => {
                collect_procedural_decls(std::slice::from_ref(f), out);
            }
            Stmt::Fork { processes, .. } => {
                for p in processes {
                    collect_procedural_decls(std::slice::from_ref(p), out);
                }
            }
            Stmt::RandCase { items } => {
                for item in items {
                    collect_procedural_decls(std::slice::from_ref(&item.stmt), out);
                }
            }
            Stmt::RandSequence { productions } => {
                for prod in productions {
                    for item in &prod.items {
                        collect_procedural_decls(std::slice::from_ref(&item.value), out);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Cek apakah default param berbentuk ident yang mereferensikan konstanta
/// STRUCT package — ada di index `pkg_struct_ref_index` (base name → fields,
/// dibangun sekali dari key `pkg::name.<field>` di pkg_const_scalars).
/// Contoh: `parameter part_info_t Info = PartInfoDefault;` — `PartInfoDefault`
/// adalah parameter struct di `otp_ctrl_part_pkg`.
fn ident_refs_pkg_struct(expr: &Expr, index: &HashMap<Symbol, Vec<SField>>) -> bool {
    let base = match expr {
        Expr::Ident { name, .. } => name.as_str(),
        Expr::ScopedIdent { item, .. } => item.as_str(),
        _ => return false,
    };
    index.contains_key(&Symbol::intern(base))
}

/// Ambil fields struct untuk default param berbentuk ident yang
/// mereferensikan konstanta struct package — dari index package (O(1)).
fn pkg_struct_fields_for_ref(
    expr: &Expr,
    index: &HashMap<Symbol, Vec<SField>>,
) -> Option<Vec<SField>> {
    let base = match expr {
        Expr::Ident { name, .. } => name.as_str(),
        Expr::ScopedIdent { item, .. } => item.as_str(),
        _ => return None,
    };
    index.get(&Symbol::intern(base)).cloned()
}

fn check_instance_names_recursive(
    elab: &Elaborator,
    items: &[ModuleItem],
    seen: &mut std::collections::HashMap<Symbol, (usize, usize)>,
    module_name: &str,
) -> Result<(), SimError> {
    use mivon_ast::types::{GenerateItem, ModuleItem};
    for item in items {
        match item {
            ModuleItem::Instance(inst) => {
                if let Some((line, col)) = seen.get(&inst.instance_name) {
                    // Jika line dan col sama, kemungkinan instance ini adalah
                    // duplicate dari cache+parse (module items diproses dua kali),
                    // bukan duplicate sebenarnya. Abaikan.
                    if *line == inst.line && *col == inst.col {
                        continue;
                    }
                    let (_, disp_line) = elab.resolve_source_location(*line);
                    return Err(elab.elab_diag_at(
                        DiagCode::DuplicateDeclaration,
                        format!(
                            "instance '{}' sudah dideklarasikan di scope ini (deklarasi pertama di {}:{}) — nama instance harus unik dalam satu module (LRM §23.3.2)",
                            inst.instance_name, disp_line, col
                        ),
                        inst.line,
                        inst.col,
                    ));
                }
                seen.insert(inst.instance_name, (inst.line, inst.col));
            }
            ModuleItem::Generate(GenerateBlock { items: gb_items }) => {
                for gi in gb_items {
                    match gi {
                        GenerateItem::For { body_items, .. } => {
                            // Generate for loop: setiap iterasi memiliki scope
                            // tersendiri, jadi instance dengan nama yang sama di
                            // iterasi berbeda adalah LEGAL. Gunakan seen set
                            // terpisah untuk setiap generate for loop.
                            let mut inner_seen = std::collections::HashMap::new();
                            check_instance_names_recursive(
                                elab,
                                body_items,
                                &mut inner_seen,
                                module_name,
                            )?;
                        }
                        GenerateItem::If {
                            true_items,
                            false_items,
                            ..
                        } => {
                            check_instance_names_recursive(elab, true_items, seen, module_name)?;
                            check_instance_names_recursive(elab, false_items, seen, module_name)?;
                        }
                        GenerateItem::Case {
                            items: case_items,
                            default,
                            ..
                        } => {
                            for cgi in case_items {
                                check_instance_names_recursive(elab, &cgi.body, seen, module_name)?;
                            }
                            if let Some(default_items) = default {
                                check_instance_names_recursive(
                                    elab,
                                    default_items,
                                    seen,
                                    module_name,
                                )?;
                            }
                        }
                        GenerateItem::Items(inner_items) => {
                            check_instance_names_recursive(elab, inner_items, seen, module_name)?;
                        }
                    }
                }
            }
            ModuleItem::Gate(gate) => {
                if let Some(inst_name) = gate.instance_name {
                    if let Some((line, col)) = seen.get(&inst_name) {
                        if *line == gate.line && *col == gate.col {
                            continue;
                        }
                        let (_, disp_line) = elab.resolve_source_location(*line);
                        return Err(elab.elab_diag_at(
                            DiagCode::DuplicateDeclaration,
                            format!(
                                "instance '{}' sudah dideklarasikan di scope ini (deklarasi pertama di {}:{}) — nama instance harus unik dalam satu module (LRM §23.3.2)",
                                inst_name, disp_line, col
                            ),
                            gate.line,
                            gate.col,
                        ));
                    }
                    seen.insert(inst_name, (gate.line, gate.col));
                }
            }

            _ => {} // Item lain tidak berisi instance
        }
    }
    Ok(())
}
