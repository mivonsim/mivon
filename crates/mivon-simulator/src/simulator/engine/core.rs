use super::SimulationEngine;
use super::SimulationLimit;
use super::EVENT_COMPACT_THRESHOLD;
use crate::foreign::ForeignEvent;
use crate::scheduler::clock_domain::ClockDomain;
use crate::simulator::engine::profiler::{HotPathPart, ProfileComponent, SystemProfiler};
use crate::simulator::engine::scheduler::delta_scheduler::ParallelRegionScheduler;
use crate::simulator::parallel::ParallelConfig;
use crate::simulator::sdf::SdfData;
use crate::simulator::state::SimulationState;
use crate::simulator::types::*;
use crate::simulator::vip_checker::{VipChecker, VipProtocol};
use crate::simulator::JITStmtCompiler;
use crate::waveform::{
    CsvWaveWriter, FsdbWriter, FstWaveWriter, ShmWriter, SignalStats, VcdWriter,
};
use mivon_core::diagnostics::diagnostic::{
    DiagCode, DiagLevel, Diagnostic, RuntimeContext, SourceSnippet,
};
use mivon_core::error::SimError;
use mivon_core::Symbol;
use mivon_ir::*;
use rand::SeedableRng;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

#[path = "core_ctor.rs"]
mod core_ctor;
#[path = "core_diag.rs"]
mod core_diag;
#[path = "core_eval.rs"]
mod core_eval;
#[path = "core_events.rs"]
mod core_events;
#[path = "core_jit.rs"]
mod core_jit;
#[path = "core_post.rs"]
mod core_post;
#[path = "core_run.rs"]
mod core_run;
#[path = "core_time.rs"]
mod core_time;
#[path = "core_wave_config.rs"]
mod core_wave_config;

// Tanggung jawab engine dibagi per-tahap (lihat submodul core_*.rs).

// ─── F47: kumpulator label NamedBlock untuk `disable <label>` ────────

/// Kumpulkan semua nama label `begin : <label>` dari IR statement.
fn collect_named_labels_ir(stmts: &[IrStmt], out: &mut HashSet<Symbol>) {
    for stmt in stmts {
        match stmt {
            IrStmt::NamedBlock {
                name, stmts: inner, ..
            } => {
                out.insert(*name);
                collect_named_labels_ir(inner, out);
            }
            IrStmt::Block { stmts: inner } => collect_named_labels_ir(inner, out),
            IrStmt::If {
                true_branch,
                false_branch,
                ..
            } => {
                collect_named_labels_ir(true_branch, out);
                collect_named_labels_ir(false_branch, out);
            }
            IrStmt::Case { items, default, .. } => {
                for item in items {
                    collect_named_labels_ir(&item.body, out);
                }
                collect_named_labels_ir(default, out);
            }
            IrStmt::LoopFor { body, .. }
            | IrStmt::LoopWhile { body, .. }
            | IrStmt::LoopDoWhile { body, .. }
            | IrStmt::Repeat { body, .. }
            | IrStmt::Foreach { body, .. }
            | IrStmt::Delay { body, .. }
            | IrStmt::Wait { body, .. }
            | IrStmt::EventControl { body, .. } => collect_named_labels_ir(body, out),
            IrStmt::Fork { processes, .. } => {
                for p in processes {
                    collect_named_labels_ir(p, out);
                }
            }
            IrStmt::Assert {
                pass_stmt,
                fail_stmt,
                ..
            }
            | IrStmt::Assume {
                pass_stmt,
                fail_stmt,
                ..
            }
            | IrStmt::Expect {
                pass_stmt,
                fail_stmt,
                ..
            } => {
                collect_named_labels_ir(pass_stmt, out);
                collect_named_labels_ir(fail_stmt, out);
            }
            IrStmt::Cover { pass_stmt, .. } => collect_named_labels_ir(pass_stmt, out),
            IrStmt::WaitOrder { failure_stmts, .. } => collect_named_labels_ir(failure_stmts, out),
            IrStmt::RandCase { items } => {
                for (_, body) in items {
                    collect_named_labels_ir(body, out);
                }
            }
            _ => {}
        }
    }
}

/// Kumpulkan semua nama label `begin : <label>` dari AST statement
/// (method class — jalur AST evaluator).
fn collect_named_labels_ast(stmts: &[mivon_ast::Stmt], out: &mut HashSet<Symbol>) {
    use mivon_ast::Stmt;
    for stmt in stmts {
        match stmt {
            Stmt::NamedBlock {
                name, stmts: inner, ..
            } => {
                out.insert(*name);
                collect_named_labels_ast(inner, out);
            }
            Stmt::Block { stmts: inner } => collect_named_labels_ast(inner, out),
            Stmt::IfElse {
                true_branch,
                false_branch,
                ..
            } => {
                collect_named_labels_ast(std::slice::from_ref(true_branch), out);
                if let Some(fb) = false_branch {
                    collect_named_labels_ast(std::slice::from_ref(fb), out);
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
                    collect_named_labels_ast(std::slice::from_ref(&item.stmt), out);
                }
                if let Some(d) = default {
                    collect_named_labels_ast(std::slice::from_ref(d), out);
                }
            }
            Stmt::LoopForever { stmts: inner }
            | Stmt::LoopWhile { stmts: inner, .. }
            | Stmt::DoWhile { stmts: inner, .. }
            | Stmt::LoopFor { stmts: inner, .. }
            | Stmt::Repeat { stmts: inner, .. }
            | Stmt::ForeachLoop { stmts: inner, .. } => collect_named_labels_ast(inner, out),
            Stmt::Delay { stmt: inner, .. }
            | Stmt::Wait {
                stmt: Some(inner), ..
            }
            | Stmt::EventControl {
                stmt: Some(inner), ..
            } => collect_named_labels_ast(std::slice::from_ref(inner), out),
            Stmt::Fork { processes, .. } => collect_named_labels_ast(processes, out),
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
                    collect_named_labels_ast(std::slice::from_ref(p), out);
                }
                if let Some(f) = fail_stmt {
                    collect_named_labels_ast(std::slice::from_ref(f), out);
                }
            }
            Stmt::WaitOrder {
                fail_stmt: Some(f), ..
            } => collect_named_labels_ast(std::slice::from_ref(f), out),
            Stmt::RandCase { items } => {
                for item in items {
                    collect_named_labels_ast(std::slice::from_ref(&item.stmt), out);
                }
            }
            _ => {}
        }
    }
}

/// PERF-03: snapshot per time step dibagi lewat Arc (tanpa clone penuh).
#[cfg(test)]
mod snapshot_arc_tests {
    use super::*;

    #[test]
    fn time_step_snapshot_is_shared_not_cloned() {
        // PERF-03: satu alokasi Vec per time step, dibagi lewat Arc ke
        // preponed_snapshot, signal_snapshot, dan signal_seq_history.
        let design = crate::test_util::compile_str(
            "module top; logic clk; initial begin #1 clk = 1; end endmodule",
        )
        .unwrap();
        let mut e = SimulationEngine::new(design, 100);
        e.run().unwrap();

        let sig = e.signal_snapshot.as_ref().expect("signal_snapshot");
        let pre = e.preponed_snapshot.as_ref().expect("preponed_snapshot");
        assert!(
            std::sync::Arc::ptr_eq(sig, pre),
            "preponed & signal harus berbagi alokasi yang sama"
        );
        let hist = e.signal_seq_history.front().expect("signal_seq_history");
        assert!(
            std::sync::Arc::ptr_eq(sig, hist),
            "history[0] harus berbagi alokasi yang sama"
        );
    }

    #[test]
    fn snapshot_history_entries_are_distinct() {
        // Snapshot per time step immutable & tidak aliasing: history[0]
        // (awal time step terakhir, clk=1) dan history[1] (awal time step
        // sebelumnya, clk=0) harus berbeda.
        let design = crate::test_util::compile_str(
            "module top; logic clk; initial begin #1 clk = 1; end endmodule",
        )
        .unwrap();
        // Finite(2) memproses t <= 2: t=1 snapshot 0 lalu clk=1; t=2
        // snapshot 1 tanpa write (history[0]=1, history[1]=0).
        let mut e = SimulationEngine::new(design, 2);
        e.run().unwrap();
        let id = e.find_signal("clk").expect("signal clk");
        // Bila snapshot dimutasi in-place/di-share tanpa Arc (aliasing),
        // kedua entri akan bernilai sama.
        assert!(
            e.signal_seq_history.len() >= 2,
            "butuh minimal 2 time step: {}",
            e.signal_seq_history.len()
        );
        let h0 = e.signal_seq_history[0][id].to_bool();
        let h1 = e.signal_seq_history[1][id].to_bool();
        assert_ne!(h0, h1, "snapshot historis tidak boleh saling aliasing");
        assert_eq!(
            e.preponed_snapshot.as_ref().unwrap()[id].to_bool(),
            h0,
            "preponed = snapshot terbaru"
        );
    }
}

/// PERF-05: unit test helper pengambilan event per region (buffer daur ulang).
#[cfg(test)]
mod region_scratch_tests {
    use super::*;

    fn engine() -> SimulationEngine {
        let design = crate::test_util::compile_str("module top; endmodule").unwrap();
        SimulationEngine::new(design, 100)
    }

    fn re(region: EventRegion, pid: usize) -> RegionEvent {
        RegionEvent {
            region,
            event: EventKind::EvalProcess(pid),
        }
    }

    fn pids(events: &[RegionEvent]) -> Vec<usize> {
        events
            .iter()
            .map(|r| match r.event {
                EventKind::EvalProcess(p) => p,
                _ => usize::MAX,
            })
            .collect()
    }

    #[test]
    fn take_region_events_moves_only_matching_in_order() {
        let mut e = engine();
        e.ensure_events(0);
        e.events[0] = vec![
            re(EventRegion::Active, 1),
            re(EventRegion::Inactive, 2),
            re(EventRegion::Active, 3),
            re(EventRegion::Nba, 4),
        ];

        let taken = e.take_region_events(0, EventRegion::Active);
        assert_eq!(pids(&taken), vec![1, 3], "hanya Active, urutan insertion");
        assert_eq!(pids(&e.events[0]), vec![2, 4], "region lain tetap di slot");

        e.recycle_region_events(taken);
        let again = e.take_region_events(0, EventRegion::Active);
        assert!(again.is_empty(), "tidak ada sisa Active");
        e.recycle_region_events(again);
        assert!(
            e.region_scratch.capacity() >= 2,
            "kapasitas buffer dipakai ulang antar delta"
        );
    }

    #[test]
    fn take_region_events_preserves_other_region_for_later_phase() {
        // Event region lain harus masih ada saat fase berikutnya mengambilnya
        // (dulu drain+filter membuang event Inactive saat fase Active).
        let mut e = engine();
        e.ensure_events(0);
        e.events[0] = vec![re(EventRegion::Active, 7), re(EventRegion::Inactive, 8)];
        let active = e.take_region_events(0, EventRegion::Active);
        assert_eq!(pids(&active), vec![7]);
        e.recycle_region_events(active);
        let inactive = e.take_region_events(0, EventRegion::Inactive);
        assert_eq!(pids(&inactive), vec![8], "event Inactive selamat");
        e.recycle_region_events(inactive);
    }

    #[test]
    fn take_region_events_out_of_range_is_empty() {
        let mut e = engine();
        e.ensure_events(0);
        let taken = e.take_region_events(5, EventRegion::Active);
        assert!(taken.is_empty(), "slot waktu di luar range → kosong");
    }
}

// ─── ARSITEKTUR-03 Stage 1: Parallel event processing within a region ───
// Verifikasi `collect_process_write_signals` dan
// `run_eval_processes_write_parallel` (rayon, write-disjoint partisi).
#[cfg(test)]
mod arsitektur_03_stage1_tests {
    use super::*;
    use mivon_ir::{IrExpr, IrLValue, IrStmt, LogicVec, Process};

    fn sig(id: usize, width: usize) -> SignalInfo {
        SignalInfo {
            name: Symbol::intern(&format!("s{id}")),
            width,
            kind: SignalKind::Logic,
            init_val: LogicVec::new(width),
            ..Default::default()
        }
    }

    fn mk_design() -> IrDesign {
        IrDesign {
            top: IrModule {
                name: Symbol::intern("top"),
                signals: vec![sig(0, 8), sig(1, 8), sig(2, 8)],
                inputs: vec![],
                outputs: vec![],
                inouts: vec![],
                processes: vec![
                    // Proses 0: menulis s0 (disjoint dengan proses 1)
                    Process::Combinational {
                        name: Symbol::intern("p0"),
                        sensitivity: vec![SignalSensitivity::whole(0)],
                        body: vec![IrStmt::BlockingAssign {
                            lhs: IrLValue::Signal(0, 8),
                            rhs: IrExpr::Const(LogicVec::from_u64(1, 8)),
                            delay: None,
                        }],
                    },
                    // Proses 1: menulis s1 (disjoint dengan proses 0)
                    Process::Combinational {
                        name: Symbol::intern("p1"),
                        sensitivity: vec![SignalSensitivity::whole(1)],
                        body: vec![IrStmt::BlockingAssign {
                            lhs: IrLValue::Signal(1, 8),
                            rhs: IrExpr::Const(LogicVec::from_u64(2, 8)),
                            delay: None,
                        }],
                    },
                    // Proses 2: menulis s0 (konflik dengan proses 0)
                    Process::Combinational {
                        name: Symbol::intern("p2"),
                        sensitivity: vec![SignalSensitivity::whole(2)],
                        body: vec![IrStmt::BlockingAssign {
                            lhs: IrLValue::Signal(0, 8),
                            rhs: IrExpr::Const(LogicVec::from_u64(3, 8)),
                            delay: None,
                        }],
                    },
                ],
                sub_instances: vec![],
            },
            modules: HashMap::new(),
            classes: HashMap::new(),
            covergroups: vec![],
            dpi_imports: vec![],
            hier_signal_map: HashMap::new(),
            udp_defs: vec![],
            specify_items: vec![],
            timescale: None,
            source_file: None,
            source_lines: None,
            module_functions: HashMap::new(),
            pkg_scoped_consts: HashMap::new(),
            coverage_exclusions: Vec::new(),
            stmt_lines: HashMap::new(),
            net_aliases: HashMap::new(),
        }
    }

    #[test]
    fn collect_process_write_signals_basic() {
        let body = vec![
            IrStmt::BlockingAssign {
                lhs: IrLValue::Signal(0, 8),
                rhs: IrExpr::Const(LogicVec::from_u64(1, 8)),
                delay: None,
            },
            IrStmt::If {
                cond: IrExpr::Const(LogicVec::from_u64(1, 1)),
                true_branch: vec![IrStmt::BlockingAssign {
                    lhs: IrLValue::Signal(1, 8),
                    rhs: IrExpr::Const(LogicVec::from_u64(2, 8)),
                    delay: None,
                }],
                false_branch: vec![],
            },
        ];
        let writes = SimulationEngine::collect_process_write_signals(&body);
        assert!(writes.contains(&0), "s0 harus ditulis: {:?}", writes);
        assert!(writes.contains(&1), "s1 harus ditulis: {:?}", writes);
        assert!(!writes.contains(&2), "s2 tidak boleh ditulis: {:?}", writes);
        assert_eq!(writes.len(), 2, "tepat 2 sinyal: {:?}", writes);
    }

    #[test]
    fn collect_process_write_signals_nested_block() {
        let body = vec![IrStmt::Block {
            stmts: vec![
                IrStmt::BlockingAssign {
                    lhs: IrLValue::Signal(0, 8),
                    rhs: IrExpr::Const(LogicVec::from_u64(1, 8)),
                    delay: None,
                },
                IrStmt::NamedBlock {
                    name: Symbol::intern("nb"),
                    stmts: vec![IrStmt::BlockingAssign {
                        lhs: IrLValue::Signal(2, 8),
                        rhs: IrExpr::Const(LogicVec::from_u64(3, 8)),
                        delay: None,
                    }],
                    decls: vec![],
                },
            ],
        }];
        let writes = SimulationEngine::collect_process_write_signals(&body);
        assert!(writes.contains(&0), "s0 harus ditulis: {:?}", writes);
        assert!(writes.contains(&2), "s2 harus ditulis: {:?}", writes);
        assert_eq!(writes.len(), 2, "tepat 2 sinyal: {:?}", writes);
    }

    #[test]
    fn run_eval_processes_write_parallel_disjoint() {
        let design = mk_design();
        let mut e = SimulationEngine::new(design, 100);
        // Populasi process_body_cache (sama seperti run() di line 1036-1054)
        for (pid, process) in e.design.top.processes.iter().enumerate() {
            let arc = Arc::new(match process {
                Process::Combinational { body, .. }
                | Process::CombReactive { body, .. }
                | Process::Sequential { body, .. }
                | Process::Initial { body, .. }
                | Process::Final { body, .. }
                | Process::AlwaysWithDelay { body, .. } => body.clone(),
            });
            e.process_body_arcs.insert(pid, arc.clone());
            e.process_body_cache.insert(pid, arc);
        }
        // Proses 0 (tulis s0) dan proses 1 (tulis s1) adalah disjoint → paralel.
        let result = e.run_eval_processes_write_parallel(&[0, 1]);
        assert!(
            result.is_ok(),
            "disjoint write harus sukses: {:?}",
            result.err()
        );
        // s0 dan s1 harus ter-write ke nilai baru
        assert_eq!(e.state.read_signal(0), &LogicVec::from_u64(1, 8));
        assert_eq!(e.state.read_signal(1), &LogicVec::from_u64(2, 8));
        // s2 tidak ditulis → masih X (init_val default)
        let s2 = e.state.read_signal(2);
        assert_eq!(s2.width, 8);
        assert!(s2.bits.iter().all(|b| *b == mivon_core::LogicVal::X));
    }

    #[test]
    fn run_eval_processes_write_parallel_conflict_serial_fallback() {
        let design = mk_design();
        let mut e = SimulationEngine::new(design, 100);
        // Populasi process_body_cache
        for (pid, process) in e.design.top.processes.iter().enumerate() {
            let arc = Arc::new(match process {
                Process::Combinational { body, .. }
                | Process::CombReactive { body, .. }
                | Process::Sequential { body, .. }
                | Process::Initial { body, .. }
                | Process::Final { body, .. }
                | Process::AlwaysWithDelay { body, .. } => body.clone(),
            });
            e.process_body_arcs.insert(pid, arc.clone());
            e.process_body_cache.insert(pid, arc);
        }
        // Proses 0 (tulis s0) dan proses 2 (tulis s0) konflik → fallback serial.
        // Proses 2 dievaluasi setelah proses 0 → s0 = 3 (last-write-wins serial).
        let result = e.run_eval_processes_write_parallel(&[0, 2]);
        assert!(
            result.is_ok(),
            "conflict fallback harus sukses: {:?}",
            result.err()
        );
        assert_eq!(e.state.read_signal(0), &LogicVec::from_u64(3, 8));
    }

    #[test]
    fn run_eval_processes_write_parallel_single() {
        let design = mk_design();
        let mut e = SimulationEngine::new(design, 100);
        // Populasi process_body_cache
        for (pid, process) in e.design.top.processes.iter().enumerate() {
            let arc = Arc::new(match process {
                Process::Combinational { body, .. }
                | Process::CombReactive { body, .. }
                | Process::Sequential { body, .. }
                | Process::Initial { body, .. }
                | Process::Final { body, .. }
                | Process::AlwaysWithDelay { body, .. } => body.clone(),
            });
            e.process_body_arcs.insert(pid, arc.clone());
            e.process_body_cache.insert(pid, arc);
        }
        let result = e.run_eval_processes_write_parallel(&[1]);
        assert!(
            result.is_ok(),
            "single process harus sukses: {:?}",
            result.err()
        );
        assert_eq!(e.state.read_signal(1), &LogicVec::from_u64(2, 8));
    }

    #[test]
    fn run_eval_processes_write_parallel_empty() {
        let design = mk_design();
        let mut e = SimulationEngine::new(design, 100);
        let result = e.run_eval_processes_write_parallel(&[]);
        assert!(result.is_ok(), "empty harus sukses");
    }
}

/// F93: $fgets runtime — baca baris dari file ke variabel string.
#[cfg(test)]
mod fgets_runtime_tests {
    use super::*;

    #[test]
    fn fgets_reads_line_from_file() {
        // Buat file temp dengan dua baris.
        let tmp = std::env::temp_dir().join("mivon_fgets_test.txt");
        std::fs::write(&tmp, "hello world\nsecond line\n").unwrap();

        let src = format!(
            r#"module top; string line; int fd; initial begin fd = $fopen("{}", "r"); $fgets(line, fd); $finish; end endmodule"#,
            tmp.to_string_lossy()
        );
        let design = crate::test_util::compile_str(&src).unwrap();
        let mut e = SimulationEngine::new(design, 100);
        e.run().unwrap();

        let id = e.find_signal("line").expect("signal line");
        let val = e.state.read_signal(id);
        let s = crate::simulator::util::logicvec_to_string(&val);
        assert_eq!(s, "hello world", "line harus berisi 'hello world', dapat: '{s}'");
    }

    #[test]
    fn fgets_eof_returns_empty() {
        let tmp = std::env::temp_dir().join("mivon_fgets_eof_test.txt");
        std::fs::write(&tmp, "only one line\n").unwrap();

        let src = format!(
            r#"module top; string line; int fd; initial begin fd = $fopen("{}", "r"); $fgets(line, fd); $fgets(line, fd); $finish; end endmodule"#,
            tmp.to_string_lossy()
        );
        let design = crate::test_util::compile_str(&src).unwrap();
        let mut e = SimulationEngine::new(design, 100);
        e.run().unwrap();

        let id = e.find_signal("line").expect("signal line");
        let val = e.state.read_signal(id);
        let s = crate::simulator::util::logicvec_to_string(&val);
        assert!(
            s.is_empty(),
            "line di EOF harus kosong, dapat: '{s}'"
        );
    }
}

/// F94: $fprintf runtime — tulis format ke file handle (IEEE 1800 §21.6).
#[cfg(test)]
mod fprintf_runtime_tests {
    use super::*;

    #[test]
    fn fprintf_writes_formatted_line_to_file() {
        let out = std::env::temp_dir().join("mivon_fprintf_out.txt");
        // Hapus file lama bila ada.
        let _ = std::fs::remove_file(&out);

        let src = format!(
            r#"module top; int fd; int x; initial begin fd = $fopen("{}", "w"); x = 42; $fprintf(fd, "value=%0d", x); $fclose(fd); $finish; end endmodule"#,
            out.to_string_lossy()
        );
        let design = crate::test_util::compile_str(&src).unwrap();
        let mut e = SimulationEngine::new(design, 100);
        e.run().unwrap();

        let contents = std::fs::read_to_string(&out).expect("output file harus terbentuk");
        assert_eq!(
            contents, "value=42\n",
            "file output harus berisi 'value=42\\n' (fprintf tambah newline), dapat: '{contents:?}'"
        );
    }
}

/// F95: $test$plusargs / $value$plusargs runtime (IEEE 1800 §21.9).
#[cfg(test)]
mod plusargs_runtime_tests {
    use super::*;

    #[test]
    fn value_plusargs_sets_signal() {
        let tmp = std::env::temp_dir().join("mivon_pa_test.sv");
        // Tulis source SV langsung (bukan .mv) untuk menguji engine plusargs.
        let src = r#"module top; int seed; int found; initial begin found = $test$plusargs("+seed"); $value$plusargs("+seed=%d", seed); $finish; end endmodule"#;
        let design = crate::test_util::compile_str(src).unwrap();
        let mut e = SimulationEngine::new(design, 100);
        e.plusargs.insert("seed".to_string(), "42".to_string());
        e.run().unwrap();

        let seed_id = e.find_signal("seed").expect("signal seed");
        let found_id = e.find_signal("found").expect("signal found");
        assert_eq!(
            e.state.read_signal(seed_id).to_u64(),
            42,
            "seed harus 42 dari $value$plusargs"
        );
        assert_eq!(
            e.state.read_signal(found_id).to_u64(),
            1,
            "found harus 1 karena +seed ada"
        );
    }

    #[test]
    fn test_plusargs_missing_returns_zero() {
        let src = r#"module top; int found; initial begin found = $test$plusargs("+nosuch"); $finish; end endmodule"#;
        let design = crate::test_util::compile_str(src).unwrap();
        let mut e = SimulationEngine::new(design, 100);
        e.run().unwrap();

        let found_id = e.find_signal("found").expect("signal found");
        assert_eq!(
            e.state.read_signal(found_id).to_u64(),
            0,
            "found harus 0 karena +nosuch tidak ada"
        );
    }
}
