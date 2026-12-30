use super::*;

// Inti Elaborator: konstruktor, helper reachability, elaborate_module, dan on-demand/parallel API.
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
            opt_stats: crate::util::OptStats::default(),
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
        elab_orchestrate::elaborate_body(self, top_module, mode)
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
    pub(crate) fn elaborate_module(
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
        let ir =
            elab_params::elaborate_module_with_params(self, module, known_modules, &param_vals)?;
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
