//! E2E Incremental Synthesis (SYNTHESIS.md phase 9).
//!
//! Menguji deteksi perubahan modul, BFS affected region, dan simpan/muat
//! PrecompiledDb via node_cache.

use std::collections::HashSet;
use std::path::PathBuf;

use mivon_node_cache::precompiled::{PrecompiledDb, PrecompiledModule};
use mivon_synth::IncrementalSynth;

fn module_entry(
    name: &str,
    hash: u64,
    deps: Vec<&str>,
    dependents: Vec<&str>,
) -> PrecompiledModule {
    let mut m = PrecompiledModule {
        name: name.to_string(),
        content_hash: hash,
        ast_hash: 0,
        type_signature: 0,
        source_file: PathBuf::from(format!("{name}.sv")),
        analyzed_at_ns: 0,
        library: "generic".into(),
        ports: Vec::new(),
        depends_on: deps.iter().map(|s| s.to_string()).collect(),
        depended_by: dependents.iter().map(|s| s.to_string()).collect(),
        token_count: 0,
        process_count: 0,
        signal_count: 0,
        error_count: 0,
        warn_count: 0,
        ast_bytes: Vec::new(),
        ir_bytes: Vec::new(),
        checksum: 0,
    };
    m.checksum = m.compute_checksum();
    m
}

#[test]
fn set_module_hash_detects_change() {
    let mut db = PrecompiledDb::open(std::path::Path::new("/tmp/mivon_inc_test_hash"));
    db.modules
        .insert("top".to_string(), module_entry("top", 42, vec![], vec![]));

    let mut engine = IncrementalSynth::new(&mut db, "generic", None, "top");

    // Pertama kali: hash sama → tidak berubah
    assert!(
        !engine.set_module_hash("top", 42),
        "hash sama = tidak berubah"
    );
    // Kedua kali: hash berbeda → berubah
    assert!(engine.set_module_hash("top", 99), "hash berbeda = berubah");
    // Ketiga kali: hash sama lagi → tidak berubah
    assert!(
        !engine.set_module_hash("top", 99),
        "hash sama = tidak berubah"
    );
}

#[test]
fn compute_affected_region_bfs() {
    // top ← sub1 ← sub3 (sub3 depend on sub1, sub1 depend on top)
    // top ← sub2 ← sub4
    let mut db = PrecompiledDb::open(std::path::Path::new("/tmp/mivon_inc_test_bfs"));
    db.modules.insert(
        "top".to_string(),
        module_entry("top", 1, vec![], vec!["sub1", "sub2"]),
    );
    db.modules.insert(
        "sub1".to_string(),
        module_entry("sub1", 2, vec!["top"], vec!["sub3"]),
    );
    db.modules.insert(
        "sub2".to_string(),
        module_entry("sub2", 3, vec!["top"], vec!["sub4"]),
    );
    db.modules.insert(
        "sub3".to_string(),
        module_entry("sub3", 4, vec!["sub1"], vec![]),
    );
    db.modules.insert(
        "sub4".to_string(),
        module_entry("sub4", 5, vec!["sub2"], vec![]),
    );

    let mut engine = IncrementalSynth::new(&mut db, "generic", None, "top");

    // Ubah sub3 → affected: sub3, sub1, top
    let changed: HashSet<String> = HashSet::from(["sub3".to_string()]);
    let affected = engine.compute_affected_region(&changed);
    assert_eq!(affected.len(), 3, "sub3 + sub1 + top = 3 affected modules");
    assert!(affected.iter().any(|n| n == "sub3"));
    assert!(affected.iter().any(|n| n == "sub1"));
    assert!(affected.iter().any(|n| n == "top"));
    assert!(
        !affected.iter().any(|n| n == "sub2"),
        "sub2 tidak terpengaruh"
    );
    assert!(
        !affected.iter().any(|n| n == "sub4"),
        "sub4 tidak terpengaruh"
    );
}

#[test]
fn compute_affected_region_no_change() {
    let mut db = PrecompiledDb::open(std::path::Path::new("/tmp/mivon_inc_test_nochange"));
    db.modules
        .insert("top".to_string(), module_entry("top", 1, vec![], vec![]));

    let mut engine = IncrementalSynth::new(&mut db, "generic", None, "top");
    let changed: HashSet<String> = HashSet::new();
    let affected = engine.compute_affected_region(&changed);
    assert!(
        affected.is_empty(),
        "tidak ada perubahan = tidak ada affected"
    );
}

#[test]
fn precompiled_db_roundtrip() {
    let root = std::env::temp_dir().join(format!("mivon_inc_test_rt_{}", std::process::id()));
    let mut db = PrecompiledDb::open(&root);
    db.put(module_entry("top", 42, vec![], vec![]));
    db.save().unwrap();

    let db2 = PrecompiledDb::open(&root);
    eprintln!("DEBUG db2.modules.len() = {}", db2.modules.len());
    for (name, m) in &db2.modules {
        eprintln!(
            "DEBUG module: {} checksum={} compute={}",
            name,
            m.checksum,
            m.compute_checksum()
        );
    }
    assert!(db2.has_valid("top", 42), "hash 42 harus valid");
    assert!(!db2.has_valid("top", 43), "hash 43 tidak valid");
    assert_eq!(db2.len(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn incremental_engine_construction() {
    let mut db = PrecompiledDb::open(std::path::Path::new("/tmp/mivon_inc_test_engine"));
    db.modules
        .insert("top".to_string(), module_entry("top", 1, vec![], vec![]));

    let mut engine = IncrementalSynth::new(&mut db, "fpga", None, "top");
    assert_eq!(engine.preset, "fpga");
    assert_eq!(engine.top, "top");
    assert!(engine.lib.is_none());
}
