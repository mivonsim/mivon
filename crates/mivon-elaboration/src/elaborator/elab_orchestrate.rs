use super::*;

// Orkesaturasi elaborate(): siapkan desain, hitung checksum/topo, lalu elaborasi per-modul.

pub(crate) fn elaborate_body(
    elab: &mut Elaborator,
    top_module: Option<&str>,
    mode: ElaborateMode,
) -> Result<IrDesign, SimError> {
    let elab_t0 = std::time::Instant::now();
    if std::env::var("DBG_ELAB").is_ok() {
        eprintln!(
            "[DBG-ELAB] elaborate() start (n_modules={})",
            elab.design.modules.len()
        );
    }

    let reachable = elab.prepare_design(top_module, elab_t0)?;
    // ── Incremental elaboration pass ──
    // 1. Compute structural checksums for all modules
    // 2. Compute topological order (children before parents)
    // 3. Compute dependency-aware signatures
    // 4. Check cache before each elaborate_module()

    let module_names: Vec<Symbol> = elab.design.modules.iter().map(|m| m.name).collect();

    // Phase A: Compute structural checksums from design.modules directly (no clone needed)
    let mut struct_sigs: HashMap<Symbol, u64> = HashMap::new();
    for module in &elab.design.modules {
        let sig = topo::compute_module_checksum(module);
        struct_sigs.insert(module.name, sig);
    }

    // Phase B: Compute topological order from design.modules directly
    let topo_order = topo::compute_topo_order(&elab.design.modules, &module_names);

    // Phase C: Clone modules for elaboration (avoids borrow conflict with &mut elab)
    let modules_snapshot: Vec<Module> = elab.design.modules.clone();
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
    for m in &elab.design.modules {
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
    elab.default_used_modules = default_used.clone();
    for &mod_name in &topo_order {
        if prune_unreachable && !reachable.contains(&mod_name) {
            continue;
        }
        let module = snapshot_map.get(&mod_name).ok_or_else(|| {
            // Posisi deklarasi module dari design (1,1 kalau module
            // tambah-terpitungetic/recovery tanpa posisi).
            let (mline, mcol) = elab
                .design
                .modules
                .iter()
                .find(|m| m.name == mod_name)
                .map(|m| (m.line, m.col))
                .unwrap_or((0, 0));
            elab.elab_diag_at(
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
        if let Some(cached_ir) = elab.module_cache.get(&dep_aware) {
            elab.modules.insert(mod_name, cached_ir.clone());
            elab.cache_hits += 1;
        } else {
            let mod_t0 = std::time::Instant::now();
            if std::env::var("DBG_ELAB").is_ok() {
                eprintln!(
                    "[DBG-ELAB] >> elaborate module '{}' ({}/{})",
                    mod_name.as_str(),
                    elab.cache_hits + elab.cache_misses + 1,
                    topo_order.len()
                );
            }
            match elab.elaborate_module(module, &module_names) {
                Ok(ir) => {
                    if std::env::var("DBG_ELAB").is_ok() && mod_t0.elapsed().as_micros() > 100_000 {
                        eprintln!(
                            "[DBG-ELAB]   module '{}' elaborated in {}us",
                            mod_name.as_str(),
                            mod_t0.elapsed().as_micros()
                        );
                    }
                    elab.module_cache.insert(dep_aware, ir.clone());
                    elab.modules.insert(mod_name, ir);
                    elab.cache_misses += 1;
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
                    } else if instantiated.contains(&mod_name) && !default_used.contains(&mod_name)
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
                    elab.diag_sink.push(diag);
                }
            }
        }
    }

    if std::env::var("DBG_ELAB").is_ok() {
        eprintln!(
            "[DBG-ELAB] module elaboration loop done in {}us (hits={} misses={})",
            elab_t0.elapsed().as_micros(),
            elab.cache_hits,
            elab.cache_misses
        );
    }

    // Elaborate interfaces as modules (ports + decls + processes), so
    // interface initial/always/assign blocks actually run inside the
    // flattened hierarchy. Falls back to a signal-only module if the
    // interface body references unsupported constructs.
    let interfaces_snapshot: Vec<Interface> = elab.design.interfaces.clone();
    // Interface hanya dielaborasi bila direferensikan oleh module reachable
    // (instansiasi / tipe port / decl bertipe interface). Interface mati dari
    // DV/TB di-skip — error-nya tidak memblokir cone RTL yang valid.
    let referenced_ifaces: std::collections::HashSet<Symbol> = {
        let mut s = std::collections::HashSet::new();
        for m in &elab.design.modules {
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
        let iface_scale = elab.delay_scale_for_unit(iface.timescale.as_ref());
        elab.module_delay_scale.insert(iface.name, iface_scale);
        match elab.elaborate_module(&synthetic, &module_names) {
            Ok(ir) => {
                elab.modules.insert(iface.name, ir);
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
                elab.diag_sink.push(diag);
                elab.modules.insert(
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
    let inst_graph = topo::build_inst_graph(&elab.design);
    let mut instantiated_modules = std::collections::HashSet::new();
    for deps in inst_graph.values() {
        for d in deps {
            instantiated_modules.insert(*d);
        }
    }
    let candidate_tops: Vec<Symbol> = elab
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
            if !elab.design.modules.iter().any(|m| m.name == sym) {
                if mode == ElaborateMode::StrictSimulation {
                    return Err(elab.elab_diag(
                        DiagCode::TopResolutionFailed,
                        format!(
                            "Unable to determine top-level design.\n\
                             Simulation cancelled.\n\n\
                             Reason:\n\
                             • missing root module (requested top module '{}' not found in design)",
                            name
                        ),
                    ));
                }
                elab.recovered = true;
            }
            sym
        }
        None => {
            if candidate_tops.is_empty() {
                if elab.design.modules.is_empty() {
                    if mode == ElaborateMode::StrictSimulation {
                        return Err(elab.elab_diag(
                            DiagCode::TopResolutionFailed,
                            "Unable to determine top-level design.\n\
                             Simulation cancelled.\n\n\
                             Reason:\n\
                             • missing root module (no modules found in design)"
                                .to_string(),
                        ));
                    }
                    elab.recovered = true;
                    elab.design
                        .modules
                        .first()
                        .map(|m| m.name)
                        .unwrap_or(Symbol::EMPTY)
                } else {
                    if mode == ElaborateMode::StrictSimulation {
                        return Err(elab.elab_diag(
                            DiagCode::TopResolutionFailed,
                            "Unable to determine top-level design.\n\
                             Simulation cancelled.\n\n\
                             Reason:\n\
                             • circular hierarchy (all modules are instantiated by others)"
                                .to_string(),
                        ));
                    }
                    elab.recovered = true;
                    elab.design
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
                scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.as_str().cmp(b.1.as_str())));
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
                    return Err(elab.elab_diag(DiagCode::MultipleCandidateTops, reason));
                } else {
                    elab.recovered = true;
                    scored[0].1
                }
            } else {
                candidate_tops[0]
            }
        }
    };

    let mut top = match elab.modules.remove(&top_name) {
        Some(m) => m,
        None => {
            if mode == ElaborateMode::StrictSimulation {
                // Sertakan error elaborasi SPESIFIK module top (mis.
                // instance duplikat) — tanpa ini pesan generik
                // "unresolved instantiation" menyembunyikan penyebab asli.
                let marker = format!("module '{}' skipped", top_name.as_str());
                let specific: Option<String> = elab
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
                return Err(elab.elab_diag(DiagCode::TopResolutionFailed, reason));
            }

            // Fallback only for AnalysisRecovery (Rule 2)
            elab.recovered = true;
            let _total_modules = elab.design.modules.len();
            let _success_modules = elab.modules.len();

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

            let fallback = elab
                .design
                .modules
                .iter()
                .filter_map(|m| elab.modules.get(&m.name).cloned())
                .next();
            match fallback {
                Some(fb) => fb,
                _ => {
                    return Err(elab.elab_diag(
                        DiagCode::TopResolutionFailed,
                        format!(
                            "Unable to determine top-level design.\n\
                             Simulation cancelled.\n\n\
                             Reason:\n\
                             • unresolved instantiation or compilation error in top module '{}'",
                            top_name.as_str()
                        ),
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
    let hier_signal_map = elab.flatten_instances(&mut top)?;

    // Post-flatten sensitivity fixup: inject HierRef signals into
    // combinational process sensitivity lists. `collect_sensitivity` (AST-level)
    // can't resolve hierarchical names like `uut.x` that only exist in
    // `hier_signal_map` after flatten.
    fix_hier_sensitivity(&mut top.processes, &hier_signal_map);

    // Merge specialized parameterized classes into design classes before elaboration
    {
        let mut specialized = elab.specialized_classes.borrow_mut();
        for spec in specialized.drain(..) {
            if !elab.design.classes.iter().any(|c| c.name == spec.name) {
                elab.design.classes.push(spec);
            }
        }
    }
    // Add package classes to design.classes so they're available for hierarchy walk
    for items in elab.package_symbols.values() {
        for item in items.values() {
            if let PackageItem::Class(c) = item {
                if !elab
                    .design
                    .classes
                    .iter()
                    .any(|existing| existing.name == c.name)
                {
                    elab.design.classes.push(c.clone());
                }
            }
        }
    }

    let mut classes = elab.elaborate_classes()?;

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
                Some("uvm_scoreboard") => cls.extends = Some(Symbol::intern("__uvm_scoreboard")),
                Some("uvm_analysis_port") => {
                    cls.extends = Some(Symbol::intern("__uvm_analysis_port"))
                }
                Some("uvm_analysis_imp") => {
                    cls.extends = Some(Symbol::intern("__uvm_analysis_imp"))
                }
                Some("uvm_analysis_export") => {
                    cls.extends = Some(Symbol::intern("__uvm_analysis_export"))
                }
                Some("uvm_subscriber") => cls.extends = Some(Symbol::intern("__uvm_subscriber")),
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
                Some("uvm_resource_db") => cls.extends = Some(Symbol::intern("__uvm_resource_db")),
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

    elab.detect_multi_driver_signals(&mut top)?;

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
    if let Some(top_ast) = elab.design.modules.iter().find(|m| m.name == top_name) {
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
        elab.elaborate_covergroups(top_name.as_str(), &top_signal_map, &top.signals)?;
    let dpi_imports = elab.elaborate_dpi_imports()?;

    let mut specify_items = Vec::new();
    for module in &elab.design.modules {
        for item in &module.items {
            if let ModuleItem::Specify(sb) = item {
                specify_items.extend(sb.items.clone());
            }
        }
    }

    // Collect recursive function declarations from module items for runtime evaluation
    let mut module_functions: HashMap<Symbol, mivon_ast::types::FunctionDecl> = HashMap::new();
    for module in &elab.design.modules {
        for item in &module.items {
            if let ModuleItem::Func(f) = item {
                module_functions.insert(f.name, f.clone());
            }
        }
    }
    // Package functions yang dipanggil runtime (fungsi dengan body statements,
    // bukan inline satu-return) didaftarkan dengan nama qualified `pkg::func`.
    for (pkg, items) in &elab.package_symbols {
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
        let diags = elab.diag_sink.diagnostics();
        if let Some(first_err) = diags.iter().find(|d| d.is_error()) {
            return Err(SimError::from_diagnostic(first_err));
        }
    }

    // Cache IR per-signature (flatten instance custom-param) hanya
    // dibutuhkan SELAMA elaborasi. Setelah IR final dibangun (di bawah),
    // lepaskan cache agar memori cone free untuk SIMULASI — pada desain
    // besar (top_earlgrey) duplikat IR ini ~ratusan MB-1GB, penyumbang
    // peak memori yang membuat OOM di mesin kecil (RAM 6GB).
    elab.module_cache.clear();

    Ok(IrDesign {
        top,
        modules: std::mem::take(&mut elab.modules),
        classes,
        covergroups,
        dpi_imports,
        hier_signal_map,
        udp_defs: elab.design.udp_defs.clone(),
        specify_items,
        timescale: elab.design.timescale.clone(),
        module_functions,
        source_lines: if elab.source_lines.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut elab.source_lines))
        },
        source_file: if elab.source_file.is_empty() {
            None
        } else {
            Some(elab.source_file.clone())
        },
        pkg_scoped_consts: std::mem::take(&mut elab.pkg_param_ctx),
        coverage_exclusions: Vec::new(),
        stmt_lines: elab.stmt_lines.take(),
        net_aliases,
    })
}
