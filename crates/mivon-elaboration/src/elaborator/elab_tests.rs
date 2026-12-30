#[cfg(test)]
mod elab_parallel_tests {
    use super::super::*;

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
    use super::super::*;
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
    use super::super::*;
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
    use super::super::*;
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
