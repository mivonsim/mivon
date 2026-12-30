use super::*;

// Elaborasi module dengan parameter dan type parameter override (ELAB-13/14).

pub(crate) fn elaborate_module_with_params(
    elab: &mut Elaborator,
    module: &Module,
    known_modules: &[Symbol],
    param_vals: &HashMap<Symbol, i64>,
) -> Result<IrModule, SimError> {
    elaborate_module_with_params_and_type(elab, module, known_modules, param_vals, &HashMap::new())
}

pub(crate) fn elaborate_module_with_params_and_type(
    elab: &mut Elaborator,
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
    elab.current_module = Some(module.name);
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
    if !elab.instance_param_widths.is_empty() {
        let mut ovr: HashMap<Symbol, (usize, bool)> = HashMap::new();
        for (k, w) in &elab.instance_param_widths {
            let s = elab.instance_param_signed.get(k).copied().unwrap_or(false);
            ovr.insert(*k, (*w, s));
        }
        mivon_ast::const_eval::set_instance_override_widths(ovr);
    }
    // Isi scope lebih awal: ekspansi generate (di bawah) memakai
    // const-fold SEBELUM `module_param_widths` dipanggil di akhir.
    mivon_ast::const_eval::set_param_widths(elab.module_param_meta(module, param_vals));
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
        check_instance_names_recursive(elab, &module.items, &mut seen, module.name.as_str())?;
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
    // sinyal module dari `elab.param_vals`) — lihat params.rs.
    for param in &elab.design.unit_params {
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
    for (package, import_item) in &elab.design.unit_imports {
        if let Some(pkg_items) = elab.package_symbols.get(package) {
            let items: Box<dyn Iterator<Item = &PackageItem> + '_> = if import_item.as_str() == "*"
            {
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
            elab.package_symbols
                .contains_key(&Symbol::intern("cheriot_reg_pkg")),
            elab.pkg_plain_params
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
                if let Some(pkg_items) = elab.package_symbols.get(package) {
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
                                    if !elab.typedef_map.contains_key(&td.name) {
                                        let width = elab.resolve_typedef_width_dims(
                                            &td.dtype,
                                            td.range.as_ref(),
                                            &td.extra_packed_dims,
                                            &effective_params,
                                        );
                                        elab.typedef_map.insert(td.name, width);
                                        elab.typedef_dims.insert(
                                            td.name,
                                            (td.range.clone(), td.extra_packed_dims.clone()),
                                        );
                                        // Direct field insert (td dipinjam dari
                                        // elab.package_symbols → tak boleh method &mut elab).
                                        if td.is_queue {
                                            elab.typedef_queue.insert(td.name);
                                        }
                                        if td.is_dynamic {
                                            elab.typedef_dynamic.insert(td.name);
                                        }
                                    }
                                    if matches!(
                                        &td.dtype,
                                        DataType::StructType { .. } | DataType::UnionType { .. }
                                    ) {
                                        struct_imports.push((td.name, td.dtype.clone()));
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    for (name, dtype) in struct_imports {
                        elab.store_typedef_fields(name, &dtype);
                    }
                }
            }
            ModuleItem::Typedef(td) => {
                let width = elab.resolve_typedef_width_dims(
                    &td.dtype,
                    td.range.as_ref(),
                    &td.extra_packed_dims,
                    &effective_params,
                );
                elab.typedef_map.insert(td.name, width);
                elab.typedef_dims
                    .insert(td.name, (td.range.clone(), td.extra_packed_dims.clone()));
                elab.register_typedef_kind(td);
                if matches!(
                    &td.dtype,
                    DataType::StructType { .. } | DataType::UnionType { .. }
                ) {
                    elab.store_typedef_fields(td.name, &td.dtype);
                }
            }
            // LANG-08: nettype — daftarkan nama sebagai tipe (lebar = base
            // type × range) agar `mynet x;` ter-resolve (UserDefined →
            // typedef_map).
            ModuleItem::Nettype(nt) => {
                let width = elab.resolve_typedef_width_dims(
                    &nt.base,
                    nt.range.as_ref(),
                    &[],
                    &effective_params,
                );
                elab.typedef_map.insert(nt.name, width);
                elab.typedef_dims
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
    elab.param_widths = elab.module_param_widths(module, &effective_params);
    elab.param_bits_widths = elab.module_param_bits_widths(module, &effective_params);
    // Signedness param module saat ini (IEEE §6.11): dipakai resolve
    // `Expr::Ident(parameter)` agar `localparam int X = -2` di-emit
    // sebagai IrExpr::Signed (bukan Const unsigned 64) — `X < 0` benar.
    // Juga dipakai kondisi generate-if (util/generate.rs).
    elab.param_is_signed = elab.module_param_signed_set(module);
    // ELAB-13 (13): lebar ekspresi override menimpa lebar deklarasi
    // (LRM 6.20.2) — `~P`/`$bits(P)` memakai lebar tipe override.
    for (k, w) in &elab.instance_param_widths {
        elab.param_widths.insert(*k, *w);
    }
    // ELAB-13: normalisasi nilai param UNSIGNED ke lebar deklarasinya
    // (setelah param_widths + signedness tersedia). Jalur const-fold
    // memakai nilai mentah, jadi `parameter [7:0] D = -1` harus menjadi
    // 255 (LRM 8'hFF), bukan -1/2^64-1.
    elab.normalize_param_vals(&mut effective_params);
    elab.set_runtime_param_vals(&module_scope_signals, &effective_params);
    // Context package GLOBAL (qualified `pkg::name` + enum member) sudah
    // dijamin ada di effective_params: param_vals selalu berasal dari
    // resolve_param_values → collect_package_param_ctx yang meng-clone
    // pkg_param_ctx (yang meng-flatten konstanta package). Merge loop
    // 63k-entry per module adalah no-op (semua key sudah ada) dan dihapus
    // (bottleneck di desain besar).
    // Pre-pass: process $unit typedefs (top-level typedefs outside any module)
    let unit_typedefs = elab.design.unit_typedefs.clone();
    for td in &unit_typedefs {
        let width = elab.resolve_typedef_width_dims(
            &td.dtype,
            td.range.as_ref(),
            &td.extra_packed_dims,
            &effective_params,
        );
        elab.typedef_map.insert(td.name, width);
        elab.typedef_dims
            .insert(td.name, (td.range.clone(), td.extra_packed_dims.clone()));
        elab.register_typedef_kind(td);
        if matches!(
            &td.dtype,
            DataType::StructType { .. } | DataType::UnionType { .. }
        ) {
            elab.store_typedef_fields(td.name, &td.dtype);
        }
    }
    // LANG-41: `nettype` di compilation-unit scope — daftarkan sebagai
    // tipe (lebar = base type × range) agar `mynet x;` di module mana pun
    // ter-resolve, sama seperti nettype di dalam module.
    let unit_items = elab.design.unit_items.clone();
    for item in &unit_items {
        if let ModuleItem::Nettype(nt) = item {
            let width = elab.resolve_typedef_width_dims(
                &nt.base,
                nt.range.as_ref(),
                &[],
                &effective_params,
            );
            elab.typedef_map.insert(nt.name, width);
            elab.typedef_dims
                .insert(nt.name, (nt.range.clone(), vec![]));
        }
    }
    // Pre-pass: process $unit imports for typedefs.
    // `typedef_map` adalah cache GLOBAL (keyed by nama typedef) — typedef
    // package tidak bergantung pada param module, jadi cukup di-resolve
    // SEKALI. Guard cache mencegah resolve-ulang ribuan typedef untuk tiap
    // module (sebelumnya O(modules × typedef_package) di project besar).
    for (package, import_item) in &elab.design.unit_imports {
        if let Some(pkg_items) = elab.package_symbols.get(package) {
            let items: Box<dyn Iterator<Item = &PackageItem> + '_> = if import_item.as_str() == "*"
            {
                Box::new(pkg_items.values())
            } else {
                match pkg_items.get(import_item) {
                    Some(i) => Box::new(std::iter::once(i)),
                    None => Box::new(std::iter::empty()),
                }
            };
            for pkg_item in items {
                if let PackageItem::Typedef(td) = pkg_item {
                    if !elab.typedef_map.contains_key(&td.name) {
                        let width = elab.resolve_typedef_width_dims(
                            &td.dtype,
                            td.range.as_ref(),
                            &td.extra_packed_dims,
                            &effective_params,
                        );
                        elab.typedef_map.insert(td.name, width);
                        elab.typedef_dims
                            .insert(td.name, (td.range.clone(), td.extra_packed_dims.clone()));
                        if td.is_queue {
                            elab.typedef_queue.insert(td.name);
                        }
                        if td.is_dynamic {
                            elab.typedef_dynamic.insert(td.name);
                        }
                    }
                }
            }
        }
    }
    // Pre-pass: store struct/union fields for $unit import typedefs
    let unit_imports = elab.design.unit_imports.clone();
    let typedef_imports: Vec<(Symbol, DataType)> = unit_imports
        .iter()
        .filter_map(|(package, import_item)| {
            elab.package_symbols.get(package).and_then(|pkg_items| {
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
        elab.store_typedef_fields(*name, dtype);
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
                elab.package_symbols.get(package).and_then(|pkg_items| {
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
        let fields = elab.compute_struct_fields(dtype);
        if !fields.is_empty() {
            elab.typedef_field_map.entry(*name).or_insert(fields);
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
    let typedef_width_regs: Vec<(Symbol, i64)> = elab
        .typedef_map
        .iter()
        .map(|(name, &w)| (*name, w as i64))
        .collect();
    for (name, w) in &typedef_width_regs {
        effective_params.entry(*name).or_insert(*w);
    }
    // Qualified `pkg::typedef` juga didaftarkan (mis. `kmac_pkg::app_ses_config_t`
    // di otbn_kmac_if) — const_eval ScopedIdent mencoba qualified key dulu.
    // Kumpulkan nama dulu (borrow &elab selesai) lalu insert ke effective_params.
    let mut qual_typedef_regs: Vec<(Symbol, i64)> = Vec::new();
    for (pkg, items) in &elab.package_symbols {
        for (name, item) in items {
            if let PackageItem::Typedef(td) = item {
                let width = elab.typedef_map.get(&td.name).copied().unwrap_or(1) as i64;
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
                    Some(elab.compute_struct_fields(param.type_default.as_ref().unwrap()))
                }
                Some(DataType::UserDefined(t)) => elab.lookup_struct_fields(t.as_str()),
                _ => None,
            };
            if let Some(fields) = sf {
                if !fields.is_empty() {
                    elab.typedef_field_map.insert(param.name, fields.clone());
                    elab.cur_type_param_struct_fields.insert(param.name, fields);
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
    elab.cur_type_param_widths = type_param_widths.clone();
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
            elab.port_width_aware(port, ep, sm, sg).or_else(|e| {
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
                    if elab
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
                elab.elab_warn_at(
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
            elab.design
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
        elab.check_packed_width(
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
            let fields_opt = elab
                .lookup_struct_fields(tn.as_str())
                .or_else(|| elab.cur_type_param_struct_fields.get(tn).cloned());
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
            let (tn_q, tn_d) = elab.typedef_kind(*tn);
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
    elab.package_symbols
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
            elab.package_symbols.insert(pseudo, mod_typedefs);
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
                && ident_refs_pkg_struct(expr, &elab.pkg_struct_ref_index);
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
                if let Some(fields) = pkg_struct_fields_for_ref(expr, &elab.pkg_struct_ref_index) {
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
                &elab.pkg_const_arrays,
                &elab.package_symbols,
                &struct_vals,
                &elab.pkg_array_structs,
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
                &elab.pkg_const_arrays,
                &elab.package_symbols,
                &struct_vals,
                &elab.pkg_array_structs,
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
                &elab.pkg_const_arrays,
                &elab.package_symbols,
                &struct_vals,
                &elab.pkg_array_structs,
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
            if let Some(val) = crate::util::width::eval_width_aware_param(
                expr,
                &signal_map,
                &signals,
                &effective_params,
                &elab.package_symbols,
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
            let diag = match elab.elab_diag_at(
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
            elab.diag_sink.push(diag);
        } else {
            elab.elab_warn_at(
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
    elab.set_runtime_param_vals(&module_scope_signals, &effective_params);
    elab.param_widths = elab.module_param_widths(module, &effective_params);
    elab.param_bits_widths = elab.module_param_bits_widths(module, &effective_params);

    let expanded_items: Vec<ModuleItem> = {
        let mut items = Vec::new();
        for item in &module.items {
            match item {
                ModuleItem::Generate(gen) => {
                    let expanded = match expand_generate_block(
                        gen,
                        &effective_params,
                        &elab.param_is_signed,
                        &elab.diag_sink,
                        &elab.source_lines,
                        &elab.source_file,
                        "",
                        &elab.pkg_const_arrays,
                        &elab.package_symbols,
                        &elab.pkg_struct_ref_index,
                        &elab.pkg_array_structs,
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
                            elab.elab_warn_at(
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
                                    if let Ok(val) = const_eval_with_params(expr, &effective_params)
                                    {
                                        effective_params.insert(p.name, val);
                                    } else if let Some(val) =
                                        mivon_ast::const_eval_ext::eval_param_default_full(
                                            expr,
                                            &effective_params,
                                            &elab.pkg_const_arrays,
                                            &elab.package_symbols,
                                            &elab.pkg_struct_ref_index,
                                            &elab.pkg_array_structs,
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
    elab.set_runtime_param_vals(&module_scope_signals, &effective_params);
    elab.param_widths = elab.module_param_widths(module, &effective_params);
    elab.param_bits_widths = elab.module_param_bits_widths(module, &effective_params);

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
                    && ident_refs_pkg_struct(expr, &elab.pkg_struct_ref_index);
                let is_struct_like = is_struct_lit || is_struct_ref;
                let already_done = if is_struct_like {
                    struct_lit_done_expanded.contains(pname)
                        || struct_vals_expanded.contains_key(pname)
                } else {
                    effective_params.contains_key(pname) || struct_vals_expanded.contains_key(pname)
                };
                if already_done || array_done_expanded.contains(pname) {
                    continue;
                }
                if is_struct_ref {
                    if let Some(fields) =
                        pkg_struct_fields_for_ref(expr, &elab.pkg_struct_ref_index)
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
                    &elab.pkg_const_arrays,
                    &elab.package_symbols,
                    &struct_vals_expanded,
                    &elab.pkg_array_structs,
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
                    &elab.pkg_const_arrays,
                    &elab.package_symbols,
                    &struct_vals_expanded,
                    &elab.pkg_array_structs,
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
                    &elab.pkg_const_arrays,
                    &elab.package_symbols,
                    &struct_vals_expanded,
                    &elab.pkg_array_structs,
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
                if let Some(val) = crate::util::width::eval_width_aware_param(
                    expr,
                    &signal_map,
                    &signals,
                    &effective_params,
                    &elab.package_symbols,
                ) {
                    effective_params.insert(*pname, val);
                    if is_struct_lit {
                        struct_lit_done_expanded.insert(*pname);
                    }
                    changed = true;
                    continue;
                }
                elab.elab_warn_at(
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
    elab.set_runtime_param_vals(&module_scope_signals, &effective_params);
    elab.param_widths = elab.module_param_widths(module, &effective_params);
    elab.param_bits_widths = elab.module_param_bits_widths(module, &effective_params);

    // LANG-40: kumpulkan `let` declaration module ini (items + hasil
    // ekspansi generate) — di-resolve elaborate_expr sebagai alias
    // ekspresi (IEEE 1800-2017 §11.12.2). Scope per-module: setiap module
    // menimpa map.
    let mut let_decls: HashMap<Symbol, LetDecl> = HashMap::new();
    // LANG-41: `let` di compilation-unit scope terlihat di setiap module
    // (IEEE 1800-2017 §11.12.2); deklarasi module menimpa nama yang sama.
    for item in &elab.design.unit_items {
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
    elab.let_decls = let_decls;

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
        elab.verify_enum_members(
            &verify_typedefs,
            &format!("module '{}'", module.name.as_str()),
            &effective_params,
            None,
        );
    }
    elab.set_runtime_param_vals(&module_scope_signals, &effective_params);
    elab.param_widths = elab.module_param_widths(module, &effective_params);
    elab.param_bits_widths = elab.module_param_bits_widths(module, &effective_params);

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
            elab.design.classes.push(cd.clone());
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
            DataType::UserDefined(cn) if cn.as_str() == "process" => Some("__process".to_string()),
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
                DataType::UserDefined(n) => elab.typedef_kind(*n),
                _ => (false, false),
            };
            let eff_queue = var.is_queue || td_q;
            let eff_dynamic = var.is_dynamic || td_d;
            if eff_dynamic || eff_queue {
                let dtype_width = elab.resolve_dtype_width(&decl.dtype, &type_param_widths)?;
                let elem_width = dtype_width
                    .max(
                        elab.var_resolved_width_aware(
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
            let dtype_width = elab.resolve_dtype_width(&decl.dtype, &type_param_widths)?;
            let elem_width = dtype_width
                .max(
                    elab.var_resolved_width_aware(var, &effective_params, &signal_map, &signals)
                        .unwrap_or(1)
                        .max(1),
                )
                .max(decl.kind.default_width());
            elab.check_packed_width(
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
                    if let Some((range, extras)) = elab.typedef_dims.get(tn) {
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
                                if let Ok(or) = resolve_expr_range(extra_er, &effective_params) {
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
                    if let Some((range, extras)) = elab.typedef_dims.get(tn) {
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
                                    sig.struct_fields.push(elab.struct_field_from_member(m, 0));
                                }
                            }
                            _ => {
                                let mut offset = 0usize;
                                let members_rev: Vec<_> = members.iter().rev().collect();
                                for m in &members_rev {
                                    let f = elab.struct_field_from_member(m, offset);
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
                        if let Some(fields) = elab.lookup_struct_fields(name.as_str()) {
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
                            elab.param_vals.insert(Symbol::intern(&key), v);
                        } else {
                            let key = format!("{}[{}]", p.name.as_str(), fi);
                            effective_params.insert(Symbol::intern(&key), v);
                            elab.param_vals.insert(Symbol::intern(&key), v);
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
                                    let key =
                                        format!("{}[{}].{}", p.name.as_str(), fi, fname.as_str());
                                    effective_params.insert(Symbol::intern(&key), fv);
                                    elab.param_vals.insert(Symbol::intern(&key), fv);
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
                    crate::util::loop_unroll::collect_loop_var_names(&a.stmts, &mut loop_vars)
                }
                ModuleItem::Initial(i) | ModuleItem::Final(i) => {
                    crate::util::loop_unroll::collect_loop_var_names(&i.stmts, &mut loop_vars)
                }
                ModuleItem::Func(f) => {
                    crate::util::loop_unroll::collect_loop_var_names(&f.stmts, &mut loop_vars)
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
        let pre_target = elab
            .module_idx
            .get(&pre_inst.module_name)
            .and_then(|&i| elab.design.modules.get(i));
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
                elab.implicit_declare_port_idents(e, &mut signal_map, &mut signals, &mut next_id);
            }
        }
    }

    // LRM §10.5: variabel hanya boleh satu continuous driver — set id
    // variabel yang sudah didorong `assign` di module ini.
    let mut cont_driven_vars: std::collections::HashSet<usize> = std::collections::HashSet::new();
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
                    match elab.elaborate_always(&always, &signal_map, &signals) {
                        Ok(process) => processes.push(process),
                        Err(e) => {
                            let mut diag = e.to_diagnostic();
                            if !elab.is_current_module_reachable()
                                || elab.is_fragment_module()
                                || elab.is_current_module_only_override_used()
                            {
                                diag.level = DiagLevel::Warning;
                            }
                            elab.diag_sink.push(diag);
                        }
                    }
                } else {
                    // Tanpa clock event — evaluasi sebagai proses initial
                    // sekali (bentuk langka; fallback aman).
                    let name = format_sym(b"initial_prop_", proc_counter);
                    proc_counter += 1;
                    *elab.current_proc_name.borrow_mut() = Some(name);
                    let body_res = elab.elaborate_stmt_block(
                        std::slice::from_ref(stmt.as_ref()),
                        &signal_map,
                        known_modules,
                        &signals,
                    );
                    *elab.current_proc_name.borrow_mut() = None;
                    match body_res {
                        Ok(body) => processes.push(Process::Initial { name, body }),
                        Err(e) => {
                            let mut diag = e.to_diagnostic();
                            if !elab.is_current_module_reachable()
                                || elab.is_fragment_module()
                                || elab.is_current_module_only_override_used()
                            {
                                diag.level = DiagLevel::Warning;
                            }
                            elab.diag_sink.push(diag);
                        }
                    }
                }
            }
            ModuleItem::Always(always) => {
                match elab.elaborate_always(always, &signal_map, &signals) {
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
                        if !elab.is_current_module_reachable()
                            || elab.is_fragment_module()
                            || elab.is_current_module_only_override_used()
                        {
                            diag.level = DiagLevel::Warning;
                        }
                        elab.diag_sink.push(diag);
                    }
                }
                item_ck(item_kind, &item_t0);
            }
            ModuleItem::Initial(initial) => {
                // SIM-29: set nama proses SEBELUM elaborate agar stmt_lines
                // tercatat dengan key yang SAMA dengan record_line_hit.
                let name = format_sym(b"initial_", proc_counter);
                proc_counter += 1;
                *elab.current_proc_name.borrow_mut() = Some(name);
                let body_res =
                    elab.elaborate_stmt_block(&initial.stmts, &signal_map, known_modules, &signals);
                *elab.current_proc_name.borrow_mut() = None;
                match body_res {
                    Ok(body) => {
                        processes.push(Process::Initial { name, body });
                    }
                    Err(e) => {
                        // Error GLOBAL (lihat komentar di Always).
                        let mut diag = e.to_diagnostic();
                        if !elab.is_current_module_reachable()
                            || elab.is_fragment_module()
                            || elab.is_current_module_only_override_used()
                        {
                            diag.level = DiagLevel::Warning;
                        }
                        elab.diag_sink.push(diag);
                    }
                }
                item_ck(item_kind, &item_t0);
            }
            ModuleItem::Final(final_block) => {
                // SIM-29: set nama proses SEBELUM elaborate.
                let name = format_sym(b"final_", proc_counter);
                proc_counter += 1;
                *elab.current_proc_name.borrow_mut() = Some(name);
                let body_res = elab.elaborate_stmt_block(
                    &final_block.stmts,
                    &signal_map,
                    known_modules,
                    &signals,
                );
                *elab.current_proc_name.borrow_mut() = None;
                match body_res {
                    Ok(body) => {
                        processes.push(Process::Final { name, body });
                    }
                    Err(e) => {
                        // Error GLOBAL (lihat komentar di Always).
                        let mut diag = e.to_diagnostic();
                        if !elab.is_current_module_reachable()
                            || elab.is_fragment_module()
                            || elab.is_current_module_only_override_used()
                        {
                            diag.level = DiagLevel::Warning;
                        }
                        elab.diag_sink.push(diag);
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
                    &elab.param_vals,
                    &elab.pkg_param_ctx,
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
                        match crate::util::width::compute_expr_width(
                            &assign.rhs,
                            &signal_map,
                            &signals,
                            &elab.param_vals,
                            &elab.package_symbols,
                        ) {
                            Ok(w) => w.max(1),
                            Err(e) => {
                                elab.elab_warn_at(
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
                    elab.elab_warn_at(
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
                let lhs_result = elab.elaborate_lvalue(&assign.lhs, &signal_map, &signals);
                let rhs_result = elab.elaborate_expr(&assign.rhs, &signal_map, &signals);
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
                            if sign::expr_refs_signed_param(&assign.rhs, &elab.param_is_signed) {
                                propagate_context_width(&mut rhs, lhs_w, &signals);
                            } else if let Some(c) =
                                try_fold_const_at_width(&assign.rhs, &elab.param_vals, lhs_w)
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
                                    let (l, c) = crate::util::generate::expr_location(&assign.lhs);
                                    let sig_name = signals
                                        .get(id)
                                        .map(|s| s.name.to_string())
                                        .unwrap_or_default();
                                    let e = elab.elab_diag_at(
                                            DiagCode::MultipleContinuousDriver,
                                            format!(
                                                "variabel '{sig_name}' didorong lebih dari satu continuous assign (LRM §10.5)"
                                            ),
                                            l,
                                            c,
                                        );
                                    elab.diag_sink.push(e.to_diagnostic());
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
                        if elab.is_fragment_module() || elab.is_current_module_only_override_used()
                        {
                            diag.level = DiagLevel::Warning;
                        }
                        elab.diag_sink.push(diag);
                    }
                }
                item_ck(item_kind, &item_t0);
            }
            ModuleItem::Typedef(td) => {
                // Already collected in pre-pass; register for UserDefined resolution
                let width = elab.typedef_map.get(&td.name).copied().unwrap_or_else(|| {
                    elab.resolve_typedef_width_dims(
                        &td.dtype,
                        td.range.as_ref(),
                        &td.extra_packed_dims,
                        &elab.param_vals,
                    )
                });
                elab.typedef_map.insert(td.name, width);
                elab.typedef_dims
                    .insert(td.name, (td.range.clone(), td.extra_packed_dims.clone()));
                elab.register_typedef_kind(td);
                // Store struct/union field info for member access
                match &td.dtype {
                    DataType::StructType { members } | DataType::UnionType { members } => {
                        let mut fields = Vec::new();
                        match &td.dtype {
                            DataType::UnionType { members } => {
                                for m in members {
                                    fields.push(elab.struct_field_from_member(m, 0));
                                }
                            }
                            _ => {
                                let mut offset = 0usize;
                                let members_rev: Vec<_> = members.iter().rev().collect();
                                for m in &members_rev {
                                    let f = elab.struct_field_from_member(m, offset);
                                    // Sama seperti di atas: pakai lebar field
                                    // hasil resolve tipe, bukan range mentah.
                                    offset += f.width.max(1);
                                    fields.push(f);
                                }
                                fields.reverse();
                            }
                        }
                        elab.typedef_field_map.insert(td.name, fields);
                    }
                    _ => {}
                }
            }
            ModuleItem::Instance(inst) => {
                // Check if this is a UDP instance
                let udp_match = elab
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
                        let sid = elab.instance_port_expr_to_signal(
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
                        return Err(elab.elab_diag_at(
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
                        name: Symbol::intern(&format!("udp_{}_{}", udp.name, inst.instance_name)),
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
                } else if let Some(cd) = elab.checker_decls.get(&inst.module_name).cloned() {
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
                            let sid = elab.instance_port_expr_to_signal(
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
                                elab.let_decls.entry(ld.name)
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
                            match elab.elaborate_always(&always, &bind_map, &signals) {
                                Ok(process) => processes.push(process),
                                Err(e) => {
                                    let mut diag = e.to_diagnostic();
                                    if !elab.is_current_module_reachable()
                                        || elab.is_fragment_module()
                                    {
                                        diag.level = DiagLevel::Warning;
                                    }
                                    elab.diag_sink.push(diag);
                                }
                            }
                        }
                    }
                    // Bersihkan scope let checker yang baru di-register.
                    for n in inserted_lets {
                        elab.let_decls.remove(&n);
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
                    let target_module: Option<&Module> = elab
                        .module_idx
                        .get(&inst.module_name)
                        .and_then(|&i| elab.design.modules.get(i))
                        .or_else(|| {
                            elab.design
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
                            elab.design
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
                                            elab.implicit_declare_port_idents(
                                                expr,
                                                &mut signal_map,
                                                &mut signals,
                                                &mut next_id,
                                            );
                                        }
                                        let sig_id = elab.instance_port_expr_to_signal(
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
                            PortConnection::Named { port, .. } if *port == Symbol::intern("*") => {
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
                                                    PortDirection::Output | PortDirection::Inout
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
                                            elab.implicit_declare_port_idents(
                                                &ident,
                                                &mut signal_map,
                                                &mut signals,
                                                &mut next_id,
                                            );
                                        }
                                        let sig_id = elab.instance_port_expr_to_signal(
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
                                    elab.implicit_declare_port_idents(
                                        expr,
                                        &mut signal_map,
                                        &mut signals,
                                        &mut next_id,
                                    );
                                }
                                let sig_id = elab.instance_port_expr_to_signal(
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
                    // ELAB-13 (13): lebar elab-determined ekspresi
                    // override — `param_map` hanya nilai i64, lebar tipe
                    // override (LRM 6.20.2) harus dibawa terpisah ke
                    // elaborasi child (flatten).
                    let mut param_width_map: HashMap<Symbol, (usize, bool)> = HashMap::new();
                    // ELAB-13 (17): override berbentuk identifier
                    // (#(.P(Q))) mengambil lebar/signedness Q dari
                    // parameter modul INDUK, bukan lebar default child.
                    let parent_scope = crate::util::param_util::OverrideScope {
                        widths: &elab.param_widths,
                        signed: &elab.param_is_signed,
                        packages: &elab.design.packages,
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
                                    elab.typedef_map.contains_key(&tn_sym)
                                        || elab.package_symbols.values().any(|items| {
                                            matches!(
                                                items.get(&tn_sym),
                                                Some(PackageItem::Typedef(_))
                                            )
                                        })
                                        || elab.cur_type_param_widths.contains_key(&tn_sym)
                                        || elab.resolve_cast_name_width(tn).is_some()
                                        || elab.design.modules.iter().any(|m| {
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
                                return Err(elab.elab_diag_at(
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
                                    .and_then(crate::util::param_util::param_decl_default_width);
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
                                ref_bases.push(Symbol::intern(&format!("{}::{}", package, item)));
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
                        if let Some(fields) = elab.struct_override_fields(pexpr, &effective_params)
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
                                    if let Ok(fv) = const_eval_with_params(fexpr, &effective_params)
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
                    let mut type_param_struct_fields_map: HashMap<Symbol, Vec<StructFieldInfo>> =
                        HashMap::new();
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
                                _ => elab
                                    .resolve_type_width(&ta.dtype)
                                    .unwrap_or_else(|_| ta.dtype.width()),
                            }
                        } else {
                            elab.resolve_type_width(&ta.dtype)
                                .unwrap_or_else(|_| ta.dtype.width())
                        };
                        type_param_map.insert(*pname, w);
                        // Struct fields for type param override.
                        let sf = if let Some((_, _)) = &ta.range {
                            None
                        } else {
                            match &ta.dtype {
                                DataType::StructType { .. } | DataType::UnionType { .. } => {
                                    Some(elab.compute_struct_fields(&ta.dtype))
                                }
                                DataType::UserDefined(t) => elab.lookup_struct_fields(t.as_str()),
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
                                Some(Expr::Ident { name, .. }) => Some(name.as_str().to_string()),
                                Some(Expr::ScopedIdent { package, item, .. }) => {
                                    Some(format!("{}::{}", package.as_str(), item.as_str()))
                                }
                                _ => None,
                            };
                            if let Some(tn) = type_name {
                                let tn_sym = Symbol::intern(&tn);
                                let is_known = elab.typedef_map.contains_key(&tn_sym)
                                    || elab.package_symbols.values().any(|items| {
                                        matches!(items.get(&tn_sym), Some(PackageItem::Typedef(_)))
                                    })
                                    || elab.cur_type_param_widths.contains_key(&tn_sym)
                                    || elab.resolve_cast_name_width(&tn).is_some();
                                if is_known {
                                    let w = elab
                                        .resolve_type_width(&DataType::UserDefined(tn_sym))
                                        .unwrap_or(1);
                                    type_param_map.insert(p.name, w);
                                    param_map.remove(&p.name);
                                    // struct fields for re-bucketed type param
                                    if let Some(fields) =
                                        elab.lookup_struct_fields(&tn).or_else(|| {
                                            elab.cur_type_param_struct_fields.get(&tn_sym).cloned()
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
                        let msb =
                            const_eval_with_params(&range.msb, &effective_params).map_err(|e| {
                                elab.elab_diag_at(
                                    DiagCode::SimulationError,
                                    format!("instance range bound evaluation failed: {}", e),
                                    inst.line,
                                    inst.col,
                                )
                            })?;
                        let lsb =
                            const_eval_with_params(&range.lsb, &effective_params).map_err(|e| {
                                elab.elab_diag_at(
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
                    return Err(elab.elab_diag_at(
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
                    | GateType::Xnor => (vec![&gate.ports[0]], gate.ports[1..].iter().collect()),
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
                                elab.elab_warn_at(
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
                        _ => return Err(elab.elab_diag_at(
                            DiagCode::InstanceNotFound,
                            format!(
                                "gate output port must be a simple signal (port expression: {:?})",
                                port
                            ),
                            expr_location(port).0,
                            expr_location(port).1,
                        )),
                    };
                    out_ids.push(out_id);
                }
                let in_exprs: Vec<IrExpr> = in_src
                    .iter()
                    .map(|p| elab.elaborate_expr(p, &signal_map, &signals))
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
                let seq_ir = elab.elaborate_sva_seq_expr(expr, &signal_map, &signals)?;
                elab.sequence_decls.insert(*name, (args.clone(), seq_ir));
            }
            ModuleItem::PropertyDecl {
                name, args, expr, ..
            } => {
                // Register property declaration for reference in assertions
                let prop_ir = elab.elaborate_sva_prop_expr(expr, &signal_map, &signals)?;
                elab.property_decls.insert(*name, (args.clone(), prop_ir));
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
        let lhs = elab.elaborate_lvalue(
            &Expr::Ident {
                name: *name,
                line: 0,
                col: 0,
            },
            &signal_map,
            &signals,
        )?;
        let rhs = elab.elaborate_expr(init_expr, &signal_map, &signals)?;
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
                let lhs = elab.elaborate_lvalue(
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
                                        elab.elaborate_expr(elem, &signal_map, &signals)?;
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
                                        elab.elaborate_expr(elem, &signal_map, &signals)?;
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
                                let ir_elem = elab.elaborate_expr(elem, &signal_map, &signals)?;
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

                let mut rhs = elab.elaborate_expr(init_expr, &signal_map, &signals)?;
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
                        if sign::expr_refs_signed_param(init_expr, &elab.param_is_signed) {
                            propagate_context_width(&mut rhs, lhs_w, &signals);
                        } else if let Some(c) =
                            try_fold_const_at_width(init_expr, &elab.param_vals, lhs_w)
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
