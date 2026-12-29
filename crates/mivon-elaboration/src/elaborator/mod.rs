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

use stmt::{lvalue_signal_id, propagate_context_width};
use mivon_ir::*;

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

impl Elaborator {
    pub fn new(design: Design) -> Self {
        Self::with_source(design, Vec::new(), String::new())
    }

    /// F38: apakah module yang sedang di-elaborasi termasuk cone reachable
    /// dari top. False untuk TB/DV terpisah atau module dgn dependensi hilang
    /// — error-nya di-downgrade ke warning agar tidak memblokir cone valid.
    pub(crate) fn is_current_module_reachable(&self) -> bool {
        match self.current_module {
            Some(m) => self.reachable.contains(&m),
            None => true,
        }
    }

    /// True bila module yang sedang di-elaborasi TIDAK pernah dipakai dengan
    /// parameter default (selalu di-override instance) — IR default-nya tak
    /// pernah disimulasikan, jadi error elaborasi default (mis. pembagian 0
    /// dari config kosong) bersifat palsu dan cukup di-downgrade ke warning.
    /// Set kosong (tak ada instantiansi default di desain — desain kecil /
    /// semua instance ber-override): module yang DI-INSTANSIASI selalu
    /// ber-override (bila tidak set tak kosong) → true; module tak
    /// terinstansiasi (top) memakai IR default → false agar error nyata di
    /// top / module mati tetap dilaporkan (bukan didowngrade diam-diam).
    pub(crate) fn is_current_module_only_override_used(&self) -> bool {
        match self.current_module {
            Some(m) => {
                if self.default_used_modules.is_empty() {
                    self.design.modules.iter().any(|md| {
                        md.items.iter().any(|it| match it {
                            ModuleItem::Instance(inst) => inst.module_name == m,
                            _ => false,
                        })
                    })
                } else {
                    !self.default_used_modules.contains(&m)
                }
            }
            None => false,
        }
    }

    /// Fragment modules (implicit unit wrappers for include snippets like
    /// compare_helper.sv, abs.sv) have no real declarations; signals come
    /// from the enclosing context. All elaboration errors in these modules
    /// are downgraded to warnings (mirrors the parse-level fragment
    /// downgrade: files without real modules → non-blocking diagnostics).
    pub(crate) fn is_fragment_module(&self) -> bool {
        self.current_module
            .map(|m| m.as_str().starts_with("__unit__"))
            .unwrap_or(false)
    }

    /// Set module reachable dari top (BFS closure atas instance graph).
    /// Dipakai DUA kali: (a) PRE-expansion utk meng-gate generate expansion
    /// (hemat kerja di luar cone saat `--top`), (b) POST-expansion (block
    /// asli di elaborate) utk pruning main-elaborate + warning unreachable.
    /// Top eksplisit → closure darinya; tanpa top → kandidat root pertama
    /// (module yang tidak diinstansiasi module lain) — konsisten dgn
    /// pemilihan auto-top di bawah elaborate().
    pub(crate) fn compute_reachable_set(
        &self,
        top: Option<Symbol>,
        _include_warnings: bool,
    ) -> std::collections::HashSet<Symbol> {
        use std::collections::{HashSet, VecDeque};
        let module_map: HashMap<Symbol, &Module> =
            self.design.modules.iter().map(|m| (m.name, m)).collect();
        let all_names: HashSet<Symbol> = module_map.keys().copied().collect();
        let mut reachable: HashSet<Symbol> = HashSet::new();
        let mut queue: VecDeque<Symbol> = VecDeque::new();
        if let Some(ref t) = top {
            if all_names.contains(t) {
                queue.push_back(*t);
                reachable.insert(*t);
            }
        } else if let Some(cand) = {
            let mut instantiated: HashSet<Symbol> = HashSet::new();
            for m in &self.design.modules {
                let mut insts = Vec::new();
                topo::collect_instance_names(&m.items, &mut insts);
                for mn in insts {
                    instantiated.insert(mn);
                }
            }
            self.design
                .modules
                .iter()
                .find(|m| !instantiated.contains(&m.name))
        } {
            queue.push_back(cand.name);
            reachable.insert(cand.name);
        } else if let Some(first) = self.design.modules.first() {
            queue.push_back(first.name);
            reachable.insert(first.name);
        }
        while let Some(name) = queue.pop_front() {
            let mut insts = Vec::new();
            if let Some(module) = module_map.get(&name) {
                topo::collect_instance_names(&module.items, &mut insts);
            }
            // PRISTINE (belum ter-expand generate) module: `design.modules`
            // sudah di-expand dengan param DEFAULT, sehingga cabang generate
            // yang hanya aktif saat instance override param (mis.
            // `frontend`'s `else : ras_gen ras ...` saat CVA6Cfg.RASDepth != 0)
            // HILANG dari items ter-expand. Tanpa menelusuri pristine, module
            // seperti `ras` salah dianggap unreachable → di-prune → gagal
            // ditemukan saat re-elaborasi per override (bug E3001
            // "module or interface 'ras' not found").
            if let Some(pristine) = self.pristine_param_modules.get(&name) {
                topo::collect_instance_names(&pristine.items, &mut insts);
            }
            for mn in insts {
                if all_names.contains(&mn) && !reachable.contains(&mn) {
                    reachable.insert(mn);
                    queue.push_back(mn);
                }
            }
        }
        reachable
    }

    pub fn with_source(design: Design, source_lines: Vec<String>, source_file: String) -> Self {
        let mut package_symbols: HashMap<Symbol, HashMap<Symbol, PackageItem>> = HashMap::new();
        // First pass: collect directly declared items
        for pkg in &design.packages {
            let mut items = HashMap::new();
            for item in &pkg.items {
                let name = match item {
                    PackageItem::Param(p) => p.name,
                    PackageItem::Typedef(t) => t.name,
                    PackageItem::Function(f) => f.name,
                    PackageItem::Task(t) => t.name,
                    PackageItem::Class(c) => c.name,
                    PackageItem::Decl(d) => {
                        d.names.first().map(|v| v.name).unwrap_or(Symbol::EMPTY)
                    }
                    PackageItem::Import { .. } => continue,
                    PackageItem::Export { .. } => continue,
                    PackageItem::DpiImport(_) => continue,
                };
                items.insert(name, item.clone());
            }
            // Package dengan nama yang SAMA bisa muncul dari beberapa top
            // (OpenTitan: `tl_main_pkg` ada di top_darjeeling + top_earlgrey +
            // top_englishbreakfast dengan item yang BERBEDA — mis.
            // `ADDR_SPACE_ROM_CTRL0__ROM` hanya ada di copy darjeeling).
            // MODULE di-dedup "tie → definisi TERAKHIR" (lihat blok dedup
            // module); package harus konsisten dengan pilihan module, jadi
            // item yang berkonflik memakai definisi TERAKHIR (bukan
            // first-wins). Sebelumnya first-wins membuat package = varian
            // top PERTAMA di filelist (darjeeling) sedangkan module =
            // varian TERAKHIR (englishbreakfast) → `hw2reg.recov_err_code.
            // io_div4_measure_err.d` di clkmgr tidak ter-resolve (struct
            // `clkmgr_hw2reg_recov_err_code_reg_t` varian pertama cuma 5
            // field, tidak punya io_div4_measure_err) → E2001.
            let pkg_items = package_symbols.entry(pkg.name).or_default();
            for (k, v) in items {
                pkg_items.insert(k, v);
            }
        }
        // Second pass: resolve imports within packages
        let imports: Vec<(Symbol, Symbol, Symbol)> = design
            .packages
            .iter()
            .flat_map(|pkg| {
                pkg.items.iter().filter_map(|item| {
                    if let PackageItem::Import {
                        package,
                        item: import_item,
                    } = item
                    {
                        Some((pkg.name, *package, *import_item))
                    } else {
                        None
                    }
                })
            })
            .collect();
        for (pkg_name, source_pkg_name, import_item) in &imports {
            let source_items = package_symbols.get(source_pkg_name).cloned();
            if let Some(source_items) = source_items {
                if let Some(pkg_items) = package_symbols.get_mut(pkg_name) {
                    let names: Vec<Symbol> = if import_item == &Symbol::intern("*") {
                        source_items.keys().copied().collect()
                    } else {
                        vec![*import_item]
                    };
                    for name in names {
                        if let Some(source_item) = source_items.get(&name) {
                            pkg_items.entry(name).or_insert(source_item.clone());
                        }
                    }
                }
            }
        }
        // Third pass: resolve exports within packages (re-export items from other packages)
        let exports: Vec<(Symbol, Symbol, Symbol)> = design
            .packages
            .iter()
            .flat_map(|pkg| {
                pkg.items.iter().filter_map(|item| {
                    if let PackageItem::Export {
                        package,
                        item: export_item,
                    } = item
                    {
                        Some((pkg.name, *package, *export_item))
                    } else {
                        None
                    }
                })
            })
            .collect();
        for (pkg_name, source_pkg_name, export_item) in &exports {
            let source_items = package_symbols.get(source_pkg_name).cloned();
            if let Some(source_items) = source_items {
                if let Some(pkg_items) = package_symbols.get_mut(pkg_name) {
                    let names: Vec<Symbol> = if export_item == &Symbol::intern("*") {
                        source_items.keys().copied().collect()
                    } else {
                        vec![*export_item]
                    };
                    for name in names {
                        if let Some(source_item) = source_items.get(&name) {
                            pkg_items.entry(name).or_insert(source_item.clone());
                        }
                    }
                }
            }
        }

        // Evaluate package constants once (scalars + arrays + struct utuh)
        // eval_package_constants menerima referensi — tidak perlu clone map.
        let (pkg_const_scalars, pkg_const_arrays, pkg_struct_values, pkg_array_structs) =
            mivon_ast::const_eval_ext::eval_package_constants(&package_symbols);

        // Index konstanta STRUCT package: key `pkg::name.<field>` di
        // pkg_const_scalars → `name` → fields. Dibangun sekali agar body-param
        // loop bisa resolve `Info = PartInfoDefault` via lookup O(1).
        // SELAIN plain `name`, daftarkan juga qualified `pkg::name` agar
        // referensi ScopedIdent (`user_pkg::UCFG` sebagai arg fungsi package
        // mis. `build_config(user_pkg::UCFG)`) ikut ter-resolve.
        let mut pkg_struct_ref_index: HashMap<Symbol, Vec<SField>> = HashMap::new();
        for (k, v) in &pkg_const_scalars {
            let s = k.as_str();
            if let Some(idx) = s.rfind("::") {
                let pkg = &s[..idx];
                let after = &s[idx + 2..];
                if let Some(dot) = after.find('.') {
                    let base = &after[..dot];
                    let field = &after[dot + 1..];
                    // Field level-1 saja (key nested `base.sub.field` tidak
                    // menghasilkan pseudo-field).
                    if !base.is_empty() && !field.is_empty() && !field.contains('.') {
                        let entry = pkg_struct_ref_index
                            .entry(Symbol::intern(base))
                            .or_default();
                        if !entry
                            .iter()
                            .any(|f| f.name.map(|n| n.as_str() == field).unwrap_or(false))
                        {
                            entry.push(SField::named(Symbol::intern(field), CVal::Scalar(*v)));
                        }
                        // Varian qualified untuk lookup ScopedIdent.
                        let qentry = pkg_struct_ref_index
                            .entry(Symbol::intern(&format!("{}::{}", pkg, base)))
                            .or_default();
                        if !qentry
                            .iter()
                            .any(|f| f.name.map(|n| n.as_str() == field).unwrap_or(false))
                        {
                            qentry.push(SField::named(Symbol::intern(field), CVal::Scalar(*v)));
                        }
                    }
                }
            }
        }

        // Overlay struct package AKURAT di atas index skalar: `pkg_struct_ref_index`
        // dibangun dari key SKALAR `pkg::name.field` sehingga field bernilai
        // array/struct (mis. `PMPCfgRstVal: {64{64'h0}}`) HILANG — member access
        // `Cfg.PMPCfgRstVal` di fungsi package (build_config CVA6) gagal
        // "field not found in struct constant". `pkg_struct_values` menyimpan
        // nilai struct utuh dari evaluator package. Daftarkan kualifikasi
        // `pkg::name` + plain `name` (agar ident_refs_pkg_struct juga akurat).
        for (k, fields) in &pkg_struct_values {
            pkg_struct_ref_index.insert(*k, fields.clone());
            if let Some((_, base)) = k.as_str().rsplit_once("::") {
                pkg_struct_ref_index.insert(Symbol::intern(base), fields.clone());
            }
        }

        if std::env::var("DBG_ELAB").is_ok() {
            let gp = Symbol::intern("gpio_env_pkg");
            let dv = Symbol::intern("dv_utils_pkg");
            eprintln!("[DBG-ELAB] with_source: design.packages={} package_symbols={} gpio_env_pkg={} dv_utils_pkg={}", design.packages.len(), package_symbols.len(), package_symbols.contains_key(&gp), package_symbols.contains_key(&dv));
        }
        if std::env::var("DBG_ELAB").is_ok() {
            let mut pi_keys: Vec<&str> = pkg_const_scalars
                .keys()
                .filter(|k| {
                    k.as_str().contains("PartInfo") || k.as_str().contains("PartInfoDefault")
                })
                .map(|k| k.as_str())
                .collect();
            pi_keys.sort();
            eprintln!(
                "[DBG-ELAB] pkg_const_scalars keys with PartInfo ({}): {:?}",
                pi_keys.len(),
                &pi_keys[..pi_keys.len().min(12)]
            );
            eprintln!(
                "[DBG-ELAB] pkg_struct_ref_index len={} has PartInfo[0]={} has PartInfoDefault={}",
                pkg_struct_ref_index.len(),
                pkg_struct_ref_index.contains_key(&Symbol::intern("PartInfo[0]")),
                pkg_struct_ref_index.contains_key(&Symbol::intern("PartInfoDefault"))
            );
        }

        // Cache DPI import names SEKALI di constructor — self.design.modules
        // akan di-mem::take() saat elaboration loop, jadi is_dpi check harus
        // pakai cache ini (bukan scan self.design.modules yang sudah kosong).
        let dpi_import_names: std::collections::HashSet<Symbol> = design
            .modules
            .iter()
            .flat_map(|m| m.items.iter())
            .filter_map(|item| match item {
                ModuleItem::DpiImport(d) => Some(d.name),
                _ => None,
            })
            .collect();

        Elaborator {
            design,
            modules: HashMap::new(),
            param_vals: HashMap::new(),
            param_widths: HashMap::new(),
            param_bits_widths: HashMap::new(),
            instance_param_widths: HashMap::new(),
            instance_param_signed: HashMap::new(),
            param_is_signed: std::collections::HashSet::new(),
            let_decls: HashMap::new(),
            checker_decls: HashMap::new(),
            parallel_elaborator: None,
            defparams: Vec::new(),
            defparam_warned: std::collections::HashSet::new(),
            typedef_map: HashMap::new(),
            typedef_dims: HashMap::new(),
            typedef_queue: std::collections::HashSet::new(),
            typedef_dynamic: std::collections::HashSet::new(),
            with_item_bound: std::cell::Cell::new(false),
            with_item_fields: std::cell::RefCell::new(Vec::new()),
            typedef_field_map: HashMap::new(),
            package_symbols,
            pkg_const_scalars,
            pkg_const_arrays,
            pkg_array_structs,
            pkg_struct_ref_index,
            pkg_param_ctx: HashMap::new(),
            unit_import_ctx: HashMap::new(),
            pkg_plain_params: HashMap::new(),
            specialized_classes: std::cell::RefCell::new(Vec::new()),
            diag_sink: DiagSink::new(),
            iface_alias_jobs: std::cell::RefCell::new(Vec::new()),
            inline_func_pkg: std::cell::Cell::new(None),
            func_source_pkg: HashMap::new(),
            source_lines,
            source_file,
            source_name_loc: std::cell::RefCell::new(HashMap::new()),
            source_literal_loc: std::cell::RefCell::new(None),
            stmt_lines: std::cell::RefCell::new(HashMap::new()),
            current_proc_name: std::cell::RefCell::new(None),
            current_module: None,
            module_delay_scale: std::collections::HashMap::new(),
            // Lebar type param module yang SEDANG dielaborasi (nama → lebar
            // bit efektif, termasuk override instance). Dibaca
            // `resolve_cast_name_width` agar `T'(x)` tidak jatuh ke lebar 1
            // (data loss). Diinstal per-panggilan
            // `elaborate_module_with_params_and_type` (pola yang sama seperti
            // `current_module`: setiap elaborasi modul menimpa miliknya).
            cur_type_param_widths: HashMap::new(),
            cur_type_param_struct_fields: HashMap::new(),
            reachable: std::collections::HashSet::new(),
            default_used_modules: std::collections::HashSet::new(),
            recovered: false,

            module_cache: HashMap::new(),
            cache_hits: 0,
            cache_misses: 0,
            param_ir_cache: HashMap::new(),
            pristine_param_modules: HashMap::new(),
            opt_stats: super::util::OptStats::default(),
            dbg_apply_us: std::cell::Cell::new(0),
            dbg_apply_n: std::cell::Cell::new(0),
            dpi_import_names,
            module_idx: HashMap::new(),
            sequence_decls: HashMap::new(),
            property_decls: HashMap::new(),
        }
    }

    /// F85 (WIP): daftarkan deklarasi SVA `sequence` sebagai AST. Elaborasi
    /// ekspresi temporal ke IR belum diimplementasikan — deklarasi cukup
    /// disimpan agar build utuh; assertion temporal tetap di-skip (lihat
    /// `ModuleItem::PropertyAssert`).
    pub(crate) fn elaborate_sva_seq_expr(
        &self,
        expr: &SvaSeqExpr,
        _signal_map: &HashMap<Symbol, SignalId>,
        _signals: &[SignalInfo],
    ) -> Result<SvaSeqExpr, SimError> {
        Ok(expr.clone())
    }

    /// F85 (WIP): daftarkan deklarasi SVA `property` sebagai AST (lihat
    /// `elaborate_sva_seq_expr`).
    pub(crate) fn elaborate_sva_prop_expr(
        &self,
        expr: &SvaPropExpr,
        _signal_map: &HashMap<Symbol, SignalId>,
        _signals: &[SignalInfo],
    ) -> Result<SvaPropExpr, SimError> {
        Ok(expr.clone())
    }

    pub fn elaborate(
        &mut self,
        top_module: Option<&str>,
        mode: ElaborateMode,
    ) -> Result<IrDesign, SimError> {
        let elab_t0 = std::time::Instant::now();
        if std::env::var("DBG_ELAB").is_ok() {
            eprintln!(
                "[DBG-ELAB] elaborate() start (n_modules={})",
                self.design.modules.len()
            );
        }

        let reachable = self.prepare_design(top_module, elab_t0)?;
        // ── Incremental elaboration pass ──
        // 1. Compute structural checksums for all modules
        // 2. Compute topological order (children before parents)
        // 3. Compute dependency-aware signatures
        // 4. Check cache before each elaborate_module()

        let module_names: Vec<Symbol> = self.design.modules.iter().map(|m| m.name).collect();

        // Phase A: Compute structural checksums from design.modules directly (no clone needed)
        let mut struct_sigs: HashMap<Symbol, u64> = HashMap::new();
        for module in &self.design.modules {
            let sig = topo::compute_module_checksum(module);
            struct_sigs.insert(module.name, sig);
        }

        // Phase B: Compute topological order from design.modules directly
        let topo_order = topo::compute_topo_order(&self.design.modules, &module_names);

        // Phase C: Clone modules for elaboration (avoids borrow conflict with &mut self)
        let modules_snapshot: Vec<Module> = self.design.modules.clone();
        let snapshot_map: HashMap<Symbol, &Module> =
            modules_snapshot.iter().map(|m| (m.name, m)).collect();

        let mut dep_sigs: HashMap<Symbol, u64> = HashMap::new();

        if std::env::var("DBG_ELAB").is_ok() {
            eprintln!(
                "[DBG-ELAB] checksums+topo done in {}us (topo_len={})",
                elab_t0.elapsed().as_micros(),
                topo_order.len()
            );
        }
        // Bila `--top` diberikan: lewati elaborasi module yang tidak reachable
        // dari top (sudah diperingatkan sebagai unreachable di atas). Error di
        // module mati tidak memblokir simulasi cone yang valid.
        let prune_unreachable = top_module.is_some();
        // Modul yang di-instansiasi (di cone reachable) TANPA override
        // param/type param di mana pun memakai IR hasil elaborasi default —
        // bila elaborasi default gagal, itu error nyata. Modul yang SELALU
        // di-instansiasi dengan override (mis. `wt_axi_adapter` yang butuh
        // CVA6Cfg nyata; default `cva6_cfg_empty` → 0/0) akan di-elaborasi
        // ULANG saat flatten dengan param instance, sehingga kegagalan
        // elaborasi default bukan error fatal.
        let mut default_used: std::collections::HashSet<Symbol> = std::collections::HashSet::new();
        // Modul yang di-instansiasi (param apa pun). Dipakai agar downgrade
        // "hanya di-instansiasi dengan override" TIDAK berlaku untuk modul
        // yang tak pernah di-instansiasi (mis. top) — error elaborasi top
        // harus tetap error keras.
        let mut instantiated: std::collections::HashSet<Symbol> = std::collections::HashSet::new();
        for m in &self.design.modules {
            if !reachable.contains(&m.name) {
                continue;
            }
            for item in &m.items {
                if let ModuleItem::Instance(inst) = item {
                    instantiated.insert(inst.module_name);
                    let child_params_empty = snapshot_map
                        .get(&inst.module_name)
                        .map(|cm| cm.params.is_empty())
                        .unwrap_or(true);
                    let uses_default = (child_params_empty || inst.param_assigns.is_empty())
                        && inst.type_param_assigns.is_empty();
                    if uses_default {
                        default_used.insert(inst.module_name);
                    }
                }
            }
        }
        // Ekspos ke method elaborasi (dipakai untuk men-downgrade error
        // elaborasi DEFAULT yang palsu di module yang hanya di-instansiasi
        // dengan override — lihat `is_current_module_only_override_used`).
        self.default_used_modules = default_used.clone();
        for &mod_name in &topo_order {
            if prune_unreachable && !reachable.contains(&mod_name) {
                continue;
            }
            let module = snapshot_map.get(&mod_name).ok_or_else(|| {
                // Posisi deklarasi module dari design (1,1 kalau module
                // tambah-terpitungetic/recovery tanpa posisi).
                let (mline, mcol) = self
                    .design
                    .modules
                    .iter()
                    .find(|m| m.name == mod_name)
                    .map(|m| (m.line, m.col))
                    .unwrap_or((0, 0));
                self.elab_diag_at(
                    DiagCode::ModuleNotFound,
                    format!("module '{}' not found in snapshot", mod_name),
                    mline,
                    mcol,
                )
            })?;

            let structural = struct_sigs.get(&mod_name).copied().unwrap_or(0);

            // Combine with dependency (child) signatures
            let mut dep_aware = structural;
            for item in &module.items {
                if let ModuleItem::Instance(inst) = item {
                    if let Some(child_sig) = dep_sigs.get(&inst.module_name) {
                        dep_aware = mivon_core::checksum::combine_checksum(dep_aware, *child_sig);
                    }
                }
            }
            dep_sigs.insert(mod_name, dep_aware);

            // Check cache: if dependency-aware signature matches, skip elaboration
            if let Some(cached_ir) = self.module_cache.get(&dep_aware) {
                self.modules.insert(mod_name, cached_ir.clone());
                self.cache_hits += 1;
            } else {
                let mod_t0 = std::time::Instant::now();
                if std::env::var("DBG_ELAB").is_ok() {
                    eprintln!(
                        "[DBG-ELAB] >> elaborate module '{}' ({}/{})",
                        mod_name.as_str(),
                        self.cache_hits + self.cache_misses + 1,
                        topo_order.len()
                    );
                }
                match self.elaborate_module(module, &module_names) {
                    Ok(ir) => {
                        if std::env::var("DBG_ELAB").is_ok()
                            && mod_t0.elapsed().as_micros() > 100_000
                        {
                            eprintln!(
                                "[DBG-ELAB]   module '{}' elaborated in {}us",
                                mod_name.as_str(),
                                mod_t0.elapsed().as_micros()
                            );
                        }
                        self.module_cache.insert(dep_aware, ir.clone());
                        self.modules.insert(mod_name, ir);
                        self.cache_misses += 1;
                    }
                    Err(e) => {
                        // Module yang gagal elaborasi dilewati (tidak dimatikan
                        // seluruh elaborasi — desain parsial tetap bisa di-sim),
                        // TAPI dilaporkan sebagai ERROR (bukan warning): module
                        // yang di-skip tidak ikut disimulasikan, jadi ini bukan
                        // sekadar peringatan kosmetik. Teruskan Diagnostic ASLI
                        // dari error (sudah membawa source snippet
                        // file:line:col) sehingga posisi error tidak hilang.
                        let mut diag = e.to_diagnostic();
                        diag.level = DiagLevel::Error;
                        diag.code = DiagCode::ModuleNotFound;
                        diag.message = format!(
                            "module '{}' skipped due to elaboration error: {}",
                            mod_name, diag.message
                        )
                        .into();
                        // F38: module TIDAK reachable dari top (TB/DV terpisah,
                        // dependensi hilang) — downgrade ke warning agar error
                        // di module mati tidak memblokir cone RTL yang valid
                        // (semantik Verilator; konsisten dgn pruning `--top`).
                        if !reachable.contains(&mod_name) && !prune_unreachable {
                            diag.level = DiagLevel::Warning;
                            diag.code = DiagCode::UnusedSignal;
                            diag.message = format!(
                                "module '{}' is unreachable from top — elaboration issue treated as warning: {}",
                                mod_name, e
                            )
                            .into();
                        } else if instantiated.contains(&mod_name)
                            && !default_used.contains(&mod_name)
                        {
                            // Modul hanya di-instansiasi dengan override param —
                            // IR default tak pernah dipakai; elaborasi ulang
                            // dengan param instance terjadi saat flatten.
                            diag.level = DiagLevel::Warning;
                            diag.code = DiagCode::UnusedSignal;
                            diag.message = format!(
                                "module '{}' default-parameter elaboration failed but it is only instantiated with parameter overrides — deferred to specialization: {}",
                                mod_name, e
                            )
                            .into();
                        }
                        self.diag_sink.push(diag);
                    }
                }
            }
        }

        if std::env::var("DBG_ELAB").is_ok() {
            eprintln!(
                "[DBG-ELAB] module elaboration loop done in {}us (hits={} misses={})",
                elab_t0.elapsed().as_micros(),
                self.cache_hits,
                self.cache_misses
            );
        }

        // Elaborate interfaces as modules (ports + decls + processes), so
        // interface initial/always/assign blocks actually run inside the
        // flattened hierarchy. Falls back to a signal-only module if the
        // interface body references unsupported constructs.
        let interfaces_snapshot: Vec<Interface> = self.design.interfaces.clone();
        // Interface hanya dielaborasi bila direferensikan oleh module reachable
        // (instansiasi / tipe port / decl bertipe interface). Interface mati dari
        // DV/TB di-skip — error-nya tidak memblokir cone RTL yang valid.
        let referenced_ifaces: std::collections::HashSet<Symbol> = {
            let mut s = std::collections::HashSet::new();
            for m in &self.design.modules {
                if prune_unreachable && !reachable.contains(&m.name) {
                    continue;
                }
                let mut insts = Vec::new();
                topo::collect_instance_names(&m.items, &mut insts);
                for mn in insts {
                    s.insert(mn);
                }
                for port in &m.ports {
                    if let Some(name) = &port.dtype_name {
                        s.insert(*name);
                    }
                }
                for d in &m.decls {
                    if let DataType::UserDefined(name) = &d.dtype {
                        s.insert(*name);
                    }
                }
            }
            s
        };
        for iface in &interfaces_snapshot {
            if prune_unreachable && !referenced_ifaces.contains(&iface.name) {
                continue;
            }
            let synthetic = Module {
                name: iface.name,
                // Interface tersintesis — tanpa posisi deklarasi di source.
                line: 0,
                col: 0,
                ports: iface.ports.clone(),
                params: iface.params.clone(),
                decls: iface.decls.clone(),
                items: iface.items.clone(),
                // F84: interface → Module sintetik harus membawa satuannya.
                timescale: iface.timescale.clone(),
            };
            // Basis globalkomputasi ulang per-design (F84) dalam
            // `compute_module_delay_scales`; synthetic interface tak ada di
            // `design.modules`, jadi skalanya perlu dihitung di sini juga —
            // tanpa ini `current_delay_scale()` jatuh ke 1 dan delay interface
            // `1us` diperlakukan sebagai `1ns`.
            let iface_scale = self.delay_scale_for_unit(iface.timescale.as_ref());
            self.module_delay_scale.insert(iface.name, iface_scale);
            match self.elaborate_module(&synthetic, &module_names) {
                Ok(ir) => {
                    self.modules.insert(iface.name, ir);
                }
                Err(e) => {
                    let mut diag = e.to_diagnostic();
                    diag.level = DiagLevel::Error;
                    diag.code = DiagCode::ModuleNotFound;
                    diag.message = format!(
                        "interface '{}' skipped due to elaboration error: {}",
                        iface.name, diag.message
                    )
                    .into();
                    // F38: interface TIDAK dipakai oleh cone reachable —
                    // downgrade ke warning (sama seperti module unreachable).
                    if !reachable.contains(&iface.name) && !prune_unreachable {
                        diag.level = DiagLevel::Warning;
                        diag.code = DiagCode::UnusedSignal;
                        diag.message = format!(
                            "interface '{}' is unreachable from top — elaboration issue treated as warning: {}",
                            iface.name, e
                        )
                        .into();
                    }
                    self.diag_sink.push(diag);
                    self.modules.insert(
                        iface.name,
                        IrModule {
                            name: iface.name,
                            signals: Vec::new(),
                            inputs: vec![],
                            outputs: vec![],
                            inouts: vec![],
                            processes: vec![],
                            sub_instances: vec![],
                        },
                    );
                }
            }
        }

        if std::env::var("DBG_ELAB").is_ok() {
            eprintln!(
                "[DBG-ELAB] interfaces done in {}us",
                elab_t0.elapsed().as_micros()
            );
        }
        // Find top module
        let inst_graph = topo::build_inst_graph(&self.design);
        let mut instantiated_modules = std::collections::HashSet::new();
        for deps in inst_graph.values() {
            for d in deps {
                instantiated_modules.insert(*d);
            }
        }
        let candidate_tops: Vec<Symbol> = self
            .design
            .modules
            .iter()
            .map(|m| m.name)
            .filter(|name| !instantiated_modules.contains(name))
            .collect();

        if std::env::var("DBG_ELAB").is_ok() {
            eprintln!(
                "[DBG-ELAB] candidate_tops: {:?}",
                candidate_tops
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
            );
            for c in &candidate_tops {
                let cone = topo::module_cone_size(*c, &inst_graph);
                let score = topo::score_auto_top(*c, cone);
                eprintln!(
                    "[DBG-ELAB]   candidate: {} cone={} score={}",
                    c.as_str(),
                    cone,
                    score
                );
            }
        }

        let top_name = match top_module {
            Some(name) => {
                let sym = Symbol::intern(name);
                if !self.design.modules.iter().any(|m| m.name == sym) {
                    if mode == ElaborateMode::StrictSimulation {
                        return Err(self.elab_diag(
                            DiagCode::TopResolutionFailed,
                            format!(
                                "Unable to determine top-level design.\n\
                                 Simulation cancelled.\n\n\
                                 Reason:\n\
                                 • missing root module (requested top module '{}' not found in design)",
                                name
                            )
                        ));
                    }
                    self.recovered = true;
                }
                sym
            }
            None => {
                if candidate_tops.is_empty() {
                    if self.design.modules.is_empty() {
                        if mode == ElaborateMode::StrictSimulation {
                            return Err(self.elab_diag(
                                DiagCode::TopResolutionFailed,
                                "Unable to determine top-level design.\n\
                                 Simulation cancelled.\n\n\
                                 Reason:\n\
                                 • missing root module (no modules found in design)"
                                    .to_string(),
                            ));
                        }
                        self.recovered = true;
                        self.design
                            .modules
                            .first()
                            .map(|m| m.name)
                            .unwrap_or(Symbol::EMPTY)
                    } else {
                        if mode == ElaborateMode::StrictSimulation {
                            return Err(self.elab_diag(
                                DiagCode::TopResolutionFailed,
                                "Unable to determine top-level design.\n\
                                 Simulation cancelled.\n\n\
                                 Reason:\n\
                                 • circular hierarchy (all modules are instantiated by others)"
                                    .to_string(),
                            ));
                        }
                        self.recovered = true;
                        self.design
                            .modules
                            .first()
                            .map(|m| m.name)
                            .unwrap_or(Symbol::EMPTY)
                    }
                } else if candidate_tops.len() > 1 {
                    // Auto top resolution: pilih kandidat dengan skor unik
                    // tertinggi (cone transitif + sinyal nama). Design besar
                    // (filelist OpenTitan: chip SoC + ratusan testbench/bind)
                    // biasanya punya banyak candidate — heuristik ini memilih
                    // top yang PALING lengkap secara deterministik. Hanya bila
                    // ada pemenang unik; seri → perilaku lama (error/recovery).
                    let mut scored: Vec<(i64, Symbol)> = candidate_tops
                        .iter()
                        .map(|c| {
                            (
                                topo::score_auto_top(*c, topo::module_cone_size(*c, &inst_graph)),
                                *c,
                            )
                        })
                        .collect();
                    scored
                        .sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.as_str().cmp(b.1.as_str())));
                    let unique_winner = scored.len() >= 2 && scored[0].0 > scored[1].0;
                    if unique_winner {
                        scored[0].1
                    } else if mode == ElaborateMode::StrictSimulation {
                        let mut reason = "Unable to determine top-level design.\n\
                                          Simulation cancelled.\n\n\
                                          Reason:\n\
                                          • multiple candidate tops (auto-resolution tie):"
                            .to_string();
                        for cand in &candidate_tops {
                            reason.push_str(&format!("\n   - {}", cand.as_str()));
                        }
                        return Err(self.elab_diag(DiagCode::MultipleCandidateTops, reason));
                    } else {
                        self.recovered = true;
                        scored[0].1
                    }
                } else {
                    candidate_tops[0]
                }
            }
        };

        let mut top = match self.modules.remove(&top_name) {
            Some(m) => m,
            None => {
                if mode == ElaborateMode::StrictSimulation {
                    // Sertakan error elaborasi SPESIFIK module top (mis.
                    // instance duplikat) — tanpa ini pesan generik
                    // "unresolved instantiation" menyembunyikan penyebab asli.
                    let marker = format!("module '{}' skipped", top_name.as_str());
                    let specific: Option<String> = self
                        .diag_sink
                        .diagnostics()
                        .into_iter()
                        .rev()
                        .find(|d| d.is_error() && d.message.contains(&marker))
                        .map(|d| d.message.into_owned());
                    let mut reason = format!(
                        "Unable to determine top-level design.\n\
                         Simulation cancelled.\n\n\
                         Reason:\n\
                         • unresolved instantiation or compilation error in top module '{}'",
                        top_name.as_str()
                    );
                    if let Some(s) = specific {
                        reason.push_str(&format!("\n   • {}", s));
                    }
                    return Err(self.elab_diag(DiagCode::TopResolutionFailed, reason));
                }

                // Fallback only for AnalysisRecovery (Rule 2)
                self.recovered = true;
                let _total_modules = self.design.modules.len();
                let _success_modules = self.modules.len();

                // Explicit Recovery Mode warning (Rule 4)
                eprintln!(
                    "\nWARNING\n\n\
                     Top-level design not found.\n\n\
                     Recovered module:\n\n\
                         {}\n\n\
                     Recovery mode enabled.\n\n\
                     Simulation disabled.\n",
                    top_name.as_str()
                );

                let fallback = self
                    .design
                    .modules
                    .iter()
                    .filter_map(|m| self.modules.get(&m.name).cloned())
                    .next();
                match fallback {
                    Some(fb) => fb,
                    _ => {
                        return Err(self.elab_diag(
                            DiagCode::TopResolutionFailed,
                            format!(
                                "Unable to determine top-level design.\n\
                                 Simulation cancelled.\n\n\
                                 Reason:\n\
                                 • unresolved instantiation or compilation error in top module '{}'",
                                top_name.as_str()
                            )
                        ))
                    }
                }
            }
        };

        if std::env::var("DBG_ELAB").is_ok() {
            eprintln!(
                "[DBG-ELAB] top found in {}us",
                elab_t0.elapsed().as_micros()
            );
        }
        // Flatten instances: merge child module processes into the top module
        let hier_signal_map = self.flatten_instances(&mut top)?;

        // Post-flatten sensitivity fixup: inject HierRef signals into
        // combinational process sensitivity lists. `collect_sensitivity` (AST-level)
        // can't resolve hierarchical names like `uut.x` that only exist in
        // `hier_signal_map` after flatten.
        fix_hier_sensitivity(&mut top.processes, &hier_signal_map);

        // Merge specialized parameterized classes into design classes before elaboration
        {
            let mut specialized = self.specialized_classes.borrow_mut();
            for spec in specialized.drain(..) {
                if !self.design.classes.iter().any(|c| c.name == spec.name) {
                    self.design.classes.push(spec);
                }
            }
        }
        // Add package classes to design.classes so they're available for hierarchy walk
        for items in self.package_symbols.values() {
            for item in items.values() {
                if let PackageItem::Class(c) = item {
                    if !self
                        .design
                        .classes
                        .iter()
                        .any(|existing| existing.name == c.name)
                    {
                        self.design.classes.push(c.clone());
                    }
                }
            }
        }

        let mut classes = self.elaborate_classes()?;

        // Inject built-in __uvm_object and __uvm_component classes
        if !classes.contains_key(&Symbol::intern("__uvm_object")) {
            for cls in classes.values_mut() {
                let extends_str = cls.extends.map(|s| s.as_str());
                match extends_str {
                    Some("uvm_object") => cls.extends = Some(Symbol::intern("__uvm_object")),
                    Some("uvm_transaction") => {
                        // VERIF-17: uvm_transaction — kelas dasar uvm_sequence_item.
                        cls.extends = Some(Symbol::intern("__uvm_transaction"))
                    }
                    Some("uvm_component") => cls.extends = Some(Symbol::intern("__uvm_component")),
                    Some("uvm_sequence_item") => {
                        cls.extends = Some(Symbol::intern("__uvm_sequence_item"))
                    }
                    Some("uvm_sequence") => cls.extends = Some(Symbol::intern("__uvm_sequence")),
                    Some("uvm_sequencer") => cls.extends = Some(Symbol::intern("__uvm_sequencer")),
                    Some("uvm_driver") => cls.extends = Some(Symbol::intern("__uvm_driver")),
                    Some("uvm_monitor") => cls.extends = Some(Symbol::intern("__uvm_monitor")),
                    Some("uvm_env") => cls.extends = Some(Symbol::intern("__uvm_env")),
                    Some("uvm_agent") => cls.extends = Some(Symbol::intern("__uvm_agent")),
                    Some("uvm_scoreboard") => {
                        cls.extends = Some(Symbol::intern("__uvm_scoreboard"))
                    }
                    Some("uvm_analysis_port") => {
                        cls.extends = Some(Symbol::intern("__uvm_analysis_port"))
                    }
                    Some("uvm_analysis_imp") => {
                        cls.extends = Some(Symbol::intern("__uvm_analysis_imp"))
                    }
                    Some("uvm_analysis_export") => {
                        cls.extends = Some(Symbol::intern("__uvm_analysis_export"))
                    }
                    Some("uvm_subscriber") => {
                        cls.extends = Some(Symbol::intern("__uvm_subscriber"))
                    }
                    // VERIF-13: uvm_comparator / uvm_in_order_comparator.
                    Some("uvm_comparator") | Some("uvm_in_order_comparator") => {
                        cls.extends = Some(Symbol::intern("__uvm_comparator"))
                    }
                    // VERIF-15: uvm_heartbeat.
                    Some("uvm_heartbeat") => cls.extends = Some(Symbol::intern("__uvm_heartbeat")),
                    Some("uvm_tlm_fifo") => cls.extends = Some(Symbol::intern("__uvm_tlm_fifo")),
                    Some("uvm_seq_item_port") => {
                        cls.extends = Some(Symbol::intern("__uvm_seq_item_port"))
                    }
                    Some("uvm_test") => cls.extends = Some(Symbol::intern("__uvm_test")),
                    Some("uvm_config_db") => cls.extends = Some(Symbol::intern("__uvm_config_db")),
                    Some("uvm_event") => cls.extends = Some(Symbol::intern("__uvm_event")),
                    Some("uvm_barrier") => cls.extends = Some(Symbol::intern("__uvm_barrier")),
                    Some("uvm_report_object") => {
                        cls.extends = Some(Symbol::intern("__uvm_report_object"))
                    }
                    // OpenTitan DV: `dv_report_server extends uvm_default_report_server`
                    // (`uvm_report_server` di UVM asli extends uvm_report_object →
                    // uvm_object). Tanpa remap ini extends tak dikenal → super.new
                    // gagal (RT8001) saat sim.
                    Some("uvm_report_server") | Some("uvm_default_report_server") => {
                        cls.extends = Some(Symbol::intern("__uvm_report_object"))
                    }
                    Some("uvm_factory") => cls.extends = Some(Symbol::intern("__uvm_factory")),
                    Some("uvm_resource_db") => {
                        cls.extends = Some(Symbol::intern("__uvm_resource_db"))
                    }
                    _ => {}
                }
            }
            classes.insert(
                Symbol::intern("__uvm_object"),
                IrClassDef {
                    name: Symbol::intern("__uvm_object"),
                    extends: None,
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_report_object"),
                IrClassDef {
                    name: Symbol::intern("__uvm_report_object"),
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_component"),
                IrClassDef {
                    name: Symbol::intern("__uvm_component"),
                    extends: Some(Symbol::intern("__uvm_report_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_transaction"),
                IrClassDef {
                    name: Symbol::intern("__uvm_transaction"),
                    // VERIF-17: uvm_transaction extends uvm_object (per UVM 1.2).
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_sequence_item"),
                IrClassDef {
                    name: Symbol::intern("__uvm_sequence_item"),
                    // VERIF-17: uvm_sequence_item extends uvm_transaction (UVM 1.2).
                    extends: Some(Symbol::intern("__uvm_transaction")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_sequence"),
                IrClassDef {
                    name: Symbol::intern("__uvm_sequence"),
                    extends: Some(Symbol::intern("__uvm_sequence_item")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_sequencer"),
                IrClassDef {
                    name: Symbol::intern("__uvm_sequencer"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_driver"),
                IrClassDef {
                    name: Symbol::intern("__uvm_driver"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_monitor"),
                IrClassDef {
                    name: Symbol::intern("__uvm_monitor"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_scoreboard"),
                IrClassDef {
                    name: Symbol::intern("__uvm_scoreboard"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_analysis_port"),
                IrClassDef {
                    name: Symbol::intern("__uvm_analysis_port"),
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_analysis_imp"),
                IrClassDef {
                    name: Symbol::intern("__uvm_analysis_imp"),
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            // F23: uvm_analysis_export — passthrough port (connect + write
            // broadcast, data sama dengan analysis port). extends analysis port
            // sehingga is_uvm_analysis_port_hierarchy otomatis benar.
            classes.insert(
                Symbol::intern("__uvm_analysis_export"),
                IrClassDef {
                    name: Symbol::intern("__uvm_analysis_export"),
                    extends: Some(Symbol::intern("__uvm_analysis_port")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            // F23: uvm_tlm_fifo — FIFO TLM blocking put/get/peek + export
            // analysis internal (__uvm_fifo_export) utk `fifo.analysis_export`.
            classes.insert(
                Symbol::intern("__uvm_tlm_fifo"),
                IrClassDef {
                    name: Symbol::intern("__uvm_tlm_fifo"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_fifo_export"),
                IrClassDef {
                    name: Symbol::intern("__uvm_fifo_export"),
                    extends: Some(Symbol::intern("__uvm_analysis_export")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            // F24: uvm_seq_item_port — port driver↔sequencer. Method
            // get_next_item/item_done/try_next_item mendelegasi ke sequencer
            // yang di-connect (`connect(seqr)`). Blocking get_next_item
            // di-intercept block.rs (waiter keyed by sequencer).
            classes.insert(
                Symbol::intern("__uvm_seq_item_port"),
                IrClassDef {
                    name: Symbol::intern("__uvm_seq_item_port"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            // F22: uvm_subscriber — komponen penerima broadcast analysis port.
            // `new` di-dispatch builtin (auto-buat analysis_imp child + set
            // field `analysis_imp`); `write` user override jalan normal
            // (pattern override-check di method.rs); tanpa override → no-op.
            classes.insert(
                Symbol::intern("__uvm_heartbeat"),
                IrClassDef {
                    name: Symbol::intern("__uvm_heartbeat"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_comparator"),
                IrClassDef {
                    name: Symbol::intern("__uvm_comparator"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_subscriber"),
                IrClassDef {
                    name: Symbol::intern("__uvm_subscriber"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_env"),
                IrClassDef {
                    name: Symbol::intern("__uvm_env"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_agent"),
                IrClassDef {
                    name: Symbol::intern("__uvm_agent"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_test"),
                IrClassDef {
                    name: Symbol::intern("__uvm_test"),
                    extends: Some(Symbol::intern("__uvm_component")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_config_db"),
                IrClassDef {
                    name: Symbol::intern("__uvm_config_db"),
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_resource_db"),
                IrClassDef {
                    name: Symbol::intern("__uvm_resource_db"),
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            // F21: uvm_event — sinkronisasi trigger/wait antar komponen.
            // Method di-dispatch di builtin.rs execute_uvm_event_method;
            // blocking wait_trigger/wait_on di-block di block.rs (jalur AST).
            classes.insert(
                Symbol::intern("__uvm_event"),
                IrClassDef {
                    name: Symbol::intern("__uvm_event"),
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            // F21: uvm_barrier — sinkronisasi N-proses (threshold).
            classes.insert(
                Symbol::intern("__uvm_barrier"),
                IrClassDef {
                    name: Symbol::intern("__uvm_barrier"),
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
            classes.insert(
                Symbol::intern("__uvm_factory"),
                IrClassDef {
                    name: Symbol::intern("__uvm_factory"),
                    extends: Some(Symbol::intern("__uvm_object")),
                    type_params: vec![],
                    fields: vec![],
                    methods: vec![],
                    constraints: vec![],
                    rand_fields: vec![],
                    lets: vec![],
                    is_virtual: false,
                },
            );
        }

        self.detect_multi_driver_signals(&mut top)?;

        let top_signal_map: HashMap<Symbol, SignalId> = top
            .signals
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name, i))
            .collect();
        // LANG-08: net alias (IEEE 1800-2017 §10.9) — `alias a = b = c;`
        // menyatukan semua net dalam rantai jadi satu jaringan: resolve nama
        // net → SignalId, union-find, pilih canonical (id terkecil), simpan
        // peta member → canonical di IrDesign. Engine mer-direct read/write
        // member ke canonical (state.alias_redirect) sehingga menulis ke salah
        // satu terlihat di semua (short).
        let mut net_aliases: HashMap<SignalId, SignalId> = HashMap::new();
        if let Some(top_ast) = self.design.modules.iter().find(|m| m.name == top_name) {
            let mut parent: HashMap<SignalId, SignalId> = HashMap::new();
            for item in &top_ast.items {
                if let ModuleItem::NetAlias(pairs) = item {
                    for (lhs, rhs) in pairs {
                        let l_id = net_expr_signal_id(lhs, &top_signal_map);
                        let r_id = net_expr_signal_id(rhs, &top_signal_map);
                        if let (Some(a), Some(b)) = (l_id, r_id) {
                            // union-find (simple path-compression)
                            let root = |x: SignalId, p: &mut HashMap<SignalId, SignalId>| {
                                let mut cur = x;
                                while let Some(&n) = p.get(&cur) {
                                    cur = n;
                                }
                                let mut back = x;
                                while let Some(&n) = p.get(&back) {
                                    p.insert(back, cur);
                                    back = n;
                                }
                                cur
                            };
                            let ra = root(a, &mut parent);
                            let rb = root(b, &mut parent);
                            if ra != rb {
                                parent.insert(ra, rb); // ra → rb
                            }
                        }
                    }
                }
            }
            for member in top_signal_map.values().copied() {
                let mut cur = member;
                let mut hops = 0;
                while let Some(&n) = parent.get(&cur) {
                    cur = n;
                    hops += 1;
                    if hops > 64 {
                        break;
                    }
                }
                if cur != member {
                    net_aliases.insert(member, cur);
                }
            }
        }
        let covergroups =
            self.elaborate_covergroups(top_name.as_str(), &top_signal_map, &top.signals)?;
        let dpi_imports = self.elaborate_dpi_imports()?;

        let mut specify_items = Vec::new();
        for module in &self.design.modules {
            for item in &module.items {
                if let ModuleItem::Specify(sb) = item {
                    specify_items.extend(sb.items.clone());
                }
            }
        }

        // Collect recursive function declarations from module items for runtime evaluation
        let mut module_functions: HashMap<Symbol, mivon_ast::types::FunctionDecl> = HashMap::new();
        for module in &self.design.modules {
            for item in &module.items {
                if let ModuleItem::Func(f) = item {
                    module_functions.insert(f.name, f.clone());
                }
            }
        }
        // Package functions yang dipanggil runtime (fungsi dengan body statements,
        // bukan inline satu-return) didaftarkan dengan nama qualified `pkg::func`.
        for (pkg, items) in &self.package_symbols {
            for (name, item) in items {
                if let PackageItem::Function(f) = item {
                    let qualified = Symbol::intern(&format!("{}::{}", pkg.as_str(), name.as_str()));
                    module_functions
                        .entry(qualified)
                        .or_insert_with(|| f.clone());
                }
            }
        }

        // Error di satu tempat bersifat GLOBAL: dalam mode StrictSimulation,
        // kehadiran diagnostic error apa pun (statement gagal, module gagal
        // elaborasi, unresolved instantiation, dll) membuat elaborasi gagal
        // total → caller (compile_str / run) tahu design tidak valid dan tidak
        // boleh disimulasikan. AnalysisRecovery tetap lanjut (untuk index/
        // lint/report tanpa simulasi).
        if mode == ElaborateMode::StrictSimulation {
            let diags = self.diag_sink.diagnostics();
            if let Some(first_err) = diags.iter().find(|d| d.is_error()) {
                return Err(SimError::from_diagnostic(first_err));
            }
        }

        // Cache IR per-signature (flatten instance custom-param) hanya
        // dibutuhkan SELAMA elaborasi. Setelah IR final dibangun (di bawah),
        // lepaskan cache agar memori cone free untuk SIMULASI — pada desain
        // besar (top_earlgrey) duplikat IR ini ~ratusan MB-1GB, penyumbang
        // peak memori yang membuat OOM di mesin kecil (RAM 6GB).
        self.module_cache.clear();

        Ok(IrDesign {
            top,
            modules: std::mem::take(&mut self.modules),
            classes,
            covergroups,
            dpi_imports,
            hier_signal_map,
            udp_defs: self.design.udp_defs.clone(),
            specify_items,
            timescale: self.design.timescale.clone(),
            module_functions,
            source_lines: if self.source_lines.is_empty() {
                None
            } else {
                Some(std::mem::take(&mut self.source_lines))
            },
            source_file: if self.source_file.is_empty() {
                None
            } else {
                Some(self.source_file.clone())
            },
            pkg_scoped_consts: std::mem::take(&mut self.pkg_param_ctx),
            coverage_exclusions: Vec::new(),
            stmt_lines: self.stmt_lines.take(),
            net_aliases,
        })
    }

    /// Flush diagnostics from DiagSink and return them.
    pub fn flush_diagnostics(&self) -> Vec<Diagnostic> {
        self.diag_sink.diagnostics()
    }

    /// Prime the module cache from an existing cache (session-level persistence).
    pub fn set_cache(&mut self, cache: HashMap<u64, IrModule>) {
        self.module_cache = cache;
    }

    /// Take the module cache out for session-level storage after elaboration.
    pub fn take_cache(&mut self) -> HashMap<u64, IrModule> {
        std::mem::take(&mut self.module_cache)
    }
}

impl Elaborator {
    fn elaborate_module(
        &mut self,
        module: &Module,
        known_modules: &[Symbol],
    ) -> Result<IrModule, SimError> {
        self.current_module = Some(module.name);
        // ELAB-14: scope lebar param juga untuk jalur resolve/fold di sini
        // (localparam module di-const-fold SEBELUM elaborate_module_with_params
        // yang punya scope sendiri).
        let _param_width_scope = mivon_ast::const_eval::push_param_width_scope();
        // Semai lebar STATIS dulu: localparam di header di-const-fold SELAMA
        // resolve (sebelum nilai param final tersedia).
        mivon_ast::const_eval::set_param_widths(crate::util::param_util::static_param_widths(
            module,
            &HashMap::new(),
        ));
        let param_vals = self.resolve_param_values(module, &HashMap::new())?;
        mivon_ast::const_eval::set_param_widths(self.module_param_meta(module, &param_vals));
        let ir = self.elaborate_module_with_params(module, known_modules, &param_vals)?;
        // Ringkasan assign-context-width per module (DBG_ELAB_STEP).
        if std::env::var("DBG_ELAB_STEP").is_ok() && self.dbg_apply_n.get() > 0 {
            eprintln!(
                "[DBG-ASSIGN] {} assign_calls={} apply_us_total={} apply_ms={}",
                module.name.as_str(),
                self.dbg_apply_n.get(),
                self.dbg_apply_us.get(),
                self.dbg_apply_us.get().saturating_div(1000)
            );
            self.dbg_apply_us.set(0);
            self.dbg_apply_n.set(0);
        }
        Ok(ir)
    }

    /// ELAB-02 Stage 3: On-demand per-module elaboration.
    ///
    /// Elaborasi SATU module menurut nama tanpa mengelaborasi seluruh design.
    /// Berguna untuk LSP & partial simulation di mana hanya satu module yang
    /// dibutuhkan. Tidak elaborate dependensi (child module) — caller
    /// bertanggung jawab memastikan dependensi sudah elaborate bila diperlukan.
    /// Mengembalikan error bila module dengan nama tsb tidak ditemukan.
    pub fn elaborate_module_by_name(&mut self, name: &str) -> Result<IrModule, SimError> {
        let target = Symbol::intern(name);
        let module = self
            .design
            .modules
            .iter()
            .find(|m| m.name == target)
            .cloned()
            .ok_or_else(|| {
                SimError::elaborate(format!(
                    "module '{name}' not found for on-demand elaboration"
                ))
            })?;
        let known_modules: Vec<Symbol> = self.design.modules.iter().map(|m| m.name).collect();
        let ir = self.elaborate_module(&module, &known_modules)?;
        Ok(ir)
    }

    /// ELAB-02 Stage 4: On-demand per-signal elaboration.
    ///
    /// Elaborasi SATU sinyal menurut nama module + nama sinyal tanpa
    /// mengelaborasi seluruh design. Berguna untuk LSP & partial simulation
    /// di mana hanya satu sinyal yang dibutuhkan. Mengembalikan `SignalInfo`
    /// yang sudah di-resolve (width, kind, range, dll). Mengembalikan error
    /// bila module atau sinyal dengan nama tsb tidak ditemukan.
    pub fn elaborate_signal_by_name(
        &mut self,
        module_name: &str,
        signal_name: &str,
    ) -> Result<mivon_ir::SignalInfo, SimError> {
        let ir = self.elaborate_module_by_name(module_name)?;
        ir.signals
            .iter()
            .find(|s| s.name.as_str() == signal_name)
            .cloned()
            .ok_or_else(|| {
                SimError::elaborate(format!(
                    "signal '{signal_name}' not found in module '{module_name}' for on-demand elaboration"
                ))
            })
    }

    /// ELAB-03 Stage 1: Non-blocking (async) per-module elaboration.
    ///
    /// Menjalankan `elaborate_module_by_name` di latar belakang melalui
    /// `std::thread::spawn` sehingga caller tidak diblokir. Berguna untuk
    /// LSP & UI yang perlu tetap responsif saat elaborasi berlangsung.
    ///
    /// Mengembalikan `JoinHandle` yang bisa di-join untuk mendapatkan hasil.
    /// Stage 1 (stub): `std::thread::spawn`, tanpa tokio/async-await.
    /// Stage 2+: integrasi tokio + future/promise.
    pub fn elaborate_module_by_name_nonblocking(
        &mut self,
        name: &str,
    ) -> Result<std::thread::JoinHandle<Result<IrModule, SimError>>, SimError> {
        let target = Symbol::intern(name);
        let module = self
            .design
            .modules
            .iter()
            .find(|m| m.name == target)
            .cloned()
            .ok_or_else(|| {
                SimError::elaborate(format!(
                    "module '{name}' not found for non-blocking elaboration"
                ))
            })?;
        let known_modules: Vec<Symbol> = self.design.modules.iter().map(|m| m.name).collect();
        let design_clone = self.design.clone();

        let handle = std::thread::spawn(move || {
            let mut elab = Elaborator::new(design_clone);
            elab.elaborate_module(&module, &known_modules)
        });

        Ok(handle)
    }

    /// ELAB-03 Stage 2: Async per-module elaboration via tokio.
    ///
    /// Mirip `elaborate_module_by_name_nonblocking` tetapi menggunakan
    /// `tokio::task::spawn_blocking` sehingga hasilnya adalah `JoinHandle` dari tokio
    /// (bisa di-await di async context). Berguna untuk LSP server yang berjalan
    /// di tokio runtime.
    ///
    /// Hanya tersedia bila fitur `async-elab` diaktifkan (atau melalui root
    /// fitur `lsp` yang enable tokio).
    #[cfg(feature = "async-elab")]
    pub async fn elaborate_module_by_name_async(
        &mut self,
        name: &str,
    ) -> Result<Result<IrModule, SimError>, SimError> {
        let target = Symbol::intern(name);
        let module = self
            .design
            .modules
            .iter()
            .find(|m| m.name == target)
            .cloned()
            .ok_or_else(|| {
                SimError::elaborate(format!("module '{name}' not found for async elaboration"))
            })?;
        let known_modules: Vec<Symbol> = self.design.modules.iter().map(|m| m.name).collect();
        let design_clone = self.design.clone();

        let handle = tokio::task::spawn_blocking(move || {
            let mut elab = Elaborator::new(design_clone);
            elab.elaborate_module(&module, &known_modules)
        });

        handle.await.map_err(|e| {
            SimError::elaborate(format!("async elaboration task joined with error: {e}"))
        })
    }

    fn elaborate_module_with_params(
        &mut self,
        module: &Module,
        known_modules: &[Symbol],
        param_vals: &HashMap<Symbol, i64>,
    ) -> Result<IrModule, SimError> {
        self.elaborate_module_with_params_and_type(
            module,
            known_modules,
            param_vals,
            &HashMap::new(),
        )
    }

    fn elaborate_module_with_params_and_type(
        &mut self,
        module: &Module,
        known_modules: &[Symbol],
        param_vals: &HashMap<Symbol, i64>,
        type_param_overrides: &HashMap<Symbol, usize>,
    ) -> Result<IrModule, SimError> {
        // Konteks diagnostic module: SEMUA jalur (loop utama, flatten child
        // via flatten_instances_inner, interface sintetis) masuk lewat sini.
        // Sebelumnya hanya `elaborate_module` yang menyetel — flatten child
        // dipanggil LANGSUNG (tanpa elaborate_module) sehingga current_module
        // menyimpan module STALE dari pemanggilan sebelumnya → error port/
        // signal terlampir module yang salah (diag menyesatkan, mis. E3012
        // "port 'in_i'" atas nama interface JTAG_DV padahal port milik modul
        // lain yang sedang di-flatten).
        self.current_module = Some(module.name);
        // Nama sinyal scope module (port + `Module.decls`) — dipakai
        // `set_runtime_param_vals` untuk mengeluarkan nama tersebut dari
        // pandangan param runtime (ELAB-13 (19)/(20)). Dihitung SEKALI per
        // module: fungsi itu dipanggil 5x di bawah.
        let module_scope_signals = crate::util::param_util::module_scope_signal_names(module);
        // ELAB-14: scope lebar param untuk module ini (di-pop saat fungsi
        // selesai). `module_param_widths` mengisi scope ini sehingga
        // const-fold perbandingan (`P == 32'hFFFFFFFF`) memakai lebar
        // deklarasi param, bukan fallback 64 bit. Scope bersarang (flatten
        // child) otomatis terisolasi.
        let _param_width_scope = mivon_ast::const_eval::push_param_width_scope();
        // ELAB-13 (13): scope di atas menutupi override yang dipasang flatten;
        // re-set dari field elaborator agar `param_decl_signed` tetap
        // override-aware saat `param_is_signed`/IR dihitung.
        if !self.instance_param_widths.is_empty() {
            let mut ovr: HashMap<Symbol, (usize, bool)> = HashMap::new();
            for (k, w) in &self.instance_param_widths {
                let s = self.instance_param_signed.get(k).copied().unwrap_or(false);
                ovr.insert(*k, (*w, s));
            }
            mivon_ast::const_eval::set_instance_override_widths(ovr);
        }
        // Isi scope lebih awal: ekspansi generate (di bawah) memakai
        // const-fold SEBELUM `module_param_widths` dipanggil di akhir.
        mivon_ast::const_eval::set_param_widths(self.module_param_meta(module, param_vals));
        // LRM §23.3.2: nama instance harus UNIK dalam satu scope module.
        // Dua instance bernama sama di module yang sama = illegal (iverilog:
        // "'u1' has already been declared in this scope"). Cek HANYA instance
        // LANGSUNG `module.items` yang TIDAK ada di dalam generate block —
        // instance di dalam blok generate punya scope sendiri sehingga sah
        // berulang per iterasi (`g[0].u1`, `g[1].u1`).
        // Temuan fuzz (seed 35 vs iverilog): `sub u1(...); sub u1(...);`
        // dielaborasi tanpa error (hierarki punya path duplikat).
        {
            let mut seen: std::collections::HashMap<Symbol, (usize, usize)> =
                std::collections::HashMap::new();
            check_instance_names_recursive(self, &module.items, &mut seen, module.name.as_str())?;
        }
        use std::collections::HashSet;
        let dbg_step = std::env::var("DBG_ELAB_STEP").is_ok();
        let step_t0 = std::time::Instant::now();
        let step_ck = |name: &str, t0: &std::time::Instant| {
            if dbg_step {
                eprintln!(
                    "[DBG-STEP] {}: {} in {}us",
                    module.name.as_str(),
                    name,
                    t0.elapsed().as_micros()
                );
            }
        };
        let mut effective_params = param_vals.clone();

        // Process $unit parameters (top-level param declarations).
        // Nilai dinormalkan ke lebar/signedness deklarasinya — `parameter
        // signed UP = 8'hFF` di $unit harus -1, bukan 255 (ELAB-13 (11)).
        //
        // ELAB-13 (19): nilai $unit SELALU disuntik di sini, termasuk nama
        // yang juga dipakai sinyal module. Map ini dipakai const-fold (default
        // param, kondisi generate) — di konteks itu sinyal module bukan
        // konstanta sehingga `#(parameter W = L)` / `if (L == 99)` harus
        // melihat nilai $unit (iverilog: W=7, cabang else). Pemisahan untuk
        // jalur RUNTIME dilakukan `set_runtime_param_vals` (mengeluarkan nama
        // sinyal module dari `self.param_vals`) — lihat params.rs.
        for param in &self.design.unit_params {
            if !effective_params.contains_key(&param.name) {
                if let Some(expr) = &param.default {
                    if let Ok(val) = const_eval_with_params(expr, &effective_params) {
                        let val = crate::util::param_util::normalize_param_value(
                            param,
                            val,
                            &effective_params,
                        );
                        effective_params.insert(param.name, val);
                    }
                }
            }
        }

        // Process $unit imports (params) — iterasi langsung tanpa `collect`
        // (project besar: package bisa punya puluhan ribu item; mengumpulkan
        // Vec<&str> lalu get-per-key = alokasi + hash lookup berlebih per module).
        for (package, import_item) in &self.design.unit_imports {
            if let Some(pkg_items) = self.package_symbols.get(package) {
                let items: Box<dyn Iterator<Item = &PackageItem> + '_> =
                    if import_item.as_str() == "*" {
                        Box::new(pkg_items.values())
                    } else {
                        match pkg_items.get(import_item) {
                            Some(i) => Box::new(std::iter::once(i)),
                            None => Box::new(std::iter::empty()),
                        }
                    };
                for pkg_item in items {
                    if let PackageItem::Param(p) = pkg_item {
                        if !effective_params.contains_key(&p.name) {
                            if let Some(expr) = &p.default {
                                if let Ok(val) = const_eval_with_params(expr, &effective_params) {
                                    let val = crate::util::param_util::normalize_param_value(
                                        p,
                                        val,
                                        &effective_params,
                                    );
                                    effective_params.insert(p.name, val);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Process package imports: add package params + typedefs, collect in-module typedefs
        if std::env::var("DBG_ELAB").is_ok() && module.name.as_str() == "cheriot_regs_reg_top" {
            let imports: Vec<String> = module
                .items
                .iter()
                .filter_map(|item| match item {
                    ModuleItem::Import { package, item } => {
                        Some(format!("{}::{}", package.as_str(), item.as_str()))
                    }
                    _ => None,
                })
                .collect();
            eprintln!(
                "[DBG-ELAB] cheriot_regs_reg_top imports={:?} pkg_in_symbols={} pkg_plain_len={}",
                imports,
                self.package_symbols
                    .contains_key(&Symbol::intern("cheriot_reg_pkg")),
                self.pkg_plain_params
                    .get(&Symbol::intern("cheriot_reg_pkg"))
                    .map(|m| m.len())
                    .unwrap_or(0)
            );
        }
        for item in &module.items {
            match item {
                ModuleItem::Import {
                    package,
                    item: import_item,
                } => {
                    if let Some(pkg_items) = self.package_symbols.get(package) {
                        // Iterasi langsung tanpa `collect` (lihat komentar di atas).
                        let items: Box<dyn Iterator<Item = &PackageItem> + '_> =
                            if import_item.as_str() == "*" {
                                Box::new(pkg_items.values())
                            } else {
                                match pkg_items.get(import_item) {
                                    Some(i) => Box::new(std::iter::once(i)),
                                    None => Box::new(std::iter::empty()),
                                }
                            };
                        let mut struct_imports: Vec<(Symbol, DataType)> = Vec::new();
                        for pkg_item in items {
                            {
                                match pkg_item {
                                    PackageItem::Param(p)
                                        if !effective_params.contains_key(&p.name) =>
                                    {
                                        if let Some(expr) = &p.default {
                                            if let Ok(val) =
                                                const_eval_with_params(expr, &effective_params)
                                            {
                                                effective_params.insert(p.name, val);
                                            } else {
                                                // Default tidak bisa const-eval ke i64 (mis.
                                                // 128-bit token yang overflow i64, seperti
                                                // `RndCnstRawUnlockTokenHashed` di
                                                // lc_ctrl_token_pkg) — daftarkan 0 agar
                                                // plain name resolve dan desain tetap
                                                // elaborate. Nilai rujukan (konstanta token)
                                                // jarang dibandingkan dalam simulasi cone.
                                                effective_params.insert(p.name, 0);
                                            }
                                            if std::env::var("DBG_ELAB").is_ok()
                                                && p.name.as_str() == "CHERIOT_ALERT_TEST_OFFSET"
                                            {
                                                eprintln!(
                                                        "[DBG-ELAB] import param CHERIOT_ALERT_TEST_OFFSET inserted in module {}",
                                                        module.name.as_str()
                                                    );
                                            }
                                        }
                                    }
                                    PackageItem::Typedef(td) => {
                                        if !self.typedef_map.contains_key(&td.name) {
                                            let width = self.resolve_typedef_width_dims(
                                                &td.dtype,
                                                td.range.as_ref(),
                                                &td.extra_packed_dims,
                                                &effective_params,
                                            );
                                            self.typedef_map.insert(td.name, width);
                                            self.typedef_dims.insert(
                                                td.name,
                                                (td.range.clone(), td.extra_packed_dims.clone()),
                                            );
                                            // Direct field insert (td dipinjam dari
                                            // self.package_symbols → tak boleh method &mut self).
                                            if td.is_queue {
                                                self.typedef_queue.insert(td.name);
                                            }
                                            if td.is_dynamic {
                                                self.typedef_dynamic.insert(td.name);
                                            }
                                        }
                                        if matches!(
                                            &td.dtype,
                                            DataType::StructType { .. }
                                                | DataType::UnionType { .. }
                                        ) {
                                            struct_imports.push((td.name, td.dtype.clone()));
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        for (name, dtype) in struct_imports {
                            self.store_typedef_fields(name, &dtype);
                        }
                    }
                }
                ModuleItem::Typedef(td) => {
                    let width = self.resolve_typedef_width_dims(
                        &td.dtype,
                        td.range.as_ref(),
                        &td.extra_packed_dims,
                        &effective_params,
                    );
                    self.typedef_map.insert(td.name, width);
                    self.typedef_dims
                        .insert(td.name, (td.range.clone(), td.extra_packed_dims.clone()));
                    self.register_typedef_kind(td);
                    if matches!(
                        &td.dtype,
                        DataType::StructType { .. } | DataType::UnionType { .. }
                    ) {
                        self.store_typedef_fields(td.name, &td.dtype);
                    }
                }
                // LANG-08: nettype — daftarkan nama sebagai tipe (lebar = base
                // type × range) agar `mynet x;` ter-resolve (UserDefined →
                // typedef_map).
                ModuleItem::Nettype(nt) => {
                    let width = self.resolve_typedef_width_dims(
                        &nt.base,
                        nt.range.as_ref(),
                        &[],
                        &effective_params,
                    );
                    self.typedef_map.insert(nt.name, width);
                    self.typedef_dims
                        .insert(nt.name, (nt.range.clone(), vec![]));
                }
                _ => {}
            }
        }
        // Merge konstanta package + import module ke effective_params SUDAH
        // dikerjakan di collect_package_param_ctx (jalur resolve_param_values):
        //   - pkg_param_ctx   sudah memuat flatten_consts_into_ctx SEKALI
        //     (line build_pkg_param_ctx) — qualified + key array `name[i]`.
        //   - unit_import_ctx sudah memuat flatten $unit imports (delta).
        //   - module.items import di-flatten di collect_package_param_ctx.
        // Blok re-flatten di sini MENGULANG format!("{}[{}]") + Symbol::intern
        // untuk ribuan elemen konstanta per-module (bottleneck: 43% memcmp +
        // 28% Symbol::as_str di OpenTitan — interning berulang). Dihapus.
        self.param_widths = self.module_param_widths(module, &effective_params);
        self.param_bits_widths = self.module_param_bits_widths(module, &effective_params);
        // Signedness param module saat ini (IEEE §6.11): dipakai resolve
        // `Expr::Ident(parameter)` agar `localparam int X = -2` di-emit
        // sebagai IrExpr::Signed (bukan Const unsigned 64) — `X < 0` benar.
        // Juga dipakai kondisi generate-if (util/generate.rs).
        self.param_is_signed = self.module_param_signed_set(module);
        // ELAB-13 (13): lebar ekspresi override menimpa lebar deklarasi
        // (LRM 6.20.2) — `~P`/`$bits(P)` memakai lebar tipe override.
        for (k, w) in &self.instance_param_widths {
            self.param_widths.insert(*k, *w);
        }
        // ELAB-13: normalisasi nilai param UNSIGNED ke lebar deklarasinya
        // (setelah param_widths + signedness tersedia). Jalur const-fold
        // memakai nilai mentah, jadi `parameter [7:0] D = -1` harus menjadi
        // 255 (LRM 8'hFF), bukan -1/2^64-1.
        self.normalize_param_vals(&mut effective_params);
        self.set_runtime_param_vals(&module_scope_signals, &effective_params);
        // Context package GLOBAL (qualified `pkg::name` + enum member) sudah
        // dijamin ada di effective_params: param_vals selalu berasal dari
        // resolve_param_values → collect_package_param_ctx yang meng-clone
        // pkg_param_ctx (yang meng-flatten konstanta package). Merge loop
        // 63k-entry per module adalah no-op (semua key sudah ada) dan dihapus
        // (bottleneck di desain besar).
        // Pre-pass: process $unit typedefs (top-level typedefs outside any module)
        let unit_typedefs = self.design.unit_typedefs.clone();
        for td in &unit_typedefs {
            let width = self.resolve_typedef_width_dims(
                &td.dtype,
                td.range.as_ref(),
                &td.extra_packed_dims,
                &effective_params,
            );
            self.typedef_map.insert(td.name, width);
            self.typedef_dims
                .insert(td.name, (td.range.clone(), td.extra_packed_dims.clone()));
            self.register_typedef_kind(td);
            if matches!(
                &td.dtype,
                DataType::StructType { .. } | DataType::UnionType { .. }
            ) {
                self.store_typedef_fields(td.name, &td.dtype);
            }
        }
        // LANG-41: `nettype` di compilation-unit scope — daftarkan sebagai
        // tipe (lebar = base type × range) agar `mynet x;` di module mana pun
        // ter-resolve, sama seperti nettype di dalam module.
        let unit_items = self.design.unit_items.clone();
        for item in &unit_items {
            if let ModuleItem::Nettype(nt) = item {
                let width = self.resolve_typedef_width_dims(
                    &nt.base,
                    nt.range.as_ref(),
                    &[],
                    &effective_params,
                );
                self.typedef_map.insert(nt.name, width);
                self.typedef_dims
                    .insert(nt.name, (nt.range.clone(), vec![]));
            }
        }
        // Pre-pass: process $unit imports for typedefs.
        // `typedef_map` adalah cache GLOBAL (keyed by nama typedef) — typedef
        // package tidak bergantung pada param module, jadi cukup di-resolve
        // SEKALI. Guard cache mencegah resolve-ulang ribuan typedef untuk tiap
        // module (sebelumnya O(modules × typedef_package) di project besar).
        for (package, import_item) in &self.design.unit_imports {
            if let Some(pkg_items) = self.package_symbols.get(package) {
                let items: Box<dyn Iterator<Item = &PackageItem> + '_> =
                    if import_item.as_str() == "*" {
                        Box::new(pkg_items.values())
                    } else {
                        match pkg_items.get(import_item) {
                            Some(i) => Box::new(std::iter::once(i)),
                            None => Box::new(std::iter::empty()),
                        }
                    };
                for pkg_item in items {
                    if let PackageItem::Typedef(td) = pkg_item {
                        if !self.typedef_map.contains_key(&td.name) {
                            let width = self.resolve_typedef_width_dims(
                                &td.dtype,
                                td.range.as_ref(),
                                &td.extra_packed_dims,
                                &effective_params,
                            );
                            self.typedef_map.insert(td.name, width);
                            self.typedef_dims
                                .insert(td.name, (td.range.clone(), td.extra_packed_dims.clone()));
                            if td.is_queue {
                                self.typedef_queue.insert(td.name);
                            }
                            if td.is_dynamic {
                                self.typedef_dynamic.insert(td.name);
                            }
                        }
                    }
                }
            }
        }
        // Pre-pass: store struct/union fields for $unit import typedefs
        let unit_imports = self.design.unit_imports.clone();
        let typedef_imports: Vec<(Symbol, DataType)> = unit_imports
            .iter()
            .filter_map(|(package, import_item)| {
                self.package_symbols.get(package).and_then(|pkg_items| {
                    let names: Vec<Symbol> = if import_item.as_str() == "*" {
                        pkg_items.keys().copied().collect()
                    } else {
                        vec![*import_item]
                    };
                    names.iter().find_map(|name| {
                        if let Some(PackageItem::Typedef(td)) = pkg_items.get(name) {
                            if matches!(
                                &td.dtype,
                                DataType::StructType { .. } | DataType::UnionType { .. }
                            ) {
                                Some((td.name, td.dtype.clone()))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    })
                })
            })
            .collect();
        for (name, dtype) in &typedef_imports {
            self.store_typedef_fields(*name, dtype);
        }
        // Pre-pass: process package imports for typedefs before declaration processing
        // Pre-pass: process package imports for struct/union typedef fields
        let import_typedefs: Vec<(Symbol, DataType)> = module
            .items
            .iter()
            .filter_map(|item| {
                if let ModuleItem::Import {
                    package,
                    item: import_item,
                } = item
                {
                    self.package_symbols.get(package).and_then(|pkg_items| {
                        let names: Vec<Symbol> = if import_item.as_str() == "*" {
                            pkg_items.keys().copied().collect()
                        } else {
                            vec![*import_item]
                        };
                        names.iter().find_map(|name| {
                            let name_sym = *name;

                            if let Some(PackageItem::Typedef(td)) = pkg_items.get(&name_sym) {
                                if matches!(
                                    &td.dtype,
                                    DataType::StructType { .. } | DataType::UnionType { .. }
                                ) {
                                    Some((td.name, td.dtype.clone()))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        })
                    })
                } else {
                    None
                }
            })
            .collect();
        for (name, dtype) in &import_typedefs {
            let fields = self.compute_struct_fields(dtype);
            if !fields.is_empty() {
                self.typedef_field_map.entry(*name).or_insert(fields);
            }
        }

        // ── Daftarkan lebar typedef ke konteks parameter ──
        // `$bits(typedef)` / `$size(typedef)` / scoped `pkg::typedef` dipakai
        // dalam konstanta (Replicate count, instance range, generate-if, cast
        // `type'(x)`). const_eval_with_params hanya melihat param_vals, jadi
        // nama typedef harus terdaftar di sini agar tidak jatuh ke
        // "'X' not found in parameter context" (E9001 tanpa lokasi).
        // Nama param asli menang (entry().or_insert) — typedef hanya mengisi
        // slot kosong. typedef_map adalah global lintas module; over-collection
        // aman (nama typedef jarang bentrok dgn nama param lokal).
        let typedef_width_regs: Vec<(Symbol, i64)> = self
            .typedef_map
            .iter()
            .map(|(name, &w)| (*name, w as i64))
            .collect();
        for (name, w) in &typedef_width_regs {
            effective_params.entry(*name).or_insert(*w);
        }
        // Qualified `pkg::typedef` juga didaftarkan (mis. `kmac_pkg::app_ses_config_t`
        // di otbn_kmac_if) — const_eval ScopedIdent mencoba qualified key dulu.
        // Kumpulkan nama dulu (borrow &self selesai) lalu insert ke effective_params.
        let mut qual_typedef_regs: Vec<(Symbol, i64)> = Vec::new();
        for (pkg, items) in &self.package_symbols {
            for (name, item) in items {
                if let PackageItem::Typedef(td) = item {
                    let width = self.typedef_map.get(&td.name).copied().unwrap_or(1) as i64;
                    qual_typedef_regs.push((
                        Symbol::intern(&format!("{}::{}", pkg.as_str(), name.as_str())),
                        width,
                    ));
                }
            }
        }
        for (qn, w) in &qual_typedef_regs {
            effective_params.entry(*qn).or_insert(*w);
        }

        // Resolve type parameter widths from module's param declarations and overrides
        let mut type_param_widths: HashMap<Symbol, usize> = HashMap::new();
        for param in &module.params {
            if param.is_type_param {
                // Register struct/union field info for type params so that
                // ports (and hierarchical accesses) of this type resolve
                // member offsets even when the type is a `parameter type`.
                let sf = match &param.type_default {
                    Some(DataType::StructType { .. }) | Some(DataType::UnionType { .. }) => {
                        Some(self.compute_struct_fields(param.type_default.as_ref().unwrap()))
                    }
                    Some(DataType::UserDefined(t)) => self.lookup_struct_fields(t.as_str()),
                    _ => None,
                };
                if let Some(fields) = sf {
                    if !fields.is_empty() {
                        self.typedef_field_map.insert(param.name, fields.clone());
                        self.cur_type_param_struct_fields.insert(param.name, fields);
                    }
                }
                let width = if let Some(w) = type_param_overrides.get(&param.name) {
                    *w
                } else if let Some((msb, lsb)) = &param.range {
                    // F32 fix: `T = logic [7:0]` — lebar dari range default type
                    // param (parser kini menyimpan range; sebelumnya dibuang →
                    // `T` selalu 1-bit). Range bisa memuat parameter lain
                    // (`logic [W-1:0]`) → resolve dgn effective_params.
                    match (
                        const_eval_params(msb, &effective_params),
                        const_eval_params(lsb, &effective_params),
                    ) {
                        (Ok(m), Ok(l)) => m.abs_diff(l) as usize + 1,
                        _ => param
                            .type_default
                            .as_ref()
                            .map(|td| td.width())
                            .unwrap_or(1),
                    }
                } else if let Some(td) = &param.type_default {
                    // `parameter type T = int` → 32-bit; `T = logic` → 1-bit;
                    // `T = byte` → 8-bit.
                    td.width()
                } else {
                    1
                };
                type_param_widths.insert(param.name, width);
            }
        }
        // Instal peta lebar type param utk modul ini (dibaca
        // `resolve_cast_name_width` saat elaborasi ekspresi `T'(x)`).
        // Pola yang sama seperti `current_module`: setiap elaborasi modul
        // menimpa miliknya sendiri sebelum memakai.
        self.cur_type_param_widths = type_param_widths.clone();
        // Preserve struct fields passed via cur_type_param_struct_fields (set
        // by caller, e.g. flatten override) — do not reset here.

        let mut signals = Vec::new();
        let mut signal_map: HashMap<Symbol, SignalId> = HashMap::new();
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        let mut inouts = Vec::new();
        let mut processes = Vec::new();
        let mut sub_instances = Vec::new();
        let mut next_id = 0usize;
        // F40: initializer port ANSI (`output reg [7:0] b = 8'h2A`) —
        // dikumpulkan di port loop, di-emit sebagai Process::Initial di blok
        // decl init (proc_counter tersedia di sana).
        let mut port_inits: Vec<(Symbol, Expr)> = Vec::new();

        // Helper to get or create signal
        let get_or_create_signal = |name: Symbol,
                                    width: usize,
                                    kind: SignalKind,
                                    net_type: NetType,
                                    signals: &mut Vec<SignalInfo>,
                                    signal_map: &mut HashMap<Symbol, SignalId>,
                                    id: &mut SignalId,
                                    array_depth: usize,
                                    elem_width: usize,
                                    msb: usize,
                                    lsb: usize,
                                    is_2state: bool,
                                    is_signed: bool|
         -> SignalId {
            if let Some(&sid) = signal_map.get(&name) {
                sid
            } else {
                let sid = *id;
                *id += 1;
                signal_map.insert(name, sid);
                let init_val = match kind {
                    SignalKind::Wire | SignalKind::Inout => LogicVec::fill(LogicVal::Z, width),
                    _ => LogicVec::new(width),
                };
                signals.push(SignalInfo {
                    name,
                    width,
                    kind,
                    net_type,
                    multi_driver: false,
                    init_val,
                    array_depth,
                    elem_width,
                    array_dims: vec![],
                    class_name: None,
                    is_string: false,
                    is_mailbox: false,
                    is_semaphore: false,
                    is_real: false,
                    is_2state,
                    is_dynamic: false,
                    is_queue: false,
                    is_associative: false,
                    is_signed,
                    is_const: false,
                    msb,
                    lsb,
                    struct_fields: vec![],
                    packed_dims: vec![],
                    delay_rise: None,
                    delay_fall: None,
                    iface_type: None,
                    iface_modport: None,
                });
                sid
            }
        };

        // Process ports with parameter-aware width resolution
        for port in &module.ports {
            // Error lebar port yang gagal di-resolve (mis. `$bits(typedef)` di
            // range) di-lampiri nama port + lokasi fallback agar selalu punya
            // col & line (find_name_in_source mencari nama port di source).
            let port_name = port.name;
            let pwa = |port: &Port,
                       ep: &HashMap<Symbol, i64>,
                       sm: &HashMap<Symbol, SignalId>,
                       sg: &[SignalInfo]| {
                self.port_width_aware(port, ep, sm, sg).or_else(|e| {
                    // Width port gagal di-resolve (mis. member access struct
                    // `otp_lc_data_i.secrets_valid`, param package hilang,
                    // virtual interface) → fallback lebar 1 + warning agar
                    // modul tetap elaborate (bukan skip berantai). Port
                    // bertipe interface tetap 64 (handle).
                    let fb = if port.dtype_name.is_some() {
                        let base = port
                            .dtype_name
                            .map(|tn| tn.as_str().split('.').next().unwrap_or(""))
                            .unwrap_or("");
                        if self
                            .design
                            .interfaces
                            .iter()
                            .any(|i| i.name.as_str() == base)
                        {
                            64
                        } else {
                            1
                        }
                    } else {
                        1
                    };
                    self.elab_warn_at(
                        DiagCode::SimulationError,
                        format!(
                            "width of port '{}' cannot be resolved ({}) — fallback lebar {}",
                            port_name.as_str(),
                            e,
                            fb
                        ),
                        0,
                        0,
                    );
                    Ok::<usize, String>(fb)
                })
            };
            // F27: port bertipe interface (`bus_if b` / `bus_if.m b`) — port
            // handle 64-bit (pola virtual interface). Field interface diakses
            // via hier_signal_map (`b.clk` → HierRef) setelah flatten, jadi
            // lebar port hanya dipakai type-check lebar di flatten_instances.
            let iface_of_port = port.dtype_name.and_then(|tn| {
                let base = tn.as_str().split('.').next().unwrap_or(tn.as_str());
                self.design
                    .interfaces
                    .iter()
                    .any(|i| i.name.as_str() == base)
                    .then_some(tn)
            });
            let width = if iface_of_port.is_some() {
                64
            } else if let Some(tn) = &port.dtype_name {
                if let Some(tw) = type_param_widths.get(tn) {
                    if port.expr_range.is_some() || port.range.is_some() {
                        pwa(port, &effective_params, &signal_map, &signals)?
                    } else {
                        *tw
                    }
                } else {
                    pwa(port, &effective_params, &signal_map, &signals)?
                }
            } else {
                pwa(port, &effective_params, &signal_map, &signals)?
            };
            self.check_packed_width(
                width,
                &format!("port '{}'", port.name.as_str()),
                port.line,
                port.col,
            )?;
            let kind = match port.direction {
                PortDirection::Input => SignalKind::Input,
                PortDirection::Output => SignalKind::Output,
                PortDirection::Inout => SignalKind::Inout,
                PortDirection::Ref => SignalKind::Inout,
            };
            let (p_msb, p_lsb) = if !port.extra_packed_dims.is_empty() {
                // Packed multi-dimensi: signal flat mewakili SELURUH array → [width-1:0].
                (width.saturating_sub(1), 0)
            } else if let Some(r) = &port.range {
                (r.msb, r.lsb)
            } else if let Some(er) = &port.expr_range {
                if let Ok(r) = resolve_expr_range(er, &effective_params) {
                    (r.msb, r.lsb)
                } else {
                    (width - 1, 0)
                }
            } else {
                (width - 1, 0)
            };
            let net_type = match port.direction {
                PortDirection::Inout => NetType::Tri,
                _ => NetType::Wire,
            };
            // Unpacked array port: lipat dimensi array ke lebar total
            // (F39: multi-dimensi `[a][b]` didukung — array_dims penuh).
            let dims = |ar: &Range| {
                if ar.msb >= ar.lsb {
                    ar.msb - ar.lsb + 1
                } else {
                    ar.lsb - ar.msb + 1
                }
            };
            let mut port_all_dims: Vec<usize> = Vec::new();
            if let Some(ar) = &port.array_range {
                port_all_dims.push(dims(ar));
                for (ext_r, ext_sz) in &port.extra_unpacked_dims {
                    if let Some(r) = ext_r {
                        port_all_dims.push(dims(r));
                    } else if let Some(sz) = ext_sz {
                        match const_eval_params(sz, &effective_params) {
                            Ok(n) if n > 0 => port_all_dims.push(n as usize),
                            _ => {}
                        }
                    }
                }
            }
            let (array_depth, total_width, port_msb, port_lsb) = if !port_all_dims.is_empty() {
                let total_depth: usize = port_all_dims.iter().product();
                (total_depth, width * total_depth, width * total_depth - 1, 0)
            } else {
                (1, width, p_msb, p_lsb)
            };
            let sid = get_or_create_signal(
                port.name,
                total_width,
                kind.clone(),
                net_type,
                &mut signals,
                &mut signal_map,
                &mut next_id,
                array_depth,
                width,
                port_msb,
                port_lsb,
                false,
                false,
            );
            match port.direction {
                PortDirection::Input => inputs.push(sid),
                PortDirection::Output => outputs.push(sid),
                PortDirection::Inout => inouts.push(sid),
                PortDirection::Ref => inouts.push(sid),
            }
            // F40: initializer port ANSI — SV legal, dulu di-drop parser.
            if let Some(init_expr) = &port.init_expr {
                port_inits.push((port.name, init_expr.clone()));
            }
            // Struct-typed port: isi struct_fields agar member access
            // (`hw2reg.val.d = ...`) bisa di-resolve sebagai lvalue. dtype_name
            // bisa berformat `pkg::type` (scoped) atau nama typedef biasa.
            if let Some(tn) = &port.dtype_name {
                let fields_opt = self
                    .lookup_struct_fields(tn.as_str())
                    .or_else(|| self.cur_type_param_struct_fields.get(tn).cloned());
                if let Some(fields) = fields_opt {
                    if !fields.is_empty() {
                        let sig = &mut signals[sid];
                        sig.struct_fields = fields;
                    }
                }
                // Queue/dynamic-array typedef port (`out q : Q` dengan
                // `typedef logic[7:0] Q [$];`): lebar yang ter-resolve adalah
                // lebar ELEMEN, bukan total — tandai queue + mulai kosong
                // (width 0), sinkron storage bit-vector dinamis di engine.
                let (tn_q, tn_d) = self.typedef_kind(*tn);
                if tn_q || tn_d {
                    let sig = &mut signals[sid];
                    sig.is_queue = tn_q;
                    sig.is_dynamic = tn_d;
                    sig.width = 0;
                    sig.array_depth = 0;
                    sig.init_val = LogicVec::new(0);
                }
            }
            // F27: tandai port interface (iface_type) agar member access
            // (`b.clk`) dikompil sebagai HierRef dan flatten mengenali port
            // ini sebagai handle interface (bukan signal lebar 64 nyata).
            if let Some(tn) = &iface_of_port {
                let sig = &mut signals[sid];
                sig.iface_type = Some(*tn);
                sig.is_2state = true;
                // Modport bagian dari nama (`axi_lite.dut`) — simpan sebagai
                // metadata arah (belum dipakai runtime, hanya untuk info).
                if let Some((_, mp)) = tn.as_str().split_once('.') {
                    sig.iface_modport = Some(Symbol::intern(mp));
                }
            }
            // Set array_dims untuk port array multi-dimensi (F39) — indexing
            // `mat[i][j]` & fold di elaborator memakai array_dims.
            if !port_all_dims.is_empty() {
                let sig = &mut signals[sid];
                sig.array_dims = port_all_dims.clone();
            }
            // Set packed_dims untuk port packed multi-dimensi (`[a:b][c:d] name`)
            // agar akses elemen `name[k]` benar (via RangeSelect).
            if !port.extra_packed_dims.is_empty() {
                let mut pd = Vec::with_capacity(port.extra_packed_dims.len() + 1);
                let base_w = if let Some(r) = &port.range {
                    r.width()
                } else if let Some(er) = &port.expr_range {
                    resolve_expr_range(er, &effective_params)
                        .map(|r| r.width())
                        .unwrap_or(1)
                } else {
                    1
                };
                pd.push(base_w);
                for er in &port.extra_packed_dims {
                    if let Ok(r) = resolve_expr_range(er, &effective_params) {
                        pd.push(r.width());
                    }
                }
                let sig = &mut signals[sid];
                sig.packed_dims = pd;
            }
        }

        step_ck("after ports", &step_t0);

        // ── Generate expansion (SEBELUM pemrosesan deklarasi) ──
        // Expand generate blocks in module items — dilakukan lebih awal agar
        // deklarasi yang dihasilkan branch generate (mis. `logic wptr_err;`
        // saat Secure=1) ikut terdaftar sebagai sinyal. Tanpa ini, sinyal
        // seperti itu hilang → error "signal not found" (E2001).
        // Typedef lokal module harus terlihat oleh resolusi lebar `$bits(t)` /
        // cast `t'(...)` di param & width context (mis. struct `lfsr_data_t` /
        // `cpu_ctrl_sts_part_t` lokal di ibex). Daftarkan sebagai pseudo-package
        // `__local_typedefs::<module>` di package_symbols; dibersihkan tiap
        // module agar typedef module lain tidak bocor. resolve_typedef_ident_width
        // memberi prioritas package asli, jadi ini hanya fallback.
        self.package_symbols
            .retain(|k, _| !k.as_str().starts_with("__local_typedefs::"));
        {
            let mut mod_typedefs: HashMap<Symbol, PackageItem> = HashMap::new();
            for item in &module.items {
                if let ModuleItem::Typedef(td) = item {
                    mod_typedefs
                        .entry(td.name)
                        .or_insert_with(|| PackageItem::Typedef(td.clone()));
                }
            }
            if !mod_typedefs.is_empty() {
                let pseudo = Symbol::intern(&format!("__local_typedefs::{}", module.name.as_str()));
                self.package_symbols.insert(pseudo, mod_typedefs);
            }
        }
        // Collect body-level params (localparam, parameter) into effective_params.
        // Parser menaruh localparam body (`localparam int W = ...`) di
        // `module.params` (mirip header params), jadi iterasi keduanya.
        let mut body_param_defaults: Vec<(Symbol, &Expr)> = Vec::new();
        for p in &module.params {
            if let Some(e) = &p.default {
                body_param_defaults.push((p.name, e));
            }
        }
        for item in &module.items {
            if let ModuleItem::Param(p) = item {
                if let Some(e) = &p.default {
                    body_param_defaults.push((p.name, e));
                }
            }
        }
        // Evaluasi body localparam dengan evaluator PENUH (member access
        // struct, `$bits(typedef)`, fungsi package) + fixed-point agar chain
        // `Info.size → PayloadByte → PayloadPtrW` (pola spi_device /
        // prim_generic_flash_bank OpenTitan) ter-resolve. Struct localparam
        // disimpan terpisah (`struct_vals`) dan diteruskan ke evaluator agar
        // `name.field` bisa di-const-eval. `merged` = konstanta package
        // (qualified) + effective_params (plain, module menang).
        let mut struct_vals: HashMap<Symbol, Vec<SField>> = HashMap::new();
        let mut struct_lit_done: HashSet<Symbol> = HashSet::new();
        // Default param berupa ARRAY multi-elemen (`localparam logic [7:0]
        // L[4] = '{...}`) — JANGAN didaftarkan sebagai skalar (dulu
        // eval_param_default_full mengambil elemen-0 via `.first()` → param_vals
        // ["L"]=0xAA menaungi signal const-array sehingga `L[i]` dinamis
        // me-resolve Const(elemen-0) lalu bit-select → 0; probe u04/u08).
        // Array ditangani blok "Localparam ARRAY" (materialisasi signal +
        // key ter-flatten `L[i]`). `array_done` mencegah fixed-point loop
        // mengulang tanpa henti.
        let mut array_done: HashSet<Symbol> = HashSet::new();
        // Struct literal yang SUDAH berhasil diproses (masuk struct_vals ATAU
        // effective_params) — mencegah loop tak berujung: tanpa penanda ini,
        // struct literal selalu memenuhi kondisi proses tiap iterasi (skip
        // condition di-skip untuk struct) sehingga `changed` selalu true dan
        // `loop` tidak pernah break (timeout 600s pada full run).
        // Konteks skalar = effective_params itu sendiri: ia sudah ⊇
        // pkg_const_scalars (param_vals dari resolve_param_values meng-clone
        // pkg_param_ctx yang meng-flatten konstanta package), jadi map
        // `merged` terpisah (clone pkg_const_scalars + merge effective_params
        // per module) redundant dan dihapus (bottleneck di desain besar).
        loop {
            let mut changed = false;
            for (pname, expr) in &body_param_defaults {
                // Struct literal TETAP diproses meski sudah ada di
                // effective_params sebagai skalar fallback 0 (hasil
                // resolve_param_values yang tak paham struct) — kalau di-skip,
                // struct_vals tidak pernah terisi dan `Info.size`/
                // `Info.zeroizable` gagal const-eval (otp_ctrl_part_buf).
                // Namun jika sudah berhasil diproses (struct_lit_done /
                // struct_vals), jangan proses ulang agar loop berhenti.
                let is_struct_lit = matches!(expr, Expr::StructLit { .. });
                // Default berbentuk ident yang mereferensikan konstanta struct
                // package (`parameter part_info_t Info = PartInfoDefault`,
                // `PartInfoDefault` = parameter struct di otp_ctrl_part_pkg
                // dengan fields ter-flatten di pkg_const_scalars sbg key
                // `pkg::PartInfoDefault.<field>`). resolve_param_values
                // menjadikannya skalar 0 (struct tak paham skalar) sehingga
                // `Info.size`/`Info.zeroizable` gagal — perlakukan seperti
                // struct literal agar struct_vals terisi.
                let is_struct_ref = !is_struct_lit
                    && matches!(expr, Expr::Ident { .. } | Expr::ScopedIdent { .. })
                    && ident_refs_pkg_struct(expr, &self.pkg_struct_ref_index);
                let is_struct_like = is_struct_lit || is_struct_ref;
                let already_done = if is_struct_like {
                    struct_lit_done.contains(pname) || struct_vals.contains_key(pname)
                } else {
                    effective_params.contains_key(pname) || struct_vals.contains_key(pname)
                };
                if already_done || array_done.contains(pname) {
                    continue;
                }
                // 0.5) Struct via referensi konstanta struct package
                //     (`Info = PartInfoDefault`) — fields dari index package.
                if is_struct_ref {
                    if let Some(fields) =
                        pkg_struct_fields_for_ref(expr, &self.pkg_struct_ref_index)
                    {
                        struct_vals.insert(*pname, fields);
                        struct_lit_done.insert(*pname);
                        changed = true;
                        continue;
                    }
                }
                // Guard ARRAY: default array multi-elemen → jangan insert skalar
                // (lihat array_done). Ditangani blok materialisasi const-array.
                if let Some(CVal::Array(ref a)) = eval_cval_full(
                    expr,
                    &effective_params,
                    &self.pkg_const_arrays,
                    &self.package_symbols,
                    &struct_vals,
                    &self.pkg_array_structs,
                ) {
                    if a.len() > 1 {
                        array_done.insert(*pname);
                        changed = true;
                        continue;
                    }
                }
                // 1) Skalar via evaluator penuh ($bits(typedef), fungsi package,
                //    member access struct package).
                if let Some(val) = eval_param_default_full(
                    expr,
                    &effective_params,
                    &self.pkg_const_arrays,
                    &self.package_symbols,
                    &struct_vals,
                    &self.pkg_array_structs,
                ) {
                    effective_params.insert(*pname, val);
                    if is_struct_lit {
                        struct_lit_done.insert(*pname);
                    }
                    changed = true;
                    continue;
                }
                // 2) Struct via evaluator penuh — simpan untuk member access.
                if let Some(CVal::Struct(fields)) = eval_cval_full(
                    expr,
                    &effective_params,
                    &self.pkg_const_arrays,
                    &self.package_symbols,
                    &struct_vals,
                    &self.pkg_array_structs,
                ) {
                    struct_vals.insert(*pname, fields);
                    struct_lit_done.insert(*pname);
                    changed = true;
                    continue;
                }
                // 3) Jalur cepat skalar lama (literal murni, operator dasar).
                if let Ok(val) = const_eval_with_params(expr, &effective_params) {
                    effective_params.insert(*pname, val);
                    if is_struct_lit {
                        struct_lit_done.insert(*pname);
                    }
                    changed = true;
                    continue;
                }
                // 4) Width-aware evaluator (fallback historis).
                if let Some(val) = super::util::width::eval_width_aware_param(
                    expr,
                    &signal_map,
                    &signals,
                    &effective_params,
                    &self.package_symbols,
                ) {
                    effective_params.insert(*pname, val);
                    if is_struct_lit {
                        struct_lit_done.insert(*pname);
                    }
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // Flatten struct localparam/parameter (`struct_vals`) ke key `name.field`
        // di effective_params — agar member access struct dalam konteks konstanta
        // (`Info.size*8-1:0` di lebar port, `Info.offset` di localparam, kondisi
        // generate-if `Info.zeroizable` — pola otp_ctrl_part_buf/
        // otp_ctrl_part_unbuf) bisa di-const-eval oleh const_eval_with_params,
        // bukan hanya evaluator penuh yang membawa struct_vals.
        for (base, fields) in &struct_vals {
            let mut stack: Vec<(String, &CVal)> = Vec::new();
            for f in fields {
                if let Some(fname) = f.name {
                    stack.push((format!("{}.{}", base.as_str(), fname.as_str()), &f.val));
                }
            }
            while let Some((path, val)) = stack.pop() {
                match val {
                    CVal::Scalar(v) => {
                        let key = Symbol::intern(&path);
                        effective_params.entry(key).or_insert(*v);
                    }
                    CVal::Array(elems) => {
                        for (i, e) in elems.iter().enumerate() {
                            stack.push((format!("{}[{}]", path, i), e));
                        }
                    }
                    CVal::Struct(fs) => {
                        for f in fs {
                            if let Some(fname) = f.name {
                                stack.push((format!("{}.{}", path, fname.as_str()), &f.val));
                            }
                        }
                    }
                }
            }
        }
        // Fallback global: localparam/parameter body yang GAGAL dievaluasi
        // (default `'x`, `$bits(member)` tak ter-resolve, referensi package
        // DPI yang tidak ada — mis. `CYCLES_PER_SYMBOL = FREQ/BAUD` di uartdpi
        // dengan FREQ/BAUD = 'x) tetap didaftarkan dengan nilai 1 agar
        // referensi nama TIDAK menjadi "signal not found" (E2001). Array
        // (Concat multi-elemen) dan struct literal dikecualikan — keduanya
        // didaftarkan lewat jalur array/struct di atas.
        for (pname, expr) in &body_param_defaults {
            if effective_params.contains_key(pname) || struct_vals.contains_key(pname) {
                continue;
            }
            if matches!(expr, Expr::Concat(parts) if parts.len() > 1) {
                continue;
            }
            if matches!(expr, Expr::StructLit { .. }) {
                continue;
            }
            // E3003: division/modulo by zero atau parameter tidak ditemukan
            // dalam konstanta → error, bukan sekadar warning/fallback.
            let eval_err = const_eval_with_params(expr, &effective_params)
                .err()
                .unwrap_or_default();
            // E3003: hanya error bila pembagian/modulo oleh literal 0, atau
            // identifier yang benar-benar tidak dideklarasikan di module.
            // Kegagalan resolusi param/localparam yang dideklarasikan (mis.
            // generate localparam) ditangani fallback, bukan error fatal.
            let is_lit_divmod_zero = (eval_err.contains("division by zero")
                || eval_err.contains("modulo by zero"))
                && crate::util::param_util::has_literal_div_zero_pub(expr);
            let mut is_truly_undef = eval_err.contains("not found in parameter context");
            if is_truly_undef {
                let undef_name = eval_err.split('\'').nth(1).unwrap_or("");
                if crate::util::param_util::is_declared_param_pub(module, undef_name) {
                    is_truly_undef = false;
                }
            }
            if is_lit_divmod_zero || is_truly_undef {
                let diag = match self.elab_diag_at(
                    DiagCode::ParamMismatch,
                    format!(
                        "localparam '{}' gagal dievaluasi: {}",
                        pname.as_str(),
                        eval_err
                    ),
                    0,
                    0,
                ) {
                    SimError::Diagnostic(d) => d,
                    _ => Diagnostic::new(DiagLevel::Error, DiagCode::ParamMismatch, eval_err),
                };
                self.diag_sink.push(diag);
            } else {
                self.elab_warn_at(
                    DiagCode::ModuleNotFound,
                    format!(
                        "localparam '{}' gagal dievaluasi — fallback nilai 1 (referensi tidak dapat di-const-eval)",
                        pname.as_str()
                    ),
                    0,
                    0,
                );
            }
            effective_params.insert(*pname, 1);
        }
        // Daftarkan nama struct localparam/parameter (yang tersimpan di
        // `struct_vals`) ke `effective_params` dengan nilai placeholder 0.
        // Ini membuat referensi nama UTUH (mis. port connection
        // `.racl_policy_sel_ranges_i (RaclPolicySelRangesEgressbuffer)`) bisa
        // di-resolve sebagai konstanta — tanpa ini nama tersebut "signal not
        // found" (E2001). Member access (`name.field`) tetap benar karena
        // evaluator penuh (eval_cval_full/eval_param_default_full) memakai
        // `struct_vals` yang sudah terisi fixed-point di atas.
        for sname in struct_vals.keys() {
            if !effective_params.contains_key(sname) {
                effective_params.insert(*sname, 0);
            }
        }
        self.set_runtime_param_vals(&module_scope_signals, &effective_params);
        self.param_widths = self.module_param_widths(module, &effective_params);
        self.param_bits_widths = self.module_param_bits_widths(module, &effective_params);

        let expanded_items: Vec<ModuleItem> = {
            let mut items = Vec::new();
            for item in &module.items {
                match item {
                    ModuleItem::Generate(gen) => {
                        let expanded = match expand_generate_block(
                            gen,
                            &effective_params,
                            &self.param_is_signed,
                            &self.diag_sink,
                            &self.source_lines,
                            &self.source_file,
                            "",
                            &self.pkg_const_arrays,
                            &self.package_symbols,
                            &self.pkg_struct_ref_index,
                            &self.pkg_array_structs,
                        ) {
                            Ok(v) => v,
                            Err(e) => {
                                // Sama seperti design-level pass
                                // (expand_all_generates): blok generate yang
                                // gagal diekspansi (limit for merujuk param
                                // yang tak bisa di-const-eval) dilewati
                                // dengan warning, bukan mematikan seluruh
                                // modul. Modul tetap elaborate tanpa blok
                                // ini — perilaku degrade konsisten global.
                                self.elab_warn_at(
                                    DiagCode::InvalidSyntax,
                                    format!(
                                        "generate block expansion skipped in '{}': {}",
                                        module.name.as_str(),
                                        e.msg
                                    ),
                                    e.line,
                                    e.col,
                                );
                                Vec::new()
                            }
                        };
                        // Collect params from expanded generate items too
                        for ei in &expanded {
                            if let ModuleItem::Param(p) = ei {
                                if !effective_params.contains_key(&p.name) {
                                    if let Some(expr) = &p.default {
                                        if let Ok(val) =
                                            const_eval_with_params(expr, &effective_params)
                                        {
                                            effective_params.insert(p.name, val);
                                        } else if let Some(val) =
                                            mivon_ast::const_eval_ext::eval_param_default_full(
                                                expr,
                                                &effective_params,
                                                &self.pkg_const_arrays,
                                                &self.package_symbols,
                                                &self.pkg_struct_ref_index,
                                                &self.pkg_array_structs,
                                            )
                                        {
                                            // Localparam body-generate yang butuh
                                            // evaluator PENUH (inlining fungsi
                                            // package + cast) — mis.
                                            // `NUM_OPS = fpnew_pkg::num_operands(
                                            //   fpnew_pkg::opgroup_e'(opgrp))`.
                                            // `const_eval_with_params` tak punya
                                            // package_symbols → gagal → nilai
                                            // hilang → dim packed Decl yang
                                            // merujuknya error E3003.
                                            effective_params.insert(p.name, val);
                                        }
                                    }
                                }
                            }
                        }
                        items.extend(expanded);
                    }
                    other => items.push(other.clone()),
                }
            }
            items
        };

        // ── Index field struct-parameter ter-flatten (base → [(field, val)]) ──
        // Diperlukan agar override `.CVA6Cfg(CVA6Cfg)` (value Ident yang merujuk
        // struct-parameter LOKAL/GLOBAL) dapat menyalin field-nya (`CVA6Cfg.XLEN`
        // dst.) ke param_map child — lihat loop override instance di bawah.
        // `effective_params` sudah memuat key `base.field` hasil flatten struct
        // parameter (lihat resolve_param_values), sehingga cukup di-indeks di sini.
        let mut struct_field_map: HashMap<Symbol, Vec<(Symbol, i64)>> = HashMap::new();
        for (k, v) in &effective_params {
            if let Some((base, field)) = k.as_str().split_once('.') {
                struct_field_map
                    .entry(Symbol::intern(base))
                    .or_default()
                    .push((Symbol::intern(field), *v));
            }
        }

        // Update param_vals after generate expansion which may add body-level params
        self.set_runtime_param_vals(&module_scope_signals, &effective_params);
        self.param_widths = self.module_param_widths(module, &effective_params);
        self.param_bits_widths = self.module_param_bits_widths(module, &effective_params);

        // ── Second pass: evaluate localparams from expanded generate blocks ───
        // Localparams declared INSIDE generate-for/if blocks are added to
        // expanded_items during generate expansion. They were not in the original
        // module.items, so the first fixed-point loop (above) missed them.
        // Collect them now and run fixed-point evaluation again.
        let mut expanded_param_defaults: Vec<(Symbol, &Expr)> = Vec::new();
        for item in &expanded_items {
            if let ModuleItem::Param(p) = item {
                if let Some(e) = &p.default {
                    expanded_param_defaults.push((p.name, e));
                }
            }
        }
        if !expanded_param_defaults.is_empty() {
            let mut struct_vals_expanded: HashMap<Symbol, Vec<SField>> = HashMap::new();
            let mut struct_lit_done_expanded: HashSet<Symbol> = HashSet::new();
            let mut array_done_expanded: HashSet<Symbol> = HashSet::new();
            loop {
                let mut changed = false;
                for (pname, expr) in &expanded_param_defaults {
                    let is_struct_lit = matches!(expr, Expr::StructLit { .. });
                    let is_struct_ref = !is_struct_lit
                        && matches!(expr, Expr::Ident { .. } | Expr::ScopedIdent { .. })
                        && ident_refs_pkg_struct(expr, &self.pkg_struct_ref_index);
                    let is_struct_like = is_struct_lit || is_struct_ref;
                    let already_done = if is_struct_like {
                        struct_lit_done_expanded.contains(pname)
                            || struct_vals_expanded.contains_key(pname)
                    } else {
                        effective_params.contains_key(pname)
                            || struct_vals_expanded.contains_key(pname)
                    };
                    if already_done || array_done_expanded.contains(pname) {
                        continue;
                    }
                    if is_struct_ref {
                        if let Some(fields) =
                            pkg_struct_fields_for_ref(expr, &self.pkg_struct_ref_index)
                        {
                            struct_vals_expanded.insert(*pname, fields);
                            struct_lit_done_expanded.insert(*pname);
                            changed = true;
                            continue;
                        }
                    }
                    if let Some(CVal::Array(ref a)) = eval_cval_full(
                        expr,
                        &effective_params,
                        &self.pkg_const_arrays,
                        &self.package_symbols,
                        &struct_vals_expanded,
                        &self.pkg_array_structs,
                    ) {
                        if a.len() > 1 {
                            array_done_expanded.insert(*pname);
                            changed = true;
                            continue;
                        }
                    }
                    if let Some(val) = eval_param_default_full(
                        expr,
                        &effective_params,
                        &self.pkg_const_arrays,
                        &self.package_symbols,
                        &struct_vals_expanded,
                        &self.pkg_array_structs,
                    ) {
                        effective_params.insert(*pname, val);
                        if is_struct_lit {
                            struct_lit_done_expanded.insert(*pname);
                        }
                        changed = true;
                        continue;
                    }
                    if let Some(CVal::Struct(fields)) = eval_cval_full(
                        expr,
                        &effective_params,
                        &self.pkg_const_arrays,
                        &self.package_symbols,
                        &struct_vals_expanded,
                        &self.pkg_array_structs,
                    ) {
                        struct_vals_expanded.insert(*pname, fields);
                        struct_lit_done_expanded.insert(*pname);
                        changed = true;
                        continue;
                    }
                    if let Ok(val) = const_eval_with_params(expr, &effective_params) {
                        effective_params.insert(*pname, val);
                        if is_struct_lit {
                            struct_lit_done_expanded.insert(*pname);
                        }
                        changed = true;
                        continue;
                    }
                    if let Some(val) = super::util::width::eval_width_aware_param(
                        expr,
                        &signal_map,
                        &signals,
                        &effective_params,
                        &self.package_symbols,
                    ) {
                        effective_params.insert(*pname, val);
                        if is_struct_lit {
                            struct_lit_done_expanded.insert(*pname);
                        }
                        changed = true;
                        continue;
                    }
                    self.elab_warn_at(
                        DiagCode::ModuleNotFound,
                        format!(
                            "expanded localparam '{}' gagal dievaluasi — fallback nilai 1",
                            pname.as_str()
                        ),
                        0,
                        0,
                    );
                    effective_params.insert(*pname, 1);
                }
                for sname in struct_vals_expanded.keys() {
                    if !effective_params.contains_key(sname) {
                        effective_params.insert(*sname, 0);
                    }
                }
                if !changed {
                    break;
                }
            }
            // Merge struct_vals from expanded pass
            for (k, v) in struct_vals_expanded {
                struct_vals.entry(k).or_insert(v);
            }
        }
        self.set_runtime_param_vals(&module_scope_signals, &effective_params);
        self.param_widths = self.module_param_widths(module, &effective_params);
        self.param_bits_widths = self.module_param_bits_widths(module, &effective_params);

        // LANG-40: kumpulkan `let` declaration module ini (items + hasil
        // ekspansi generate) — di-resolve elaborate_expr sebagai alias
        // ekspresi (IEEE 1800-2017 §11.12.2). Scope per-module: setiap module
        // menimpa map.
        let mut let_decls: HashMap<Symbol, LetDecl> = HashMap::new();
        // LANG-41: `let` di compilation-unit scope terlihat di setiap module
        // (IEEE 1800-2017 §11.12.2); deklarasi module menimpa nama yang sama.
        for item in &self.design.unit_items {
            if let ModuleItem::Let(ld) = item {
                let_decls.insert(ld.name, ld.clone());
            }
        }
        for item in &module.items {
            if let ModuleItem::Let(ld) = item {
                let_decls.insert(ld.name, ld.clone());
            }
        }
        for item in &expanded_items {
            if let ModuleItem::Let(ld) = item {
                let_decls.entry(ld.name).or_insert_with(|| ld.clone());
            }
        }
        self.let_decls = let_decls;

        // Enum member constants dari typedef di DALAM blok generate (hasil
        // ekspansi) — mis. `typedef enum {...PmEnLastPos} rv_dm_pm_en_e;` di
        // `else begin : gen_jtag_gating` (rv_dm.sv). Member dipakai sebagai
        // range array (`[PmEnLastPos-1:0]`) dan index. collect_package_param_ctx
        // hanya melihat module.items (pra-ekspansi), jadi member di dalam
        // generate belum terdaftar → decl array gagal resolve range → sinyal
        // "pinmux_hw_debug_en not found". Registrasi fixed-point di sini
        // (bisa saling referensi + referensi param lain).
        for _ in 0..64 {
            let mut changed = false;
            // Enum member dari: (1) typedef di items (+ hasil generate),
            // (2) enum INLINE di deklarasi signal (`enum logic [2:0]{RAM,
            // DEBUG, ROM, UNMAP, IDLE_READ} select_rdata_d;` — mm_ram.sv).
            // Parser menaruh deklarasi signal di `module.decls` DAN
            // `module.items`, jadi dua-duanya di-scan. Member dipakai sebagai
            // nilai di statement (`select_rdata_d = IDLE_READ`) dan range;
            // tanpa registrasi → "signal 'IDLE_READ' not found".
            let mut typedefs: Vec<Vec<(Symbol, Option<Expr>)>> = Vec::new();
            for item in module.items.iter().chain(expanded_items.iter()) {
                if let ModuleItem::Typedef(td) = item {
                    if let DataType::EnumType { members, .. } = &td.dtype {
                        typedefs.push(members.clone());
                    }
                } else if let ModuleItem::Decl(d) = item {
                    if let DataType::EnumType { members, .. } = &d.dtype {
                        typedefs.push(members.clone());
                    }
                }
            }
            for d in &module.decls {
                if let DataType::EnumType { members, .. } = &d.dtype {
                    typedefs.push(members.clone());
                }
            }
            for members in typedefs {
                // GAGAL eval → lewati (jangan tebak): retry iterasi berikut.
                let mut last: Option<i64> = Some(0);
                for (member_name, member_expr) in members {
                    let val = match member_expr {
                        Some(expr) => types::eval_enum_member_value(&expr, &effective_params, None),
                        None => last,
                    };
                    if let Some(v) = val {
                        if let std::collections::hash_map::Entry::Vacant(e) =
                            effective_params.entry(member_name)
                        {
                            e.insert(v);
                            changed = true;
                        }
                    }
                    last = val.map(|v| v.wrapping_add(1));
                }
            }
            if !changed {
                break;
            }
        }
        // Verifikasi pasca-fixpoint (lihat build_pkg_param_ctx): nilai enum
        // lokal yang tak ter-evaluasi dilaporkan, bukan ditebak.
        {
            let mut verify_typedefs: Vec<Vec<(Symbol, Option<Expr>)>> = Vec::new();
            for item in module.items.iter().chain(expanded_items.iter()) {
                if let ModuleItem::Typedef(td) = item {
                    if let DataType::EnumType { members, .. } = &td.dtype {
                        verify_typedefs.push(members.clone());
                    }
                } else if let ModuleItem::Decl(d) = item {
                    if let DataType::EnumType { members, .. } = &d.dtype {
                        verify_typedefs.push(members.clone());
                    }
                }
            }
            for d in &module.decls {
                if let DataType::EnumType { members, .. } = &d.dtype {
                    verify_typedefs.push(members.clone());
                }
            }
            self.verify_enum_members(
                &verify_typedefs,
                &format!("module '{}'", module.name.as_str()),
                &effective_params,
                None,
            );
        }
        self.set_runtime_param_vals(&module_scope_signals, &effective_params);
        self.param_widths = self.module_param_widths(module, &effective_params);
        self.param_bits_widths = self.module_param_bits_widths(module, &effective_params);

        if std::env::var("DBG_DECL2").is_ok() {
            eprintln!(
                "DBG-DECL2 enter module={} decls={} items={}",
                module.name.as_str(),
                module.decls.len(),
                module.items.len()
            );
            for it in &module.items {
                if let mivon_ast::ModuleItem::Decl(d) = it {
                    for v in &d.names {
                        eprintln!(
                            "DBG-DECL2 item-decl {} ar={:?}",
                            v.name.as_str(),
                            v.array_range
                        );
                    }
                } else {
                    eprintln!("DBG-DECL2 item other");
                }
            }
        }
        if std::env::var("DBG_DECL").is_ok() {
            for d in &module.decls {
                for v in &d.names {
                    eprintln!(
                        "DBG-DECL module-decl {} dtype={:?} ar={:?}",
                        v.name.as_str(),
                        d.dtype,
                        v.array_range
                    );
                }
            }
        }
        // Gabungkan deklarasi module-level dengan deklarasi hasil generate.
        // Parser menaruh deklarasi normal di module.decls DAN module.items,
        // jadi dedup by nama (get_or_create_signal juga idempoten).
        let mut seen_names: std::collections::HashSet<Symbol> = std::collections::HashSet::new();
        let mut all_decls: Vec<Decl> = Vec::new();
        for decl in &module.decls {
            let mut new_vars = Vec::new();
            for var in &decl.names {
                if seen_names.insert(var.name) {
                    new_vars.push(var.clone());
                }
            }
            if !new_vars.is_empty() {
                all_decls.push(Decl {
                    dtype: decl.dtype.clone(),
                    kind: decl.kind.clone(),
                    names: new_vars,
                });
            }
        }
        for item in &expanded_items {
            if let ModuleItem::Decl(d) = item {
                let mut new_vars = Vec::new();
                for var in &d.names {
                    if seen_names.insert(var.name) {
                        new_vars.push(var.clone());
                    }
                }
                if !new_vars.is_empty() {
                    all_decls.push(Decl {
                        dtype: d.dtype.clone(),
                        kind: d.kind.clone(),
                        names: new_vars,
                    });
                }
            }
        }

        // Process class declarations inside module (ModuleItem::Class)
        for item in &expanded_items {
            if let ModuleItem::Class(cd) = item {
                // Add class to design classes for elaboration
                self.design.classes.push(cd.clone());
            }
        }

        // Kumpulkan deklarasi procedural lokal (`int index_x1;` di dalam
        // always/initial block). Parser menyimpannya sebagai `Stmt::NamedBlock`
        // dengan `decls`; variabel lokal ini harus terdaftar di signal_map agar
        // referensi di dalam loop yang di-unroll bisa di-resolve (sebelumnya
        // parser membuangnya jadi `Stmt::Null` → "signal 'x' not found").
        let mut procedural_decls: Vec<Decl> = Vec::new();
        for item in &expanded_items {
            let stmts: &[Stmt] = match item {
                ModuleItem::Always(a) => &a.stmts,
                ModuleItem::Initial(i) => &i.stmts,
                ModuleItem::Final(f) => &f.stmts,
                _ => continue,
            };
            collect_procedural_decls(stmts, &mut procedural_decls);
        }
        for d in procedural_decls {
            let mut new_vars = Vec::new();
            for var in &d.names {
                if seen_names.insert(var.name) {
                    new_vars.push(var.clone());
                }
            }
            if !new_vars.is_empty() {
                all_decls.push(Decl {
                    dtype: d.dtype.clone(),
                    kind: d.kind.clone(),
                    names: new_vars,
                });
            }
        }
        // Procedural LOCALPARAM block-scoped (`localparam logic [4:0] X =
        // const_expr;` di dalam for/begin block — otp_ctrl_scrmbl) didaftarkan
        // sebagai signal oleh loop di atas, TAPI nilainya juga wajib masuk
        // param context agar referensi `X` di statement ter-fold jadi
        // konstanta (elaborator/expr.rs fold ident yang ada di param_vals) —
        // kalau hanya signal, nilai tetap X. Const-eval fixed-point agar
        // localparam bisa saling mereferensikan.
        for _ in 0..32 {
            let mut changed = false;
            for d in &all_decls {
                for var in &d.names {
                    if effective_params.contains_key(&var.name) {
                        continue;
                    }
                    if let Some(expr) = &var.expr {
                        if let Ok(v) = const_eval_with_params(expr, &effective_params) {
                            effective_params.insert(var.name, v);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }

        step_ck("after generate+decls", &step_t0);

        // Process declarations with parameter-aware width resolution
        for decl in &all_decls {
            let class_name = match &decl.dtype {
                DataType::UserDefined(cn) if cn.as_str() == "process" => {
                    Some("__process".to_string())
                }
                DataType::UserDefined(cn) => Some(cn.as_str().to_string()),
                _ => None,
            };
            let decl_is_2state = is_2state_type(&decl.dtype);
            for var in &decl.names {
                let is_real = decl.dtype == DataType::Real || decl.dtype == DataType::Realtime;
                if is_real || decl.dtype == DataType::String {
                    let sid = next_id;
                    next_id += 1;
                    signal_map.insert(var.name, sid);
                    signals.push(SignalInfo {
                        name: var.name,
                        width: if is_real { 64 } else { 0 },
                        kind: SignalKind::Reg,
                        net_type: NetType::Wire,
                        multi_driver: false,
                        init_val: LogicVec::new(if is_real { 64 } else { 0 }),
                        array_depth: 1,
                        elem_width: if is_real { 64 } else { 0 },
                        array_dims: vec![],
                        class_name: None,
                        is_string: decl.dtype == DataType::String,
                        is_mailbox: false,
                        is_semaphore: false,
                        is_real,
                        is_2state: false,
                        is_dynamic: false,
                        is_queue: false,
                        is_associative: false,
                        is_signed: false,
                        is_const: false,
                        msb: if is_real { 63 } else { 0 },
                        lsb: 0,
                        struct_fields: vec![],
                        packed_dims: vec![],
                        delay_rise: None,
                        delay_fall: None,
                        iface_type: None,
                        iface_modport: None,
                    });
                    continue;
                }
                // Queue/dynamic via typedef (`typedef logic[7:0] Q [$];` → `Q x;`):
                // var.is_queue hanya terisi untuk bentuk inline `x : logic[7:0][$]`;
                // bentuk typedef harus dicek lewat `typedef_queue`.
                let (td_q, td_d) = match &decl.dtype {
                    DataType::UserDefined(n) => self.typedef_kind(*n),
                    _ => (false, false),
                };
                let eff_queue = var.is_queue || td_q;
                let eff_dynamic = var.is_dynamic || td_d;
                if eff_dynamic || eff_queue {
                    let dtype_width = self.resolve_dtype_width(&decl.dtype, &type_param_widths)?;
                    let elem_width = dtype_width
                        .max(
                            self.var_resolved_width_aware(
                                var,
                                &effective_params,
                                &signal_map,
                                &signals,
                            )
                            .unwrap_or(1)
                            .max(1),
                        )
                        .max(decl.kind.default_width());
                    let sid = next_id;
                    next_id += 1;
                    signal_map.insert(var.name, sid);
                    signals.push(SignalInfo {
                        name: var.name,
                        width: 0,
                        kind: SignalKind::Reg,
                        net_type: NetType::Wire,
                        multi_driver: false,
                        init_val: LogicVec::new(0),
                        array_depth: 0,
                        elem_width,
                        array_dims: vec![],
                        class_name: None,
                        is_string: false,
                        is_mailbox: false,
                        is_semaphore: false,
                        is_real: false,
                        is_2state: decl_is_2state,
                        is_dynamic: eff_dynamic,
                        is_queue: eff_queue,
                        is_associative: var.is_associative,
                        is_signed: is_signed_type(&decl.dtype),
                        is_const: false,
                        msb: 0,
                        lsb: 0,
                        struct_fields: vec![],
                        packed_dims: vec![],
                        delay_rise: None,
                        delay_fall: None,
                        iface_type: None,
                        iface_modport: None,
                    });
                }
                let dtype_width = self.resolve_dtype_width(&decl.dtype, &type_param_widths)?;
                let elem_width = dtype_width
                    .max(
                        self.var_resolved_width_aware(
                            var,
                            &effective_params,
                            &signal_map,
                            &signals,
                        )
                        .unwrap_or(1)
                        .max(1),
                    )
                    .max(decl.kind.default_width());
                self.check_packed_width(
                    elem_width,
                    &format!("signal '{}'", var.name.as_str()),
                    var.line,
                    var.col,
                )?;
                let (kind, net_type) = match decl.kind {
                    DeclKind::Wire => (SignalKind::Wire, NetType::Wire),
                    DeclKind::Wand => (SignalKind::Wire, NetType::Wand),
                    DeclKind::Wor => (SignalKind::Wire, NetType::Wor),
                    DeclKind::Tri => (SignalKind::Wire, NetType::Tri),
                    DeclKind::Tri0 => (SignalKind::Wire, NetType::Tri0),
                    DeclKind::Tri1 => (SignalKind::Wire, NetType::Tri1),
                    DeclKind::TriAnd => (SignalKind::Wire, NetType::TriAnd),
                    DeclKind::TriOr => (SignalKind::Wire, NetType::TriOr),
                    DeclKind::Supply0 => (SignalKind::Wire, NetType::Supply0),
                    DeclKind::Supply1 => (SignalKind::Wire, NetType::Supply1),
                    DeclKind::Reg | DeclKind::Logic | DeclKind::Int | DeclKind::Integer => {
                        (SignalKind::Reg, NetType::Wire)
                    }
                };
                let (d_msb, d_lsb) = if let Some(r) = &var.range {
                    (r.msb, r.lsb)
                } else if let Some(er) = &var.expr_range {
                    if let Ok(r) = resolve_expr_range(er, &effective_params) {
                        (r.msb, r.lsb)
                    } else {
                        (elem_width - 1, 0)
                    }
                } else {
                    (elem_width - 1, 0)
                };
                // Unpacked array dimension: prioritas `array_range` (sudah
                // di-resolve saat parse); fallback ke `array_size_expr` yang
                // bisa memuat parameter (`logic [N-1:0] arr [Width]`).
                let resolved_arr = var.array_range.clone().or_else(|| {
                    var.array_size_expr.as_ref().and_then(|sz| {
                        const_eval_params(sz, &effective_params)
                            .ok()
                            .filter(|n| *n > 0)
                            .map(|n| Range {
                                msb: (n - 1) as usize,
                                lsb: 0,
                            })
                    })
                });
                if let Some(ar) = &resolved_arr {
                    // F39: dimensi unpacked SEMUA (pertama + lanjutan `[a][b]`)
                    // → array_dims [d0, d1, ...]; total depth = produk.
                    let dims = |ar: &Range| {
                        if ar.msb >= ar.lsb {
                            ar.msb - ar.lsb + 1
                        } else {
                            ar.lsb - ar.msb + 1
                        }
                    };
                    let mut all_dims: Vec<usize> = vec![dims(ar)];
                    for (ext_r, ext_sz) in &var.extra_unpacked_dims {
                        if let Some(r) = ext_r {
                            all_dims.push(dims(r));
                        } else if let Some(sz) = ext_sz {
                            match const_eval_params(sz, &effective_params) {
                                Ok(n) if n > 0 => all_dims.push(n as usize),
                                _ => {} // ukuran tak ter-resolve → dim diabaikan
                            }
                        }
                    }
                    let total_depth: usize = all_dims.iter().product();
                    let total_width = elem_width * total_depth;
                    if std::env::var("DBG_DECL").is_ok() {
                        eprintln!(
                            "DBG-DECL array name={} elem_w={} dims={:?} depth={} width={}",
                            var.name.as_str(),
                            elem_width,
                            all_dims,
                            total_depth,
                            total_width
                        );
                    }
                    let sid = get_or_create_signal(
                        var.name,
                        total_width,
                        kind.clone(),
                        net_type,
                        &mut signals,
                        &mut signal_map,
                        &mut next_id,
                        total_depth,
                        elem_width,
                        total_width - 1,
                        0,
                        decl_is_2state,
                        is_signed_type(&decl.dtype),
                    );
                    let sig = &mut signals[sid];
                    sig.is_2state = decl_is_2state;
                    let elem_init = if kind == SignalKind::Wire {
                        LogicVec::fill(LogicVal::Z, elem_width)
                    } else {
                        LogicVec::new(elem_width)
                    };
                    // `LogicVec::new` me-clamp lebar > 1M bit jadi 1 bit (guard
                    // OOM untuk lebar bogus). Memory SRAM asli OpenTitan
                    // (`sram_ctrl` dgn ECC: 65536 x 76 = 4.98M bit) sah dan
                    // jauh lebih besar dari 1M — pakai `fill` (tanpa clamp)
                    // untuk full_init agar init array tidak out-of-bounds.
                    let mut full_init = if kind == SignalKind::Wire {
                        LogicVec::fill(LogicVal::Z, total_width)
                    } else {
                        LogicVec::fill(LogicVal::X, total_width)
                    };
                    let init_n = full_init.bits.len();
                    // Loop bound STORAGE-consistent: `elem_width`/`total_depth`
                    // (telah di-reject bila absurd oleh guard E3012, tapi jalur
                    // lain bisa lolos) TIDAK boleh memandu iterasi — storage
                    // `full_init` di-clamp oleh LogicVec (≤2^27). Sebelumnya
                    // loop 256 × 2^31 = 5.5e11 iterasi → hang (temuan fuzzer).
                    let elems_covered = if elem_width == 0 {
                        0
                    } else {
                        init_n.div_ceil(elem_width).min(total_depth)
                    };
                    for i in 0..elems_covered {
                        let j_span = elem_width.min(elem_init.bits.len());
                        for (j, bit) in elem_init.bits[..j_span].iter().copied().enumerate() {
                            let idx = i * elem_width + j;
                            if idx < init_n {
                                full_init.bits[idx] = bit;
                            }
                        }
                    }
                    sig.init_val = full_init;
                    // Populate array_dims for unpacked arrays (F39: semua dim).
                    sig.array_dims = all_dims.clone();
                    if let Some(ref class) = class_name {
                        sig.class_name = Some(Symbol::intern(class));
                        if class == "__mailbox" {
                            sig.is_mailbox = true;
                        }
                        if class == "__semaphore" {
                            sig.is_semaphore = true;
                        }
                    }
                    // Compute packed dimension widths for multi-dim packed arrays
                    if !var.extra_packed_dims.is_empty() {
                        let first_width = if let Some(er) = &var.expr_range {
                            resolve_expr_range(er, &effective_params).map(|r| r.width())
                        } else if let Some(r) = &var.range {
                            Ok(r.width())
                        } else {
                            Ok(1usize)
                        };
                        if let Ok(fw) = first_width {
                            let mut pd = vec![fw];
                            for (extra_er, _) in &var.extra_packed_dims {
                                if let Ok(or) = resolve_expr_range(extra_er, &effective_params) {
                                    pd.push(or.width());
                                }
                            }
                            sig.packed_dims = pd;
                        }
                    } else if let DataType::UserDefined(tn) = &decl.dtype {
                        // Deklarasi bertipe typedef multi-dimensi (`box_t x;`
                        // dengan `typedef logic [4:0][4:0][W-1:0] box_t`) —
                        // salin packed dims dari typedef agar `x[0][0][z]`
                        // di-resolve sebagai elemen bukan bit tunggal.
                        if let Some((range, extras)) = self.typedef_dims.get(tn) {
                            let mut pd = Vec::new();
                            if let Some(er) = range {
                                if let Ok(r) = resolve_expr_range(er, &effective_params) {
                                    pd.push(r.width());
                                }
                            }
                            for extra_er in extras {
                                if let Ok(or) = resolve_expr_range(extra_er, &effective_params) {
                                    pd.push(or.width());
                                }
                            }
                            if !pd.is_empty() {
                                sig.packed_dims = pd;
                            }
                        }
                    }
                } else {
                    if std::env::var("DBG_DECL").is_ok() {
                        eprintln!(
                            "DBG-DECL scalar name={} elem_w={} array_range={:?}",
                            var.name.as_str(),
                            elem_width,
                            var.array_range.is_some()
                        );
                    }
                    let sid = get_or_create_signal(
                        var.name,
                        elem_width,
                        kind,
                        net_type,
                        &mut signals,
                        &mut signal_map,
                        &mut next_id,
                        1,
                        elem_width,
                        d_msb,
                        d_lsb,
                        decl_is_2state,
                        is_signed_type(&decl.dtype),
                    );
                    let sig = &mut signals[sid];
                    // Associative array (`int m [string];` / `[*]`): tak punya
                    // dimensi — storage-nya HashMap di engine (`assoc_data`).
                    // PRA-FIX `is_associative` hardcoded false di cabang ini →
                    // signal diperlakukan array 1-elemen, sehingga `m["k"] = v`
                    // menulis di luar rentang ( hilang) dan `m["k"]` baca 0.
                    if var.is_associative {
                        sig.is_associative = true;
                        sig.array_depth = 0;
                        sig.array_dims = vec![];
                        sig.width = elem_width;
                        sig.elem_width = elem_width;
                        sig.msb = elem_width.saturating_sub(1);
                        sig.lsb = 0;
                    }
                    if let Some(class) = &class_name {
                        sig.class_name = Some(Symbol::intern(class));
                        if class == "__mailbox" {
                            sig.is_mailbox = true;
                        }
                        if class == "__semaphore" {
                            sig.is_semaphore = true;
                        }
                    }
                    sig.is_2state = decl_is_2state;
                    // Compute packed dimension widths for multi-dim packed arrays
                    if !var.extra_packed_dims.is_empty() {
                        if let Some(er) = &var.expr_range {
                            if let Ok(r) = resolve_expr_range(er, &effective_params) {
                                let mut pd = vec![r.width()];
                                for (extra_er, _) in &var.extra_packed_dims {
                                    if let Ok(or) = resolve_expr_range(extra_er, &effective_params)
                                    {
                                        pd.push(or.width());
                                    }
                                }
                                sig.packed_dims = pd;
                            }
                        }
                    } else if let DataType::UserDefined(tn) = &decl.dtype {
                        // Deklarasi bertipe typedef multi-dimensi (`box_t x;`)
                        // — salin packed dims dari typedef (sama seperti cabang
                        // unpacked array di atas).
                        if let Some((range, extras)) = self.typedef_dims.get(tn) {
                            let mut pd = Vec::new();
                            if let Some(er) = range {
                                if let Ok(r) = resolve_expr_range(er, &effective_params) {
                                    pd.push(r.width());
                                }
                            }
                            for extra_er in extras {
                                if let Ok(or) = resolve_expr_range(extra_er, &effective_params) {
                                    pd.push(or.width());
                                }
                            }
                            if !pd.is_empty() {
                                sig.packed_dims = pd;
                            }
                        }
                    }
                }
                // Compute struct/union field offsets for member access
                if let Some(&sid) = signal_map.get(&var.name) {
                    let sig = &mut signals[sid];
                    match &decl.dtype {
                        DataType::StructType { members } | DataType::UnionType { members } => {
                            match &decl.dtype {
                                DataType::UnionType { members } => {
                                    for m in members {
                                        sig.struct_fields.push(self.struct_field_from_member(m, 0));
                                    }
                                }
                                _ => {
                                    let mut offset = 0usize;
                                    let members_rev: Vec<_> = members.iter().rev().collect();
                                    for m in &members_rev {
                                        let f = self.struct_field_from_member(m, offset);
                                        // Lebar dari `f.width` (bukan range mentah):
                                        // member tanpa range eksplisit (`int y;`,
                                        // `byte b;`, enum/typedef) lebarnya dari
                                        // TIPE, bukan 1. PRA-FIX `unwrap_or(1)`
                                        // membuat offset field berikutnya salah →
                                        // `e.x` (member MSB) baca bit yang salah.
                                        offset += f.width.max(1);
                                        sig.struct_fields.push(f);
                                    }
                                    sig.struct_fields.reverse();
                                }
                            }
                        }
                        DataType::UserDefined(name) => {
                            if let Some(fields) = self.lookup_struct_fields(name.as_str()) {
                                if !fields.is_empty() {
                                    sig.struct_fields = fields;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        step_ck("after decls loop", &step_t0);

        // ── Localparam ARRAY (`localparam logic [63:0] RC [24] = '{...}`) ──
        // Parser membuang unpacked dims `[24]` dan menyimpan default `'{...}`
        // sebagai `Expr::Concat` multi-elemen. Array ini TIDAK boleh masuk
        // param_vals sebagai skalar (param_util.rs mencegahnya) — daftarkan
        // sebagai signal const array agar `RC[rnd]` di-resolve sebagai
        // ArrayIndex lebar elem_width (bukan bit-select 1-bit yang kemudian
        // gagal dengan "range select out of bounds"). Didaftarkan SEBELUM
        // proses item (assign/always/initial) karena `assign out = RC[rnd]...`
        // harus bisa me-resolve RC saat elaborasi.
        //
        // CATATAN: parser menyimpan `ModuleItem::Param` (termasuk localparam
        // body) di `module.params`, bukan `module.items`. Iterasi kedua sumber:
        // `module.params` (deklarasi module) + `expanded_items` (param dari
        // hasil generate block).
        let mut param_array_srcs: Vec<&ParamDecl> = Vec::new();
        param_array_srcs.extend(module.params.iter());
        for item in &expanded_items {
            if let ModuleItem::Param(p) = item {
                param_array_srcs.push(p);
            }
        }
        for p in param_array_srcs {
            let _ = p;
            if !p.is_localparam || signal_map.contains_key(&p.name) {
                continue;
            }
            if std::env::var("MIVON_DEBUG_PARAMARR").is_ok() {
                eprintln!(
                    "[DBG-PARAMARR] {} default={:?}",
                    p.name.as_str(),
                    p.default
                        .as_ref()
                        .map(|e| format!("{:?}", e).chars().take(120).collect::<String>())
                );
            }
            if let Some(Expr::Concat(elems)) = &p.default {
                if elems.len() > 1 {
                    // 2D array (`PiRotate [5][5] = '{ '{...}, '{...} }`):
                    // elemen default adalah Concat bertingkat. Daftarkan sebagai
                    // array 1D datar (depth = total elemen skalar, elem_width =
                    // lebar skalar) DAN daftarkan key ter-flatten `name[r][c]`
                    // di param_vals agar `PiRotate[x][y]` dengan index konstanta
                    // di-fold saat elaborasi (const_eval BitSelect nested).
                    let is_2d = elems.iter().all(|e| matches!(e, Expr::Concat(_)));
                    let mut flat_elems: Vec<&Expr> = Vec::new();
                    if is_2d {
                        for e in elems.iter() {
                            if let Expr::Concat(row) = e {
                                flat_elems.extend(row.iter());
                            }
                        }
                    } else {
                        flat_elems.extend(elems.iter());
                    }
                    let elem_width = if let Some((msb, lsb)) = &p.range {
                        match (
                            const_eval_params(msb, &effective_params),
                            const_eval_params(lsb, &effective_params),
                        ) {
                            (Ok(m), Ok(l)) => (m.max(l) - m.min(l)) as usize + 1,
                            _ => 1,
                        }
                    } else if matches!(p.dtype, Some(DataType::Int) | Some(DataType::Integer)) {
                        // `localparam int PiRotate [5][5]` — tanpa range, elemen
                        // adalah int 32-bit.
                        32
                    } else {
                        1
                    };
                    let depth = flat_elems.len();
                    let total_width = elem_width * depth;
                    // Daftarkan key ter-flatten untuk const-fold: `name[i]`
                    // (1D) atau `name[r][c]` (2D). Ini membuat `PiRotate[x][y]`
                    // jadi Const saat elaborasi — index array tidak lagi
                    // dievaluasi runtime dengan width 1.
                    for (fi, e) in flat_elems.iter().enumerate() {
                        if let Ok(v) = const_eval_params(e, &effective_params) {
                            if is_2d {
                                let cols = flat_elems.len() / elems.len();
                                let r = fi / cols;
                                let c = fi % cols;
                                let key = format!("{}[{}][{}]", p.name.as_str(), r, c);
                                effective_params.insert(Symbol::intern(&key), v);
                                self.param_vals.insert(Symbol::intern(&key), v);
                            } else {
                                let key = format!("{}[{}]", p.name.as_str(), fi);
                                effective_params.insert(Symbol::intern(&key), v);
                                self.param_vals.insert(Symbol::intern(&key), v);
                            }
                        }
                        // Elemen struct (`'{offset: 8'd0, size: 8'd64}`):
                        // daftarkan member keys `name[i].field` → nilai field.
                        // Ini membuat `arr[i].field` (mis. di generate body)
                        // ter-fold via const_eval MemberAccess.
                        if let Expr::StructLit { members } = e {
                            for m in members {
                                if let StructLitMember::Named(fname, fexpr) = m {
                                    if let Ok(fv) = const_eval_params(fexpr, &effective_params) {
                                        let key = format!(
                                            "{}[{}].{}",
                                            p.name.as_str(),
                                            fi,
                                            fname.as_str()
                                        );
                                        effective_params.insert(Symbol::intern(&key), fv);
                                        self.param_vals.insert(Symbol::intern(&key), fv);
                                    }
                                }
                            }
                        }
                    }
                    let sid = get_or_create_signal(
                        p.name,
                        total_width,
                        SignalKind::Reg,
                        NetType::Wire,
                        &mut signals,
                        &mut signal_map,
                        &mut next_id,
                        depth,
                        elem_width,
                        total_width.saturating_sub(1),
                        0,
                        false,
                        false,
                    );
                    let sig = &mut signals[sid];
                    sig.is_const = true;
                    let mut init = LogicVec::new(total_width);
                    for (i, e) in flat_elems.iter().enumerate() {
                        if let Ok(v) = const_eval_params(e, &effective_params) {
                            let ev = LogicVec::from_u64(v as u64, elem_width);
                            let base = i * elem_width;
                            // Bounds storage-consistent (init/ev di-clamp LogicVec):
                            // hindari hang/panic index-OOB utk elem_width absurd.
                            let j_span = elem_width
                                .min(init.bits.len().saturating_sub(base))
                                .min(ev.bits.len());
                            for j in 0..j_span {
                                if base + j < total_width {
                                    init.bits[base + j] = ev.bits[j];
                                }
                            }
                        }
                    }
                    sig.init_val = init;
                }
            }
        }

        step_ck("after localparam array", &step_t0);

        // Process module items
        let mut proc_counter = 0usize;
        // Pre-pass: daftarkan loop variable dari `for` loops sebagai signal
        // sintetis 32-bit. Loop var bukan signal module; runtime LoopFor
        // (fallback saat unroll gagal) tetap butuh signal untuk di-resolve.
        {
            let mut loop_vars: Vec<Symbol> = Vec::new();
            for item in &expanded_items {
                match item {
                    ModuleItem::Always(a) => {
                        super::util::loop_unroll::collect_loop_var_names(&a.stmts, &mut loop_vars)
                    }
                    ModuleItem::Initial(i) | ModuleItem::Final(i) => {
                        super::util::loop_unroll::collect_loop_var_names(&i.stmts, &mut loop_vars)
                    }
                    ModuleItem::Func(f) => {
                        super::util::loop_unroll::collect_loop_var_names(&f.stmts, &mut loop_vars)
                    }
                    _ => {}
                }
            }
            for v in &loop_vars {
                if !signal_map.contains_key(v) {
                    let sid = next_id;
                    next_id += 1;
                    signal_map.insert(*v, sid);
                    signals.push(SignalInfo {
                        name: *v,
                        width: 32,
                        kind: SignalKind::Reg,
                        net_type: NetType::Wire,
                        multi_driver: false,
                        init_val: LogicVec::new(32),
                        array_depth: 1,
                        elem_width: 32,
                        array_dims: vec![],
                        class_name: None,
                        is_string: false,
                        is_mailbox: false,
                        is_semaphore: false,
                        is_real: false,
                        is_2state: true,
                        is_dynamic: false,
                        is_queue: false,
                        is_associative: false,
                        is_signed: true,
                        is_const: false,
                        msb: 31,
                        lsb: 0,
                        struct_fields: vec![],
                        packed_dims: vec![],
                        delay_rise: None,
                        delay_fall: None,
                        iface_type: None,
                        iface_modport: None,
                    });
                }
            }
        }
        // PRE-PASS implicit net: Verilog-2001 mengizinkan ident TAK dikenal
        // dalam koneksi port OUTPUT/INOUT instance menjadi implicit wire.
        // Koneksi input yang MENGONSUMSI ident tersebut boleh muncul LEBIH
        // DULU di source (chip_earlgrey `scanmode`, chip_darjeeling
        // `es_rng_fips`): `.scanmode_i(scanmode)` di baris 421 sebelum
        // `.dft_scan_md_o(scanmode)` di baris 1014). Tanpa pre-pass, konsumsi
        // input gagal resolve → E2001. Scan SEMUA instance dulu (lebar 1-bit,
        // di-upgrade di `implicit_declare_port_idents` saat koneksi output
        // diproses) — helper idempoten, jadi tidak dobel.
        for pre_item in &expanded_items {
            let ModuleItem::Instance(pre_inst) = pre_item else {
                continue;
            };
            let pre_target = self
                .module_idx
                .get(&pre_inst.module_name)
                .and_then(|&i| self.design.modules.get(i));
            let Some(pre_tm) = pre_target else {
                continue;
            };
            for (i, conn) in pre_inst.port_conns.iter().enumerate() {
                let out_like: Option<(bool, &Expr)> = match conn {
                    PortConnection::Positional(expr) => pre_tm.ports.get(i).map(|p| {
                        (
                            matches!(p.direction, PortDirection::Output | PortDirection::Inout),
                            expr,
                        )
                    }),
                    PortConnection::Named { port, expr } => {
                        pre_tm.ports.iter().find(|p| p.name == *port).map(|p| {
                            (
                                matches!(p.direction, PortDirection::Output | PortDirection::Inout),
                                expr,
                            )
                        })
                    }
                    PortConnection::Unconnected { .. } => None,
                };
                if let Some((true, e)) = out_like {
                    self.implicit_declare_port_idents(
                        e,
                        &mut signal_map,
                        &mut signals,
                        &mut next_id,
                    );
                }
            }
        }

        // LRM §10.5: variabel hanya boleh satu continuous driver — set id
        // variabel yang sudah didorong `assign` di module ini.
        let mut cont_driven_vars: std::collections::HashSet<usize> =
            std::collections::HashSet::new();
        for item in &expanded_items {
            let item_kind = match item {
                ModuleItem::Always(_) => "always",
                ModuleItem::Initial(_) => "initial",
                ModuleItem::Final(_) => "final",
                ModuleItem::Assign(_) => "assign",
                ModuleItem::Instance(_) => "instance",
                ModuleItem::Func(_) => "func",
                ModuleItem::Typedef(_) => "typedef",
                ModuleItem::Decl(_) => "decl",
                _ => "other",
            };
            let item_t0 = std::time::Instant::now();
            let item_ck = |kind: &str, t0: &std::time::Instant| {
                let e = t0.elapsed();
                if dbg_step && e.as_micros() > 200_000 {
                    eprintln!(
                        "[DBG-STEP] {}: item<{}> in {}us",
                        module.name.as_str(),
                        kind,
                        e.as_micros()
                    );
                }
            };
            match item {
                // LANG-04/11/12/13: module-level concurrent assertion property
                // boolean — ubah jadi always block ber-clock (dari clock_event
                // assertion) agar engine mengevaluasi tiap edge clock.
                ModuleItem::PropertyAssert(stmt) => {
                    let clock_event = match stmt.as_ref() {
                        Stmt::Assert { clock_event, .. }
                        | Stmt::Assume { clock_event, .. }
                        | Stmt::Cover { clock_event, .. }
                        | Stmt::PropertySeq { clock_event, .. } => clock_event.clone(),
                        _ => None,
                    };
                    if let Some(ce) = clock_event {
                        let ev = match &ce {
                            mivon_ast::types::ClockEvent::Posedge(s) => {
                                SensitivityEvent::PosEdge(Expr::Ident {
                                    name: *s,
                                    line: 0,
                                    col: 0,
                                })
                            }
                            mivon_ast::types::ClockEvent::Negedge(s) => {
                                SensitivityEvent::NegEdge(Expr::Ident {
                                    name: *s,
                                    line: 0,
                                    col: 0,
                                })
                            }
                            mivon_ast::types::ClockEvent::Edge(s) => {
                                SensitivityEvent::Level(Expr::Ident {
                                    name: *s,
                                    line: 0,
                                    col: 0,
                                })
                            }
                        };
                        let always = AlwaysBlock {
                            kind: AlwaysKind::Always,
                            // Bending assign tersintesis — tanpa posisi source.
                            line: 0,
                            col: 0,
                            sensitivity: Some(SensitivityList { events: vec![ev] }),
                            stmts: vec![stmt.as_ref().clone()],
                        };
                        match self.elaborate_always(&always, &signal_map, &signals) {
                            Ok(process) => processes.push(process),
                            Err(e) => {
                                let mut diag = e.to_diagnostic();
                                if !self.is_current_module_reachable()
                                    || self.is_fragment_module()
                                    || self.is_current_module_only_override_used()
                                {
                                    diag.level = DiagLevel::Warning;
                                }
                                self.diag_sink.push(diag);
                            }
                        }
                    } else {
                        // Tanpa clock event — evaluasi sebagai proses initial
                        // sekali (bentuk langka; fallback aman).
                        let name = format_sym(b"initial_prop_", proc_counter);
                        proc_counter += 1;
                        *self.current_proc_name.borrow_mut() = Some(name);
                        let body_res = self.elaborate_stmt_block(
                            std::slice::from_ref(stmt.as_ref()),
                            &signal_map,
                            known_modules,
                            &signals,
                        );
                        *self.current_proc_name.borrow_mut() = None;
                        match body_res {
                            Ok(body) => processes.push(Process::Initial { name, body }),
                            Err(e) => {
                                let mut diag = e.to_diagnostic();
                                if !self.is_current_module_reachable()
                                    || self.is_fragment_module()
                                    || self.is_current_module_only_override_used()
                                {
                                    diag.level = DiagLevel::Warning;
                                }
                                self.diag_sink.push(diag);
                            }
                        }
                    }
                }
                ModuleItem::Always(always) => {
                    match self.elaborate_always(always, &signal_map, &signals) {
                        Ok(process) => {
                            processes.push(process);
                        }
                        Err(e) => {
                            // Process ini di-skip agar module tetap terdaftar dengan
                            // signal-nya, TAPI error dipertahankan level aslinya
                            // (Error). Error di satu tempat bersifat GLOBAL: gate di
                            // main.rs memblokir simulasi & VCD sampai semua bersih.
                            // F38: module unreachable → downgrade ke warning.
                            let mut diag = e.to_diagnostic();
                            if !self.is_current_module_reachable()
                                || self.is_fragment_module()
                                || self.is_current_module_only_override_used()
                            {
                                diag.level = DiagLevel::Warning;
                            }
                            self.diag_sink.push(diag);
                        }
                    }
                    item_ck(item_kind, &item_t0);
                }
                ModuleItem::Initial(initial) => {
                    // SIM-29: set nama proses SEBELUM elaborate agar stmt_lines
                    // tercatat dengan key yang SAMA dengan record_line_hit.
                    let name = format_sym(b"initial_", proc_counter);
                    proc_counter += 1;
                    *self.current_proc_name.borrow_mut() = Some(name);
                    let body_res = self.elaborate_stmt_block(
                        &initial.stmts,
                        &signal_map,
                        known_modules,
                        &signals,
                    );
                    *self.current_proc_name.borrow_mut() = None;
                    match body_res {
                        Ok(body) => {
                            processes.push(Process::Initial { name, body });
                        }
                        Err(e) => {
                            // Error GLOBAL (lihat komentar di Always).
                            let mut diag = e.to_diagnostic();
                            if !self.is_current_module_reachable()
                                || self.is_fragment_module()
                                || self.is_current_module_only_override_used()
                            {
                                diag.level = DiagLevel::Warning;
                            }
                            self.diag_sink.push(diag);
                        }
                    }
                    item_ck(item_kind, &item_t0);
                }
                ModuleItem::Final(final_block) => {
                    // SIM-29: set nama proses SEBELUM elaborate.
                    let name = format_sym(b"final_", proc_counter);
                    proc_counter += 1;
                    *self.current_proc_name.borrow_mut() = Some(name);
                    let body_res = self.elaborate_stmt_block(
                        &final_block.stmts,
                        &signal_map,
                        known_modules,
                        &signals,
                    );
                    *self.current_proc_name.borrow_mut() = None;
                    match body_res {
                        Ok(body) => {
                            processes.push(Process::Final { name, body });
                        }
                        Err(e) => {
                            // Error GLOBAL (lihat komentar di Always).
                            let mut diag = e.to_diagnostic();
                            if !self.is_current_module_reachable()
                                || self.is_fragment_module()
                                || self.is_current_module_only_override_used()
                            {
                                diag.level = DiagLevel::Warning;
                            }
                            self.diag_sink.push(diag);
                        }
                    }
                    item_ck(item_kind, &item_t0);
                }
                ModuleItem::Assign(assign) => {
                    // Undeclared identifier (LHS atau RHS) → implicit net
                    // (semantik Verilog; pola generated code OpenTitan seperti
                    // `assign tl_reg_h2d = tl_i;` dan `assign tl_o_pre =
                    // tl_reg_d2h;` di mana net `tl_reg_d2h` tak terdeklarasi
                    // dulu dikoneksikan ke reg block yang di-optimalkan).
                    // Lebar net LHS diambil dari lebar RHS; net RHS = 1-bit.
                    let mut implicit_nets: Vec<(Symbol, usize, usize)> = Vec::new();
                    if let Expr::Ident { name, line, col } = &assign.lhs {
                        if !signal_map.contains_key(name) {
                            implicit_nets.push((*name, *line, *col));
                        }
                    }
                    collect_implicit_net_idents(
                        &assign.rhs,
                        &signal_map,
                        &self.param_vals,
                        &self.pkg_param_ctx,
                        &mut implicit_nets,
                    );
                    for (name, line, col) in implicit_nets {
                        if signal_map.contains_key(&name) {
                            continue;
                        }
                        // Lebar dari rhs; bila tak dapat ditentukan (mis.
                        // replikasi dinamis) warning + fallback 1 — implicit
                        // net sendiri sudah degraded (ident tak dideklarasikan)
                        // sehingga error di sini mematikan desain yang
                        // sebelumnya jalan dengan warning (pola buglog #33).
                        let width = if matches!(&assign.lhs, Expr::Ident { name: ln, .. } if *ln == name)
                        {
                            match super::util::width::compute_expr_width(
                                &assign.rhs,
                                &signal_map,
                                &signals,
                                &self.param_vals,
                                &self.package_symbols,
                            ) {
                                Ok(w) => w.max(1),
                                Err(e) => {
                                    self.elab_warn_at(
                                        DiagCode::WidthMismatchWarning,
                                        format!("lebar implicit net '{name}' tak dapat ditentukan ({e}) — dipakai 1"),
                                        line,
                                        col,
                                    );
                                    1
                                }
                            }
                        } else {
                            1
                        };
                        let sid = next_id;
                        next_id += 1;
                        signal_map.insert(name, sid);
                        signals.push(SignalInfo {
                            name,
                            width,
                            kind: SignalKind::Wire,
                            net_type: NetType::Wire,
                            multi_driver: false,
                            init_val: LogicVec::fill(LogicVal::Z, width),
                            array_depth: 1,
                            elem_width: width,
                            array_dims: vec![],
                            class_name: None,
                            is_string: false,
                            is_mailbox: false,
                            is_semaphore: false,
                            is_real: false,
                            is_2state: false,
                            is_dynamic: false,
                            is_queue: false,
                            is_associative: false,
                            is_signed: false,
                            is_const: false,
                            msb: width - 1,
                            lsb: 0,
                            struct_fields: vec![],
                            packed_dims: vec![],
                            delay_rise: None,
                            delay_fall: None,
                            iface_type: None,
                            iface_modport: None,
                        });
                        self.elab_warn_at(
                            DiagCode::UndefinedSignal,
                            format!(
                                "signal '{}' not declared; creating implicit net (width {})",
                                name, width
                            ),
                            line,
                            col,
                        );
                    }
                    // Convert to a combinational process
                    let lhs_result = self.elaborate_lvalue(&assign.lhs, &signal_map, &signals);
                    let rhs_result = self.elaborate_expr(&assign.rhs, &signal_map, &signals);
                    match (lhs_result, rhs_result) {
                        (Ok(lhs), Ok(mut rhs)) => {
                            // Propagasi lebar konteks LHS → operand
                            // context-determined RHS (LRM §11.8.1).
                            let lhs_w = crate::elaborator::stmt::lvalue_width(&lhs, &signals);
                            if lhs_w > 0 {
                                // Whole-RHS konstanta → fold langsung pada
                                // lebar konteks. JANGAN fold bila RHS
                                // mereferensikan param SIGNED: const_eval
                                // memperlakukan Ident sbg unsigned sehingga
                                // `assign y = (N<0)` (N=-2) salah jadi 0
                                // (probe p19).
                                if sign::expr_refs_signed_param(&assign.rhs, &self.param_is_signed)
                                {
                                    propagate_context_width(&mut rhs, lhs_w, &signals);
                                } else if let Some(c) =
                                    try_fold_const_at_width(&assign.rhs, &self.param_vals, lhs_w)
                                {
                                    rhs = c;
                                } else {
                                    propagate_context_width(&mut rhs, lhs_w, &signals);
                                }
                            }
                            // LRM §10.5: variabel hanya boleh SATU continuous
                            // driver — dua assign ke variabel sama = error
                            // ber-lokasi (dulu lolos diam-diam → hasil beda
                            // antar jalur engine; temuan fuzz differential).
                            {
                                // Hanya SELURUH variabel (IrLValue::Signal):
                                // bit/range select = driver parsial (legal —
                                // mis. generate `assign vld[4] = ...`).
                                if let IrLValue::Signal(id, _) = &lhs {
                                    let id = *id;
                                    let is_var = signals
                                        .get(id)
                                        .map(|s| {
                                            // Hanya variabel internal — port
                                            // dilewati: parser tak menyimpan
                                            // keyword wire/logic di Port, jadi
                                            // `output wire` yang legal
                                            // multi-driver tak bisa dibedakan.
                                            matches!(s.kind, SignalKind::Logic | SignalKind::Reg)
                                        })
                                        .unwrap_or(false);
                                    if is_var && !cont_driven_vars.insert(id) {
                                        let (l, c) =
                                            crate::util::generate::expr_location(&assign.lhs);
                                        let sig_name = signals
                                            .get(id)
                                            .map(|s| s.name.to_string())
                                            .unwrap_or_default();
                                        let e = self.elab_diag_at(
                                            DiagCode::MultipleContinuousDriver,
                                            format!(
                                                "variabel '{sig_name}' didorong lebih dari satu continuous assign (LRM §10.5)"
                                            ),
                                            l,
                                            c,
                                        );
                                        self.diag_sink.push(e.to_diagnostic());
                                    }
                                }
                            }
                            let stmts = vec![IrStmt::BlockingAssign {
                                lhs,
                                rhs,
                                delay: None,
                            }];
                            let sensitivity = collect_sensitivity(&assign.rhs, &signal_map)
                                .into_iter()
                                .map(SignalSensitivity::whole)
                                .collect();
                            processes.push(Process::Combinational {
                                name: format_sym(b"assign_", proc_counter),
                                sensitivity,
                                body: stmts,
                            });
                            proc_counter += 1;
                        }
                        (Err(e), _) | (_, Err(e)) => {
                            // Assign ini di-skip agar module tetap terdaftar.
                            // Downgrade errors in fragment modules (implicit
                            // unit wrappers for include snippets) — their
                            // signals come from the enclosing context, not the
                            // fragment scope (mirrors parse-level fragment
                            // downgrade and `is_current_module_reachable`).
                            // Juga module yang hanya di-instansiasi dengan
                            // override (IR default tak pernah dipakai) — error
                            // elaborasi default-nya palsu (mis. 0/0 config).
                            let mut diag = e.to_diagnostic();
                            if self.is_fragment_module()
                                || self.is_current_module_only_override_used()
                            {
                                diag.level = DiagLevel::Warning;
                            }
                            self.diag_sink.push(diag);
                        }
                    }
                    item_ck(item_kind, &item_t0);
                }
                ModuleItem::Typedef(td) => {
                    // Already collected in pre-pass; register for UserDefined resolution
                    let width = self.typedef_map.get(&td.name).copied().unwrap_or_else(|| {
                        self.resolve_typedef_width_dims(
                            &td.dtype,
                            td.range.as_ref(),
                            &td.extra_packed_dims,
                            &self.param_vals,
                        )
                    });
                    self.typedef_map.insert(td.name, width);
                    self.typedef_dims
                        .insert(td.name, (td.range.clone(), td.extra_packed_dims.clone()));
                    self.register_typedef_kind(td);
                    // Store struct/union field info for member access
                    match &td.dtype {
                        DataType::StructType { members } | DataType::UnionType { members } => {
                            let mut fields = Vec::new();
                            match &td.dtype {
                                DataType::UnionType { members } => {
                                    for m in members {
                                        fields.push(self.struct_field_from_member(m, 0));
                                    }
                                }
                                _ => {
                                    let mut offset = 0usize;
                                    let members_rev: Vec<_> = members.iter().rev().collect();
                                    for m in &members_rev {
                                        let f = self.struct_field_from_member(m, offset);
                                        // Sama seperti di atas: pakai lebar field
                                        // hasil resolve tipe, bukan range mentah.
                                        offset += f.width.max(1);
                                        fields.push(f);
                                    }
                                    fields.reverse();
                                }
                            }
                            self.typedef_field_map.insert(td.name, fields);
                        }
                        _ => {}
                    }
                }
                ModuleItem::Instance(inst) => {
                    // Check if this is a UDP instance
                    let udp_match = self
                        .design
                        .udp_defs
                        .iter()
                        .find(|u| u.name == inst.module_name)
                        .cloned();

                    if let Some(udp) = udp_match {
                        // UDP instance: create combinational process with table lookup
                        let mut sig_ids = Vec::new();
                        for conn in &inst.port_conns {
                            let expr = match conn {
                                PortConnection::Positional(e) => e,
                                PortConnection::Named { expr, .. } => expr,
                                // Port UDP tak terhubung — lewati.
                                PortConnection::Unconnected { .. } => continue,
                            };
                            let sid = self.instance_port_expr_to_signal(
                                expr,
                                &signal_map,
                                &mut signals,
                                &mut next_id,
                                &mut processes,
                                &format!("{}.udp", inst.instance_name),
                                false,
                            )?;
                            sig_ids.push(sid);
                        }
                        if sig_ids.len() < 2 {
                            return Err(self.elab_diag_at(
                                DiagCode::ParamMismatch,
                                format!(
                                    "UDP '{}' requires at least 2 ports (1 output + 1+ inputs)",
                                    udp.name
                                ),
                                udp.line,
                                udp.col,
                            ));
                        }
                        let out_id = sig_ids[0];
                        let in_ids: Vec<SignalId> = sig_ids[1..].to_vec();
                        let mut in_exprs: Vec<IrExpr> =
                            in_ids.iter().map(|id| IrExpr::Signal(*id, 0)).collect();
                        // For sequential UDP, add output state as last arg (state feedback)
                        if udp.is_sequential {
                            in_exprs.push(IrExpr::Signal(out_id, 0));
                        }
                        let mut sensitivity: Vec<SignalSensitivity> = in_ids
                            .iter()
                            .map(|&id| SignalSensitivity::whole(id))
                            .collect();
                        if udp.is_sequential {
                            sensitivity.push(SignalSensitivity::whole(out_id));
                        }
                        let process = Process::Combinational {
                            name: Symbol::intern(&format!(
                                "udp_{}_{}",
                                udp.name, inst.instance_name
                            )),
                            sensitivity: sensitivity.clone(),
                            body: vec![IrStmt::BlockingAssign {
                                lhs: IrLValue::Signal(out_id, 0),
                                rhs: IrExpr::UdpLookup {
                                    udp_name: udp.name,
                                    args: in_exprs,
                                },
                                delay: None,
                            }],
                        };
                        processes.push(process);
                        // Handle initial output for sequential UDP
                        if let Some(ref init_sym) = udp.initial_output {
                            let init_val = match init_sym {
                                UdpSymbol::Zero => LogicVec::fill(LogicVal::Zero, 1),
                                UdpSymbol::One => LogicVec::fill(LogicVal::One, 1),
                                _ => LogicVec::fill(LogicVal::X, 1),
                            };
                            processes.push(Process::Initial {
                                name: Symbol::intern(&format!(
                                    "udp_init_{}_{}",
                                    udp.name, inst.instance_name
                                )),
                                body: vec![IrStmt::BlockingAssign {
                                    lhs: IrLValue::Signal(out_id, 0),
                                    rhs: IrExpr::Const(init_val),
                                    delay: None,
                                }],
                            });
                        }
                    } else if let Some(cd) = self.checker_decls.get(&inst.module_name).cloned() {
                        // LANG-10: checker instance — bind port (positional/
                        // named) ke signal, lalu drive assertion property di
                        // body checker sebagai always block ber-clock (pola
                        // sama dengan ModuleItem::PropertyAssert module-level).
                        let mut bind_map = signal_map.clone();
                        for (i, conn) in inst.port_conns.iter().enumerate() {
                            let (pname, expr) = match conn {
                                PortConnection::Positional(e) => {
                                    (cd.ports.get(i).map(|p| p.name), Some(e))
                                }
                                PortConnection::Named { port, expr } => (Some(*port), Some(expr)),
                                PortConnection::Unconnected { .. } => (None, None),
                            };
                            if let (Some(pname), Some(expr)) = (pname, expr) {
                                let sid = self.instance_port_expr_to_signal(
                                    expr,
                                    &signal_map,
                                    &mut signals,
                                    &mut next_id,
                                    &mut processes,
                                    &format!("{}.{}", inst.instance_name, pname.as_str()),
                                    false,
                                )?;
                                bind_map.insert(pname, sid);
                            }
                        }
                        // Drive assertion property items di body checker.
                        // LANG-50: `let` di dalam checker terlihat oleh body
                        // assertion (IEEE 1800-2017 §17.8 — checker items
                        // mengikuti scope checker); body `let` boleh
                        // mereferensi nama port (ter-bind via bind_map di
                        // elaborate_always). Registrasi dulu sebelum item
                        // loop, lalu dibersihkan agar scope per-instance.
                        let mut inserted_lets: Vec<Symbol> = Vec::new();
                        for item in &cd.items {
                            if let ModuleItem::Let(ld) = item {
                                if let std::collections::hash_map::Entry::Vacant(entry) =
                                    self.let_decls.entry(ld.name)
                                {
                                    entry.insert(ld.clone());
                                    inserted_lets.push(ld.name);
                                }
                            }
                        }
                        for item in &cd.items {
                            let ModuleItem::PropertyAssert(stmt) = item else {
                                continue;
                            };
                            let clock_event = match stmt.as_ref() {
                                Stmt::Assert { clock_event, .. }
                                | Stmt::Assume { clock_event, .. }
                                | Stmt::Cover { clock_event, .. } => clock_event.clone(),
                                _ => None,
                            };
                            if let Some(ce) = clock_event {
                                let ev = match &ce {
                                    mivon_ast::types::ClockEvent::Posedge(s) => {
                                        SensitivityEvent::PosEdge(Expr::Ident {
                                            name: *s,
                                            line: 0,
                                            col: 0,
                                        })
                                    }
                                    mivon_ast::types::ClockEvent::Negedge(s) => {
                                        SensitivityEvent::NegEdge(Expr::Ident {
                                            name: *s,
                                            line: 0,
                                            col: 0,
                                        })
                                    }
                                    mivon_ast::types::ClockEvent::Edge(s) => {
                                        SensitivityEvent::Level(Expr::Ident {
                                            name: *s,
                                            line: 0,
                                            col: 0,
                                        })
                                    }
                                };
                                let always = AlwaysBlock {
                                    kind: AlwaysKind::Always,
                                    // Bending assign tersintesis — tanpa posisi source.
                                    line: 0,
                                    col: 0,
                                    sensitivity: Some(SensitivityList { events: vec![ev] }),
                                    stmts: vec![stmt.as_ref().clone()],
                                };
                                match self.elaborate_always(&always, &bind_map, &signals) {
                                    Ok(process) => processes.push(process),
                                    Err(e) => {
                                        let mut diag = e.to_diagnostic();
                                        if !self.is_current_module_reachable()
                                            || self.is_fragment_module()
                                        {
                                            diag.level = DiagLevel::Warning;
                                        }
                                        self.diag_sink.push(diag);
                                    }
                                }
                            }
                        }
                        // Bersihkan scope let checker yang baru di-register.
                        for n in inserted_lets {
                            self.let_decls.remove(&n);
                        }
                    } else {
                        // Regular module instance
                        if std::env::var("DBG_FLATTEN_PARAM").is_ok() {
                            eprintln!(
                                "[DBG-INST] name={} mod={} param_assigns={} port_conns={}",
                                inst.instance_name,
                                inst.module_name,
                                inst.param_assigns.len(),
                                inst.port_conns.len()
                            );
                        }
                        let mut port_map = HashMap::new();
                        // Look up target module to get port order for positional connections
                        let target_module: Option<&Module> = self
                            .module_idx
                            .get(&inst.module_name)
                            .and_then(|&i| self.design.modules.get(i))
                            .or_else(|| {
                                self.design
                                    .modules
                                    .iter()
                                    .find(|m| m.name == inst.module_name)
                            });
                        // LANG-45: instance interface (`bus_if b(clk)`) tidak
                        // ada di `design.modules` (hanya `design.interfaces`),
                        // jadi daftar port diambil dari interface agar koneksi
                        // positional/named ikut ter-wire saat flatten.
                        let target_ports: Option<&Vec<Port>> =
                            target_module.map(|m| &m.ports).or_else(|| {
                                self.design
                                    .interfaces
                                    .iter()
                                    .find(|i| i.name == inst.module_name)
                                    .map(|i| &i.ports)
                            });
                        for (i, conn) in inst.port_conns.iter().enumerate() {
                            match conn {
                                PortConnection::Positional(expr) => {
                                    if let Some(ports) = target_ports {
                                        if let Some(port) = ports.get(i) {
                                            // Verilog-2001 implicit net: ident tak
                                            // dikenal dalam koneksi OUTPUT/INOUT port
                                            // jadi wire 1-bit (prim_diff_encode
                                            // `diff_n_buf`, chip_* `scanmode`/
                                            // `es_rng_fips`). Input port TETAP error
                                            // (sesuai LRM & test regresi).
                                            if matches!(
                                                port.direction,
                                                PortDirection::Output | PortDirection::Inout
                                            ) {
                                                self.implicit_declare_port_idents(
                                                    expr,
                                                    &mut signal_map,
                                                    &mut signals,
                                                    &mut next_id,
                                                );
                                            }
                                            let sig_id = self.instance_port_expr_to_signal(
                                                expr,
                                                &signal_map,
                                                &mut signals,
                                                &mut next_id,
                                                &mut processes,
                                                &format!("{}.{}", inst.instance_name, port.name),
                                                matches!(
                                                    port.direction,
                                                    PortDirection::Output | PortDirection::Inout
                                                ),
                                            )?;
                                            port_map.insert(port.name, sig_id);
                                        }
                                    }
                                }
                                PortConnection::Named { port, .. }
                                    if *port == Symbol::intern("*") =>
                                {
                                    // `.*` sentinel (IEEE 1800 §23.2.2.3): sambung
                                    // tiap port target_module ke ident bernama sama
                                    // di scope pemanggil. Port yg sudah terhubung
                                    // eksplisit (campuran `.a(x), .*`) dipertahankan.
                                    // Input tanpa signal bernama sama → skip
                                    // (unconnected, tanpa error — konservatif).
                                    if let Some(ports) = target_ports {
                                        let star_ports: Vec<(Symbol, bool)> = ports
                                            .iter()
                                            .map(|p| {
                                                (
                                                    p.name,
                                                    matches!(
                                                        p.direction,
                                                        PortDirection::Output
                                                            | PortDirection::Inout
                                                    ),
                                                )
                                            })
                                            .collect();
                                        for (pname, is_output_like) in star_ports {
                                            if port_map.contains_key(&pname) {
                                                continue;
                                            }
                                            let ident = Expr::Ident {
                                                name: pname,
                                                line: 0,
                                                col: 0,
                                            };
                                            if !is_output_like && !signal_map.contains_key(&pname) {
                                                continue; // input tanpa pasangan → unconnected
                                            }
                                            if is_output_like {
                                                self.implicit_declare_port_idents(
                                                    &ident,
                                                    &mut signal_map,
                                                    &mut signals,
                                                    &mut next_id,
                                                );
                                            }
                                            let sig_id = self.instance_port_expr_to_signal(
                                                &ident,
                                                &signal_map,
                                                &mut signals,
                                                &mut next_id,
                                                &mut processes,
                                                &format!("{}.{}", inst.instance_name, pname),
                                                is_output_like,
                                            )?;
                                            port_map.insert(pname, sig_id);
                                        }
                                    }
                                }
                                PortConnection::Named { port, expr } => {
                                    // Implicit net hanya untuk output/inout port
                                    // (aturan Verilog-2001).
                                    let is_output_like = target_ports
                                        .and_then(|ps| ps.iter().find(|p| p.name == *port))
                                        .map(|p| {
                                            matches!(
                                                p.direction,
                                                PortDirection::Output | PortDirection::Inout
                                            )
                                        })
                                        .unwrap_or(false);
                                    if is_output_like {
                                        self.implicit_declare_port_idents(
                                            expr,
                                            &mut signal_map,
                                            &mut signals,
                                            &mut next_id,
                                        );
                                    }
                                    let sig_id = self.instance_port_expr_to_signal(
                                        expr,
                                        &signal_map,
                                        &mut signals,
                                        &mut next_id,
                                        &mut processes,
                                        &format!("{}.{}", inst.instance_name, port),
                                        is_output_like,
                                    )?;
                                    port_map.insert(*port, sig_id);
                                }
                                // Port tak terhubung (`.port()`): TIDAK buat
                                // stub/port_assign (bukan literal 0!) — port
                                // child tetap internal: output didorong child,
                                // input mengambang Z/X. port_map tanpa entry →
                                // flatten mempertahankan signal port child.
                                PortConnection::Unconnected { .. } => {}
                            }
                        }
                        // Resolve parameter overrides to integer values.
                        // Override BUKAN ekspresi konstan (mis. sinyal) adalah
                        // ilegal LRM — error di titik override (bukan tebak 0
                        // diam-diam seperti sebelumnya).
                        let mut param_map = HashMap::new();
                        // ELAB-13 (13): lebar self-determined ekspresi
                        // override — `param_map` hanya nilai i64, lebar tipe
                        // override (LRM 6.20.2) harus dibawa terpisah ke
                        // elaborasi child (flatten).
                        let mut param_width_map: HashMap<Symbol, (usize, bool)> = HashMap::new();
                        // ELAB-13 (17): override berbentuk identifier
                        // (#(.P(Q))) mengambil lebar/signedness Q dari
                        // parameter modul INDUK, bukan lebar default child.
                        let parent_scope = crate::util::param_util::OverrideScope {
                            widths: &self.param_widths,
                            signed: &self.param_is_signed,
                            packages: &self.design.packages,
                        };
                        for (pname, pexpr) in &inst.param_assigns {
                            let is_type_param = target_module.is_some_and(|tm| {
                                tm.params
                                    .iter()
                                    .any(|p| p.is_type_param && p.name == *pname)
                            });
                            let val = match const_eval_with_params(pexpr, &effective_params) {
                                Ok(v) => v,
                                Err(e) => {
                                    // Type param override by name (e.g.
                                    // `#(.T(MyType))`) is not a constant value;
                                    // leave resolution to the re-bucket below.
                                    let type_name = match pexpr {
                                        Expr::Ident { name, .. } => Some(name.as_str().to_string()),
                                        Expr::ScopedIdent { package, item, .. } => {
                                            Some(format!("{}::{}", package.as_str(), item.as_str()))
                                        }
                                        _ => None,
                                    };
                                    let known_type = if let Some(tn) = &type_name {
                                        let tn_sym = Symbol::intern(tn);
                                        self.typedef_map.contains_key(&tn_sym)
                                            || self.package_symbols.values().any(|items| {
                                                matches!(
                                                    items.get(&tn_sym),
                                                    Some(PackageItem::Typedef(_))
                                                )
                                            })
                                            || self.cur_type_param_widths.contains_key(&tn_sym)
                                            || self.resolve_cast_name_width(tn).is_some()
                                            || self.design.modules.iter().any(|m| {
                                                m.params.iter().any(|pp| {
                                                    pp.is_type_param && pp.name.as_str() == *tn
                                                })
                                            })
                                    } else {
                                        false
                                    };
                                    // Skip when target module is unknown (cannot
                                    // verify) — avoids errors on unreachable modules.
                                    // For known type params, skip only if the value
                                    // is a recognized type name (so unknown types
                                    // like NopeUnknown still error).
                                    if target_module.is_none() || (is_type_param && known_type) {
                                        continue;
                                    }
                                    if is_type_param {
                                        // fallback: nothing; already handled above
                                    }
                                    let (l, c) = expr_location(pexpr);
                                    // Override positional disimpan parser sebagai
                                    // `__paramN` — tampilkan sebagai indeks agar
                                    // terbaca (`positional #3`), bukan nama semu.
                                    let what = pname.as_str().strip_prefix("__param").map_or_else(
                                        || format!("override parameter '{pname}'"),
                                        |n| format!("override parameter positional #{n}"),
                                    );
                                    let expect = if is_type_param {
                                        "bukan ekspresi konstan maupun nama tipe yang dikenal"
                                    } else {
                                        "bukan ekspresi konstan"
                                    };
                                    return Err(self.elab_diag_at(
                                        DiagCode::ParamMismatch,
                                        format!(
                                            "{what} {expect} \
                                             pada instance '{}' — nilai parameter harus dapat \
                                             dievaluasi saat elaborasi ({e})",
                                            inst.instance_name.as_str()
                                        ),
                                        l,
                                        c,
                                    ));
                                }
                            };
                            param_map.insert(*pname, val);
                            let child_is_type_param = target_module.is_some_and(|tm| {
                                tm.params
                                    .iter()
                                    .any(|p| p.name == *pname && p.is_type_param)
                            });
                            match crate::util::param_util::override_expr_width(
                                pexpr,
                                &effective_params,
                                Some(&parent_scope),
                            ) {
                                Some(w) => {
                                    let signed = crate::util::param_util::override_expr_signed(
                                        pexpr,
                                        &effective_params,
                                        Some(&parent_scope),
                                    )
                                    .unwrap_or(false);
                                    param_width_map.insert(*pname, (w, signed));
                                }
                                // ELAB-13 (17): bentuk override yang lebarnya
                                // tak dapat diinferensi (part-select, ekspresi
                                // biner, cast nama tipe, ...) memakai lebar
                                // integer 32 — JANGAN mewarisi lebar literal
                                // default child, yang sejak (17) bisa > 32.
                                // HANYA bila pemotongan ke 32 bit tidak
                                // menghilangkan bit nilai (mis. part-select 32
                                // bit); bila nilai butuh > 32 bit, JANGAN pasang
                                // batasan lebar — memaksa 32 akan memotong nilai
                                // (miscompilation senyap).
                                None if !child_is_type_param
                                    && (0..=u32::MAX as i64).contains(&val) =>
                                {
                                    // Hanya bila lebar default child memang
                                    // > 32 (default 8/16/4 bit dibiarkan).
                                    let decl_w = target_module
                                        .and_then(|tm| tm.params.iter().find(|p| p.name == *pname))
                                        .and_then(
                                            crate::util::param_util::param_decl_default_width,
                                        );
                                    if decl_w.is_some_and(|w| w > 32) {
                                        param_width_map.insert(*pname, (32, false));
                                    }
                                }
                                None => {}
                            }
                            // Override berupa Ident/ScopedIdent yang merujuk
                            // struct-parameter (field-nya SUDAH ter-flatten di
                            // `effective_params` sebagai `name.field`, mis.
                            // `CVA6Cfg.XLEN`/`CVA6Cfg.VpnLen`) — contoh
                            // `.CVA6Cfg(CVA6Cfg)` di CVA6. `const_eval_with_params`
                            // hanya mengambil nama utuh → skalar 0, sehingga field
                            // ter-flatten HILANG dan member access `CVA6Cfg.XLEN` di
                            // child gagal const-eval → "dynamic range select not
                            // supported" / E3003 (pola CVA6). Salin seluruh key
                            // `name.*` ke param_map (sebagai `pname.field`) agar child
                            // menerima struct-field sebagai skalar — diteruskan oleh
                            // passthrough `param.field` di resolve_param_values_with_ctx.
                            let mut ref_bases: Vec<Symbol> = Vec::new();
                            match pexpr {
                                Expr::Ident { name, .. } => ref_bases.push(*name),
                                Expr::ScopedIdent { package, item, .. } => {
                                    ref_bases
                                        .push(Symbol::intern(&format!("{}::{}", package, item)));
                                    ref_bases.push(*item);
                                }
                                _ => {}
                            }
                            for rb in &ref_bases {
                                if let Some(fields) = struct_field_map.get(rb) {
                                    for (field, fv) in fields {
                                        param_map.insert(
                                            Symbol::intern(&format!(
                                                "{}.{}",
                                                pname.as_str(),
                                                field.as_str()
                                            )),
                                            *fv,
                                        );
                                    }
                                }
                            }
                            // Override STRUCT package (`Info = PartInfoDefault`,
                            // `Info = PartInfo[k]`): `const_eval_with_params`
                            // mengubah override struct menjadi skalar 0 (flatten
                            // struct→0) sehingga member keys `Info.<field>`
                            // HILANG dan generate if `Info.integrity` di child
                            // gagal const-eval (error E3001/E3003 "member access
                            // not allowed" — pola otp_ctrl_part_buf/unbuf).
                            // Salin member keys dari index struct package
                            // (pkg_struct_ref_index) ke param_map agar child
                            // menerima `Info.integrity` dst. sebagai skalar.
                            if let Some(fields) =
                                self.struct_override_fields(pexpr, &effective_params)
                            {
                                for f in &fields {
                                    if let Some(fname) = f.name {
                                        if let CVal::Scalar(v) = f.val {
                                            param_map.insert(
                                                Symbol::intern(&format!(
                                                    "{}.{}",
                                                    pname.as_str(),
                                                    fname.as_str()
                                                )),
                                                v,
                                            );
                                        }
                                    }
                                }
                            }
                            // Override struct-LITERAL (`#(.CFG('{A:8,B:4}))` /
                            // `#(.CFG(T'{A:8,B:4}))`, pola cva6_tlb `CVA6Cfg`):
                            // `const_eval_with_params` melipat StructLit→0
                            // (const_eval.rs) sehingga key `pname.field` HILANG
                            // dan member access `CFG.A` di child gagal → E3001
                            // "dynamic range select not supported" sesat.
                            // Flatten tiap member Named ke `pname.field` agar
                            // child menerima field sebagai skalar (simetris
                            // dgn dua blok penyalinan di atas).
                            let lit_members: Option<&Vec<StructLitMember>> = match pexpr {
                                Expr::StructLit { members, .. } => Some(members),
                                Expr::Cast { expr: inner, .. } => match inner.as_ref() {
                                    Expr::StructLit { members, .. } => Some(members),
                                    _ => None,
                                },
                                _ => None,
                            };
                            if let Some(members) = lit_members {
                                for m in members {
                                    if let StructLitMember::Named(fname, fexpr) = m {
                                        if let Ok(fv) =
                                            const_eval_with_params(fexpr, &effective_params)
                                        {
                                            param_map.insert(
                                                Symbol::intern(&format!(
                                                    "{}.{}",
                                                    pname.as_str(),
                                                    fname.as_str()
                                                )),
                                                fv,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        let mut type_param_map: HashMap<Symbol, usize> = HashMap::new();
                        let mut type_param_struct_fields_map: HashMap<
                            Symbol,
                            Vec<StructFieldInfo>,
                        > = HashMap::new();
                        for (pname, ta) in &inst.type_param_assigns {
                            // Override type param `#(.T(Word16))` — lebar dari
                            // UserDefined harus di-RESOLVE ke typedef
                            // (`resolve_type_width`), bukan `dt.width()` yang
                            // selalu 1 utk UserDefined. Override literal
                            // (`#(.T(logic[15:0]))`) memakai range yang
                            // disimpan parser (F32: sebelumnya dibuang → 1).
                            // Gagal resolve → fallback dt.width().
                            let w = if let Some((msb, lsb)) = &ta.range {
                                match (
                                    const_eval_with_params(msb, &effective_params),
                                    const_eval_with_params(lsb, &effective_params),
                                ) {
                                    (Ok(m), Ok(l)) => m.abs_diff(l) as usize + 1,
                                    _ => self
                                        .resolve_type_width(&ta.dtype)
                                        .unwrap_or_else(|_| ta.dtype.width()),
                                }
                            } else {
                                self.resolve_type_width(&ta.dtype)
                                    .unwrap_or_else(|_| ta.dtype.width())
                            };
                            type_param_map.insert(*pname, w);
                            // Struct fields for type param override.
                            let sf = if let Some((_, _)) = &ta.range {
                                None
                            } else {
                                match &ta.dtype {
                                    DataType::StructType { .. } | DataType::UnionType { .. } => {
                                        Some(self.compute_struct_fields(&ta.dtype))
                                    }
                                    DataType::UserDefined(t) => {
                                        self.lookup_struct_fields(t.as_str())
                                    }
                                    _ => None,
                                }
                            };
                            if let Some(fields) = sf {
                                if !fields.is_empty() {
                                    type_param_struct_fields_map.insert(*pname, fields);
                                }
                            }
                        }
                        // Re-bucket: override type param yang ter-parse sebagai
                        // VALUE (`#(.T(Wide16))` — Ident bukan type-token) →
                        // pindahkan ke type_param_map bila pname adalah type
                        // param target & nilainya me-resolve sebagai tipe.
                        // Tanpa ini override typedef tak pernah berlaku
                        // (T tetap default). Value param tak tersentuh
                        // (pname-nya bukan type param).
                        if let Some(tm) = target_module {
                            for p in &tm.params {
                                if !p.is_type_param || type_param_map.contains_key(&p.name) {
                                    continue;
                                }
                                let type_name = match inst.param_assigns.get(&p.name) {
                                    Some(Expr::Ident { name, .. }) => {
                                        Some(name.as_str().to_string())
                                    }
                                    Some(Expr::ScopedIdent { package, item, .. }) => {
                                        Some(format!("{}::{}", package.as_str(), item.as_str()))
                                    }
                                    _ => None,
                                };
                                if let Some(tn) = type_name {
                                    let tn_sym = Symbol::intern(&tn);
                                    let is_known = self.typedef_map.contains_key(&tn_sym)
                                        || self.package_symbols.values().any(|items| {
                                            matches!(
                                                items.get(&tn_sym),
                                                Some(PackageItem::Typedef(_))
                                            )
                                        })
                                        || self.cur_type_param_widths.contains_key(&tn_sym)
                                        || self.resolve_cast_name_width(&tn).is_some();
                                    if is_known {
                                        let w = self
                                            .resolve_type_width(&DataType::UserDefined(tn_sym))
                                            .unwrap_or(1);
                                        type_param_map.insert(p.name, w);
                                        param_map.remove(&p.name);
                                        // struct fields for re-bucketed type param
                                        if let Some(fields) =
                                            self.lookup_struct_fields(&tn).or_else(|| {
                                                self.cur_type_param_struct_fields
                                                    .get(&tn_sym)
                                                    .cloned()
                                            })
                                        {
                                            if !fields.is_empty() {
                                                type_param_struct_fields_map.insert(p.name, fields);
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        if let Some(range) = &inst.range {
                            let msb = const_eval_with_params(&range.msb, &effective_params)
                                .map_err(|e| {
                                    self.elab_diag_at(
                                        DiagCode::SimulationError,
                                        format!("instance range bound evaluation failed: {}", e),
                                        inst.line,
                                        inst.col,
                                    )
                                })?;
                            let lsb = const_eval_with_params(&range.lsb, &effective_params)
                                .map_err(|e| {
                                    self.elab_diag_at(
                                        DiagCode::SimulationError,
                                        format!("instance range bound evaluation failed: {}", e),
                                        inst.line,
                                        inst.col,
                                    )
                                })?;
                            let (start, end) = if msb >= lsb { (lsb, msb) } else { (msb, lsb) };
                            let pm = std::sync::Arc::new(port_map);
                            let pam = std::sync::Arc::new(param_map);
                            let tpam = std::sync::Arc::new(type_param_map);
                            let pwam = std::sync::Arc::new(param_width_map);
                            for idx in start..=end {
                                let inst_name = format!("{}[{}]", inst.instance_name, idx);
                                sub_instances.push(IrInstance {
                                    module_name: inst.module_name,
                                    instance_name: Symbol::intern(&inst_name),
                                    port_map: pm.clone(),
                                    param_map: pam.clone(),
                                    type_param_map: tpam.clone(),
                                    type_param_struct_fields: std::sync::Arc::new(
                                        type_param_struct_fields_map.clone(),
                                    ),
                                    line: inst.line,
                                    col: inst.col,
                                    attrs: inst.attrs.clone(),
                                    param_width_map: pwam.clone(),
                                });
                            }
                        } else {
                            sub_instances.push(IrInstance {
                                module_name: inst.module_name,
                                instance_name: inst.instance_name,
                                port_map: std::sync::Arc::new(port_map),
                                param_map: std::sync::Arc::new(param_map),
                                type_param_map: std::sync::Arc::new(type_param_map),
                                type_param_struct_fields: std::sync::Arc::new(
                                    type_param_struct_fields_map,
                                ),
                                line: inst.line,
                                col: inst.col,
                                attrs: inst.attrs.clone(),
                                param_width_map: std::sync::Arc::new(param_width_map),
                            });
                        }
                    }
                    item_ck(item_kind, &item_t0);
                }
                ModuleItem::VirtualInterface {
                    iface_type,
                    modport,
                    vif_name,
                } => {
                    // Create a signal for the virtual interface variable
                    let sid = next_id;
                    next_id += 1;
                    signal_map.insert(*vif_name, sid);
                    signals.push(SignalInfo {
                        name: *vif_name,
                        width: 64,
                        kind: SignalKind::Reg,
                        net_type: NetType::Wire,
                        multi_driver: false,
                        init_val: LogicVec::new(64),
                        array_depth: 1,
                        elem_width: 64,
                        array_dims: vec![],
                        class_name: Some(*iface_type),
                        is_string: false,
                        is_mailbox: false,
                        is_semaphore: false,
                        is_real: false,
                        is_2state: true,
                        is_dynamic: false,
                        is_queue: false,
                        is_associative: false,
                        is_signed: false,
                        is_const: false,
                        msb: 63,
                        lsb: 0,
                        struct_fields: vec![],
                        packed_dims: vec![],
                        delay_rise: None,
                        delay_fall: None,
                        iface_type: Some(*iface_type),
                        iface_modport: *modport,
                    });
                }
                ModuleItem::Gate(gate) => {
                    if gate.ports.len() < 2 {
                        return Err(self.elab_diag_at(
                            DiagCode::ParamMismatch,
                            format!(
                                "gate requires at least 2 ports (gate type: {:?}, got {} ports)",
                                gate.gate_type,
                                gate.ports.len()
                            ),
                            gate.line,
                            gate.col,
                        ));
                    }
                    // Port output harus signal; port input boleh ekspresi arbitrer
                    // (mis. `buf b0 (out, a && b);` — ekspresi di-elaborate ke IR).
                    let (out_exprs, in_src): (Vec<&Expr>, Vec<&Expr>) = match gate.gate_type {
                        GateType::And
                        | GateType::Or
                        | GateType::Nand
                        | GateType::Nor
                        | GateType::Xor
                        | GateType::Xnor => {
                            (vec![&gate.ports[0]], gate.ports[1..].iter().collect())
                        }
                        GateType::Buf | GateType::Not => {
                            let (outs, inputs) = gate.ports.split_at(gate.ports.len() - 1);
                            (outs.iter().collect(), inputs.iter().collect())
                        }
                    };
                    let mut out_ids = Vec::with_capacity(out_exprs.len());
                    for port in &out_exprs {
                        let out_id = match port {
                            Expr::Ident { name, line, col } => {
                                if let Some(&sid) = signal_map.get(name) {
                                    sid
                                } else {
                                    // Undeclared gate output → implicit 1-bit net
                                    // (semantik SystemVerilog: identifier tanpa
                                    // deklarasi menjadi net 1-bit).
                                    self.elab_warn_at(
                                        DiagCode::UndefinedSignal,
                                        format!(
                                            "signal '{}' not declared for gate; creating implicit 1-bit net",
                                            name
                                        ),
                                        *line,
                                        *col,
                                    );
                                    let sid = next_id;
                                    next_id += 1;
                                    signal_map.insert(*name, sid);
                                    signals.push(SignalInfo {
                                        name: *name,
                                        width: 1,
                                        kind: SignalKind::Wire,
                                        net_type: NetType::Wire,
                                        multi_driver: false,
                                        init_val: LogicVec::fill(LogicVal::Z, 1),
                                        array_depth: 1,
                                        elem_width: 1,
                                        array_dims: vec![],
                                        class_name: None,
                                        is_string: false,
                                        is_mailbox: false,
                                        is_semaphore: false,
                                        is_real: false,
                                        is_2state: false,
                                        is_dynamic: false,
                                        is_queue: false,
                                        is_associative: false,
                                        is_signed: false,
                                        is_const: false,
                                        msb: 0,
                                        lsb: 0,
                                        struct_fields: vec![],
                                        packed_dims: vec![],
                                        delay_rise: None,
                                        delay_fall: None,
                                        iface_type: None,
                                        iface_modport: None,
                                    });
                                    sid
                                }
                            }
                            _ => {
                                return Err(self.elab_diag_at(DiagCode::InstanceNotFound, format!(
                                    "gate output port must be a simple signal (port expression: {:?})",
                                    port
                                ), expr_location(port).0, expr_location(port).1))
                            }
                        };
                        out_ids.push(out_id);
                    }
                    let in_exprs: Vec<IrExpr> = in_src
                        .iter()
                        .map(|p| self.elaborate_expr(p, &signal_map, &signals))
                        .collect::<Result<_, _>>()?;
                    let mut gate_sens: Vec<SignalSensitivity> = Vec::new();
                    for p in &in_src {
                        for id in collect_sensitivity(p, &signal_map) {
                            gate_sens.push(SignalSensitivity::whole(id));
                        }
                    }
                    let gate_expr = build_gate_expr(&gate.gate_type, &in_exprs);
                    for &out_id in &out_ids {
                        let process = Process::Combinational {
                            name: Symbol::intern(&format!("gate_{}", out_id)),
                            sensitivity: gate_sens.clone(),
                            body: vec![IrStmt::BlockingAssign {
                                lhs: IrLValue::Signal(out_id, 0),
                                rhs: gate_expr.clone(),
                                delay: None,
                            }],
                        };
                        processes.push(process);
                    }
                }
                ModuleItem::SequenceDecl {
                    name, args, expr, ..
                } => {
                    // Register sequence declaration for reference in assertions
                    let seq_ir = self.elaborate_sva_seq_expr(expr, &signal_map, &signals)?;
                    self.sequence_decls.insert(*name, (args.clone(), seq_ir));
                }
                ModuleItem::PropertyDecl {
                    name, args, expr, ..
                } => {
                    // Register property declaration for reference in assertions
                    let prop_ir = self.elaborate_sva_prop_expr(expr, &signal_map, &signals)?;
                    self.property_decls.insert(*name, (args.clone(), prop_ir));
                }
                _ => {}
            }
        }

        // F40: initializer port ANSI (`output reg [7:0] b = 8'h2A;`) →
        // Process::Initial, setara deklarasi `reg b = 8'h2A;`.
        // Urutan WAJIB didahulukan: inisialisasi variabel SV terjadi pada
        // fase inisialisasi SEBELUM aktivitas prosedural t=0 (LRM 1800
        // §4.3.2 + §6.8). Sebelumnya proses ini di-push setelah `initial`
        // user → `output st = 0; initial st = 1;` berakhir `st=0` (init
        // menimpa assignment user di delta yang sama).
        let mut port_init_procs: Vec<Process> = Vec::with_capacity(port_inits.len());
        for (name, init_expr) in &port_inits {
            let lhs = self.elaborate_lvalue(
                &Expr::Ident {
                    name: *name,
                    line: 0,
                    col: 0,
                },
                &signal_map,
                &signals,
            )?;
            let rhs = self.elaborate_expr(init_expr, &signal_map, &signals)?;
            port_init_procs.push(Process::Initial {
                name: format_sym(b"port_init_", proc_counter),
                body: vec![IrStmt::BlockingAssign {
                    lhs,
                    rhs,
                    delay: None,
                }],
            });
            proc_counter += 1;
        }
        if !port_init_procs.is_empty() {
            port_init_procs.append(&mut processes);
            processes = port_init_procs;
        }

        // Process declaration initializers (wire a = 1; reg b = 0; etc.)
        for decl in &all_decls {
            for var in &decl.names {
                if let Some(init_expr) = &var.expr {
                    let lhs = self.elaborate_lvalue(
                        &Expr::Ident {
                            name: var.name,
                            line: 0,
                            col: 0,
                        },
                        &signal_map,
                        &signals,
                    )?;

                    // Unpacked array literal init — `rom [0:3] = '{e0, e1, e2, e3}`.
                    // Concat membangun value MSB-first `{e0, e1, e2, e3}` tapi storage
                    // unpacked punya element 0 di bit TERENDAH → fold ke Const lalu
                    // write utuh menghasilkan array TERBALIK (bug: rom[0]=e3). Sama
                    // dengan statement assign (stmt.rs:805): decompose ke per-elemen
                    // assign `rom[i] = ei;` di level IR.
                    let mut per_elem_stmts: Vec<IrStmt> = Vec::new();
                    if let (Some(sid), Expr::Concat(elems)) = (lvalue_signal_id(&lhs), init_expr) {
                        if let Some(sig) = signals.get(sid) {
                            if sig.array_depth > 1 {
                                // F39: multi-dimensi — nested concat
                                // `'{'{1,2},'{3,4}}` di-flatten row-major ke
                                // elemen flat [e0..eN] (array_dims penuh).
                                // Daftar datar `'{1,2,3,4}` (len == total_depth)
                                // juga diterima — flat index == elemen row-major.
                                let flat = flatten_array_init(elems, &sig.array_dims);
                                if let Some(flat) = flat {
                                    for (i, elem) in flat.iter().enumerate() {
                                        let ir_elem =
                                            self.elaborate_expr(elem, &signal_map, &signals)?;
                                        per_elem_stmts.push(IrStmt::BlockingAssign {
                                            lhs: IrLValue::ArrayIndex {
                                                sig_id: sid,
                                                index: Box::new(IrExpr::Const(LogicVec::from_u64(
                                                    i as u64, 32,
                                                ))),
                                                elem_width: sig.elem_width.max(1),
                                            },
                                            rhs: ir_elem,
                                            delay: None,
                                        });
                                    }
                                } else if elems.len() == sig.array_depth {
                                    // single-dim fallback (list datar)
                                    for (i, elem) in elems.iter().enumerate() {
                                        let ir_elem =
                                            self.elaborate_expr(elem, &signal_map, &signals)?;
                                        per_elem_stmts.push(IrStmt::BlockingAssign {
                                            lhs: IrLValue::ArrayIndex {
                                                sig_id: sid,
                                                index: Box::new(IrExpr::Const(LogicVec::from_u64(
                                                    i as u64, 32,
                                                ))),
                                                elem_width: sig.elem_width.max(1),
                                            },
                                            rhs: ir_elem,
                                            delay: None,
                                        });
                                    }
                                }
                            } else if elems.len() == sig.array_depth {
                                for (i, elem) in elems.iter().enumerate() {
                                    let ir_elem =
                                        self.elaborate_expr(elem, &signal_map, &signals)?;
                                    per_elem_stmts.push(IrStmt::BlockingAssign {
                                        lhs: IrLValue::ArrayIndex {
                                            sig_id: sid,
                                            index: Box::new(IrExpr::Const(LogicVec::from_u64(
                                                i as u64, 32,
                                            ))),
                                            elem_width: sig.elem_width.max(1),
                                        },
                                        rhs: ir_elem,
                                        delay: None,
                                    });
                                }
                            }
                        }
                    }
                    if !per_elem_stmts.is_empty() {
                        let proc_name = format_sym(b"decl_init_", proc_counter);
                        processes.push(Process::Initial {
                            name: proc_name,
                            body: per_elem_stmts,
                        });
                        proc_counter += 1;
                        continue;
                    }

                    let mut rhs = self.elaborate_expr(init_expr, &signal_map, &signals)?;
                    // Lebar konteks untuk initializer deklarasi (LRM §11.8.1).
                    {
                        let lhs_w = lvalue_signal_id(&lhs)
                            .and_then(|sid| signals.get(sid))
                            .map(|s| s.width)
                            .unwrap_or(0);
                        if lhs_w > 0 {
                            // JANGAN fold RHS yang mereferensikan param SIGNED
                            // (const_eval → Ident unsigned; `logic y = (N<0)`
                            // N=-2 salah jadi 0 — probe p19).
                            if sign::expr_refs_signed_param(init_expr, &self.param_is_signed) {
                                propagate_context_width(&mut rhs, lhs_w, &signals);
                            } else if let Some(c) =
                                try_fold_const_at_width(init_expr, &self.param_vals, lhs_w)
                            {
                                rhs = c;
                            } else {
                                propagate_context_width(&mut rhs, lhs_w, &signals);
                            }
                        }
                    }
                    // LRM §6.8: inisialisasi variabel pada deklarasi = nilai AWAL
                    // (bukan assignment yang memicu event). Set `init_val` dari
                    // initializer KONSTAN agar state t=0 sudah bernilai benar →
                    // tak ada transisi X→nilai yang salah memicu `@(negedge rst_n)`
                    // / `always_ff(... negedge rst_n)` di t=0 (temuan fuzz
                    // verify_bad_0586; iverilog & verilator TIDAK memicu). decl_init
                    // tetap di-push sebagai jaring aman (kini no-op utk kasus ini).
                    // Nilai konstanta di balik wrapper `Signed`/`Cast` (literal
                    // `0` di-wrap Signed oleh propagate_context_width) — bit-nya
                    // identik untuk penyimpanan init_val.
                    fn as_const(e: &IrExpr) -> Option<&LogicVec> {
                        match e {
                            IrExpr::Const(lv) => Some(lv),
                            IrExpr::Signed(inner) => as_const(inner),
                            IrExpr::Cast { expr, .. } => as_const(expr),
                            _ => None,
                        }
                    }
                    if let (IrLValue::Signal(sid, 0), Some(lv)) = (&lhs, as_const(&rhs)) {
                        if let Some(sig) = signals.get_mut(*sid) {
                            if sig.width == lv.width {
                                sig.init_val = lv.clone();
                            }
                        }
                    }
                    if decl.kind.is_net() {
                        let sensitivity = collect_sensitivity(init_expr, &signal_map)
                            .into_iter()
                            .map(SignalSensitivity::whole)
                            .collect();
                        processes.push(Process::Combinational {
                            name: format_sym(b"decl_assign_", proc_counter),
                            sensitivity,
                            body: vec![IrStmt::BlockingAssign {
                                lhs,
                                rhs,
                                delay: None,
                            }],
                        });
                        proc_counter += 1;
                    } else {
                        processes.push(Process::Initial {
                            name: format_sym(b"decl_init_", proc_counter),
                            body: vec![IrStmt::BlockingAssign {
                                lhs,
                                rhs,
                                delay: None,
                            }],
                        });
                        proc_counter += 1;
                    }
                }
            }
        }

        step_ck("after items loop", &step_t0);

        if std::env::var("DBG_STMT").is_ok() {
            stmt::stmt_dbg_dump(module.name.as_str());
        }

        Ok(IrModule {
            name: module.name,
            signals,
            inputs,
            outputs,
            inouts,
            processes,
            sub_instances,
        })
    }

    /// ELAB-01 stage 3: atur paralel elaborator (RayonElaborator untuk evaluasi
    /// per-modul dengan rayon work-stealing; None = sequential baseline).
    pub fn set_parallel_elaborator(&mut self, e: Box<dyn ParallelElaborator>) {
        self.parallel_elaborator = Some(e);
    }

    /// ELAB-01 stage 3: jalankan elaborasi per-modul lewat parallel_elaborator
    /// bila diset; fallback sequential baseline (SerialElaborator) bila belum
    /// diatur. Mengembalikan daftar nama modul yang berhasil dielaborasi.
    pub fn run_parallel(
        &mut self,
        modules: &[parallel_elab::ElaboratableModule],
    ) -> Result<Vec<parallel_elab::ElaboratedModule>, SimError> {
        match &mut self.parallel_elaborator {
            Some(e) => e.elaborate_modules(modules),
            None => SerialElaborator::new().elaborate_modules(modules),
        }
    }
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

#[cfg(test)]
mod elab_parallel_tests {
    use super::*;

    #[test]
    fn run_parallel_falls_back_to_serial_elaborator() {
        let mut elab = Elaborator::new(Default::default());
        let modules = vec![
            parallel_elab::ElaboratableModule {
                name: Symbol::intern("top"),
            },
            parallel_elab::ElaboratableModule {
                name: Symbol::intern("sub"),
            },
        ];
        let r = elab.run_parallel(&modules).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].name, Symbol::intern("top"));
        assert_eq!(r[1].name, Symbol::intern("sub"));
    }

    #[test]
    fn run_parallel_uses_rayon_elaborator_when_set() {
        let mut elab = Elaborator::new(Default::default());
        elab.set_parallel_elaborator(Box::new(RayonElaborator::new()));
        let modules = vec![parallel_elab::ElaboratableModule {
            name: Symbol::intern("top"),
        }];
        let r = elab.run_parallel(&modules).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].name, Symbol::intern("top"));
    }
}

// ─── ELAB-04: type-2 incremental elaboration cache ───
// `module_cache` (signature → IrModule), `cache_hits`/`cache_misses` stats, and
// `set_cache()`/`take_cache()` round-trip. Verifies the incremental-elab cache
// infrastructure can store, retrieve, and hand off cached elaborated modules
// without re-running the full AST→IR pass.
#[cfg(test)]
mod elab_incremental_cache_tests {
    use super::*;
    use mivon_ir::Process;

    fn dummy_ir_module(name: &str) -> IrModule {
        IrModule {
            name: Symbol::intern(name),
            signals: vec![],
            inputs: vec![],
            outputs: vec![],
            inouts: vec![],
            processes: vec![],
            sub_instances: vec![],
        }
    }

    #[test]
    fn incremental_cache_insert_and_lookup() {
        let mut elab = Elaborator::new(Design::default());
        assert_eq!(elab.module_cache.len(), 0);
        assert_eq!(elab.cache_hits, 0);
        assert_eq!(elab.cache_misses, 0);

        let sig = 0x1234_5678u64;
        elab.module_cache.insert(sig, dummy_ir_module("top"));
        assert_eq!(elab.module_cache.len(), 1);
        assert!(elab.module_cache.contains_key(&sig));
        assert_eq!(elab.module_cache.get(&sig).unwrap().name.as_str(), "top");
    }

    #[test]
    fn incremental_cache_set_take_roundtrip() {
        let mut elab = Elaborator::new(Design::default());
        let mut map = std::collections::HashMap::new();
        map.insert(1u64, dummy_ir_module("a"));
        map.insert(2u64, dummy_ir_module("b"));

        elab.set_cache(map); // consumed
        assert_eq!(elab.module_cache.len(), 2);

        let taken = elab.take_cache();
        assert_eq!(taken.len(), 2);
        assert!(taken.contains_key(&1));
        assert!(taken.contains_key(&2));
        assert_eq!(elab.module_cache.len(), 0); // taken → empty
    }

    #[test]
    fn incremental_cache_default_empty() {
        let mut elab = Elaborator::new(Design::default());
        assert!(elab.module_cache.is_empty());
        assert_eq!(elab.cache_hits, 0);
        assert_eq!(elab.cache_misses, 0);
        // take_cache on fresh elaborator returns empty
        assert!(elab.take_cache().is_empty());
    }

    #[test]
    fn incremental_process_default() {
        // IrModule carries `processes: Vec<Process>`; confirm Process type is
        // constructible/empty-friendly for cache payloads.
        let _p: Vec<Process> = vec![];
        let m = IrModule {
            name: Symbol::intern("m"),
            signals: vec![],
            inputs: vec![],
            outputs: vec![],
            inouts: vec![],
            processes: _p,
            sub_instances: vec![],
        };
        assert_eq!(m.processes.len(), 0);
        assert_eq!(m.name.as_str(), "m");
    }
}

// ─── ELAB-02 Stage 3: On-demand per-module elaboration ───
// Verifikasi `elaborate_module_by_name` dapat elaborate satu module menurut
// nama tanpa menjalankan seluruh pipeline elaborate(), berguna untuk LSP &
// partial simulation.
#[cfg(test)]
mod elab_on_demand_tests {
    use super::*;
    use mivon_ast::types::{Design, Module};

    fn mk_module(name: &str) -> Module {
        Module {
            name: Symbol::intern(name),
            line: 0,
            col: 0,
            ports: vec![],
            params: vec![],
            decls: vec![],
            items: vec![],
            timescale: None,
        }
    }

    #[test]
    fn elaborate_module_by_name_found() {
        let design = Design {
            modules: vec![mk_module("top"), mk_module("sub")],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        let ir = elab.elaborate_module_by_name("top").unwrap();
        assert_eq!(ir.name.as_str(), "top");
    }

    #[test]
    fn elaborate_module_by_name_not_found() {
        let design = Design {
            modules: vec![mk_module("top")],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        let err = elab.elaborate_module_by_name("nope").unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("nope"),
            "pesan error harus menyebut nama module: {msg}"
        );
    }

    #[test]
    fn elaborate_signal_by_name_not_found() {
        let design = Design {
            modules: vec![mk_module("top")],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        // module "top" tanpa decls → tidak ada sinyal
        let err = elab.elaborate_signal_by_name("top", "sig_a").unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("sig_a"),
            "harus error sinyal tidak ditemukan: {msg}"
        );
    }

    #[test]
    fn elaborate_signal_by_name_module_not_found() {
        let design = Design {
            modules: vec![mk_module("top")],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        let err = elab.elaborate_signal_by_name("nope", "sig_a").unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("nope"),
            "harus error module tidak ditemukan: {msg}"
        );
    }

    #[test]
    fn elaborate_signal_by_name_success() {
        use mivon_ast::types::{DataType, Decl, DeclKind, DeclVar, Range};
        use mivon_ir::SignalKind;
        let design = Design {
            modules: vec![Module {
                name: Symbol::intern("top"),
                line: 0,
                col: 0,
                ports: vec![],
                params: vec![],
                decls: vec![Decl {
                    dtype: DataType::Logic,
                    kind: DeclKind::Logic,
                    names: vec![DeclVar {
                        name: Symbol::intern("sig_a"),
                        range: Some(Range { msb: 7, lsb: 0 }),
                        expr_range: None,
                        array_range: None,
                        array_size_expr: None,
                        extra_unpacked_dims: vec![],
                        extra_packed_dims: vec![],
                        is_dynamic: false,
                        is_queue: false,
                        is_associative: false,
                        assoc_key_type: None,
                        is_rand: false,
                        is_const: false,
                        is_static: false,
                        expr: None,
                        line: 1,
                        col: 1,
                    }],
                }],
                items: vec![],
                timescale: None,
            }],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        let sig = elab.elaborate_signal_by_name("top", "sig_a").unwrap();
        assert_eq!(sig.name.as_str(), "sig_a");
        assert_eq!(sig.width, 8);
        assert!(matches!(sig.kind, SignalKind::Reg));
    }

    #[test]
    fn elaborate_module_by_name_nonblocking_found() {
        let design = Design {
            modules: vec![mk_module("top"), mk_module("sub")],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        let handle = elab
            .elaborate_module_by_name_nonblocking("top")
            .expect("non-blocking elaborate harus sukses");
        let ir = handle.join().expect("thread harus tidak panic");
        assert!(ir.is_ok(), "hasil elaborate harus Ok, dapat {:?}", ir.err());
        assert_eq!(ir.unwrap().name.as_str(), "top");
    }

    #[test]
    fn elaborate_module_by_name_nonblocking_not_found() {
        let design = Design {
            modules: vec![mk_module("top")],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        let err = elab
            .elaborate_module_by_name_nonblocking("nope")
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("nope"),
            "pesan error harus menyebut nama module: {msg}"
        );
    }
}

// ─── ELAB-03 Stage 2: Async elaboration via tokio ───
// Hanya aktif bila fitur `async-elab` diaktifkan.
#[cfg(test)]
#[cfg(feature = "async-elab")]
mod elab_async_tests {
    use super::*;
    use mivon_ast::types::{Design, Module};

    fn mk_module(name: &str) -> Module {
        Module {
            name: Symbol::intern(name),
            line: 0,
            col: 0,
            ports: vec![],
            params: vec![],
            decls: vec![],
            items: vec![],
            timescale: None,
        }
    }

    #[tokio::test]
    async fn elaborate_module_by_name_async_found() {
        let design = Design {
            modules: vec![mk_module("top"), mk_module("sub")],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        let result = elab
            .elaborate_module_by_name_async("top")
            .await
            .expect("async elaborate harus sukses");
        assert!(
            result.is_ok(),
            "hasil elaborate harus Ok, dapat {:?}",
            result.err()
        );
        assert_eq!(result.unwrap().name.as_str(), "top");
    }

    #[tokio::test]
    async fn elaborate_module_by_name_async_not_found() {
        let design = Design {
            modules: vec![mk_module("top")],
            ..Design::default()
        };
        let mut elab = Elaborator::new(design);
        let err = elab
            .elaborate_module_by_name_async("nope")
            .await
            .unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("nope"),
            "pesan error harus menyebut nama module: {msg}"
        );
    }
}

/// Helper untuk mendapatkan lokasi (line, col) dari ekspresi untuk diagnostic.
/// Coba dapatkan lokasi dari Ident atau FuncCall; jika tidak ada, gunakan (0, 0).
#[allow(clippy::only_used_in_recursion)]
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
