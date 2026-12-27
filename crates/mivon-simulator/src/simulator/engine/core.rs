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

impl SimulationEngine {
    pub fn new(design: IrDesign, max_time: u64) -> Self {
        Self::new_with_limit(design, SimulationLimit::Finite(max_time))
    }

    /// FEAT-23 / ENT-24: daftarkan checker runtime untuk protokol bus yang
    /// akan dipantau cycle-by-cycle selama simulasi.
    pub fn add_vip_checker(&mut self, protocol: VipProtocol) {
        self.vip_checkers.push(VipChecker::new(protocol));
    }

    /// Konstruktor dengan batas eksplisit (`Unlimited` atau `Finite(n)`).
    pub fn new_with_limit(design: IrDesign, sim_limit: SimulationLimit) -> Self {
        let state = SimulationState::new(&design);
        // F47: kumpulkan SEMUA label `begin : <label>` yang dikenal design
        // (IR processes + method class AST) — penanda `disable <label>`
        // lintas proses/branch (lihat `mark_disable_label`).
        let mut known_named_labels = HashSet::new();
        for proc in &design.top.processes {
            let body: &[IrStmt] = match proc {
                Process::Combinational { body, .. }
                | Process::CombReactive { body, .. }
                | Process::Sequential { body, .. }
                | Process::Initial { body, .. }
                | Process::Final { body, .. }
                | Process::AlwaysWithDelay { body, .. } => body,
            };
            collect_named_labels_ir(body, &mut known_named_labels);
        }
        for class in design.classes.values() {
            for method in &class.methods {
                collect_named_labels_ast(&method.stmts, &mut known_named_labels);
            }
        }
        SimulationEngine {
            state,
            coverage_exclusions: design.coverage_exclusions.clone(),
            stmt_lines: design.stmt_lines.clone(),
            design,
            sim_limit,
            signal_lookup: std::sync::OnceLock::new(),
            report_progress: false,
            running: true,
            fatal_hit: false,
            exit_hit: false,
            sev_info_count: 0,
            sev_warning_count: 0,
            sev_error_count: 0,
            sev_fatal_count: 0,
            cancel_flag: None,
            pause_flag: None,
            events: Vec::new(),
            events_base: 0,
            delta_scheduler: None,
            region_scratch: Vec::new(),
            region_keep_scratch: Vec::new(),
            nba_pending: Vec::new(),
            nba_signal_map: HashMap::new(),
            auto_checkpoint: None,
            vcd: None,
            fst: None,
            fsdb: None,
            shm: None,
            csv: None,
            signal_stats: None,
            current_this: None,
            method_locals: Vec::new(),
            static_locals: HashMap::new(),
            current_method: None,
            disable_pending: None,
            disable_cross: None,
            active_named_labels: Vec::new(),
            known_named_labels,
            rng: rand::rngs::StdRng::seed_from_u64(42),
            rand_call_count: 0,
            rand_seed: 42,
            current_scope_name: None,
            file_handles: HashMap::new(),
            file_ungetc_buf: HashMap::new(),
            file_read_pos: HashMap::new(),
            // 1 = stdout, 2 = stderr (MCD); handle file mulai dari 3.
            next_file_handle: 3,
            monitor_args: None,
            monitor_last_values: None,
            monitor_enabled: true,
            control_flow: None,
            expr_recursion_depth: 0,
            forced_signals: HashSet::new(),
            pre_force_values: HashMap::new(),
            signal_snapshot: None,
            preponed_snapshot: None,
            signal_seq_history: VecDeque::new(),
            coverage_snapshot: None,
            pending_waits: Vec::new(),
            pending_events: Vec::new(),
            pending_ast_events: Vec::new(),
            pending_ast_waits: Vec::new(),
            pending_await_target: None,
            pending_wait_orders: Vec::new(),
            loop_continuation: None,
            ast_loop_continuation: None,
            active_fork_id: None,
            task_suspended: false,
            method_suspend_count: 0,
            post_loop_tail: Vec::new(),
            current_time: 0,
            fork_groups: Vec::new(),
            fork_free: Vec::new(),
            pending_wait_forks: Vec::new(),
            reactive_events: Vec::new(),
            strobe_events: Vec::new(),
            fstrobe_events: Vec::new(),
            fmonitor_map: HashMap::new(),
            mailbox_queues: HashMap::new(),
            mailbox_bounds: HashMap::new(),
            semaphore_counts: HashMap::new(),
            constraint_modes: HashMap::new(),
            static_constraint_modes: HashMap::new(),
            assoc_data: HashMap::new(),
            uvm_object_data: HashMap::new(),
            uvm_component_data: HashMap::new(),
            uvm_sequencer_data: HashMap::new(),
            uvm_driver_data: HashMap::new(),
            uvm_analysis_port_data: HashMap::new(),
            uvm_analysis_imp_data: HashMap::new(),
            uvm_config_db_data: HashMap::new(),
            uvm_config_db_waiters: HashMap::new(),
            uvm_event_data: HashMap::new(),
            uvm_barrier_data: HashMap::new(),
            uvm_cmdline_id: None,
            uvm_root_id: None,
            uvm_current_phase: None,
            uvm_phase_jump: None,
            uvm_phase_handle: None,
            uvm_tr_db_id: None,
            uvm_tr_streams: HashMap::new(),
            tr_stream_names: HashMap::new(),
            tr_db_default_stream: None,
            tr_records: Vec::new(),
            tr_open: HashMap::new(),
            tr_obj_stream: HashMap::new(),
            uvm_cmdline_last_value: String::new(),
            uvm_cmdline_values: Vec::new(),
            uvm_sync_waiters: HashMap::new(),
            uvm_tlm_fifo_data: HashMap::new(),
            uvm_fifo_export_data: HashMap::new(),
            uvm_comparator_data: HashMap::new(),
            uvm_heartbeat_data: HashMap::new(),
            uvm_seq_item_port_data: HashMap::new(),
            ast_fork_cont: HashMap::new(),
            sdf_timing_checks: Vec::new(),
            uvm_resource_db_data: HashMap::new(),
            uvm_reg_data: std::collections::HashMap::new(),
            uvm_reg_field_data: std::collections::HashMap::new(),
            uvm_reg_block_data: std::collections::HashMap::new(),
            uvm_reg_map_data: std::collections::HashMap::new(),
            callback_queues: HashMap::new(),
            factory_type_overrides: HashMap::new(),
            root_test_obj_id: None,
            uvm_phases_started: false,
            process_map: HashMap::new(),
            _next_process_id: 1,
            current_process_id: None,
            cover_hits: HashMap::new(),
            assertion_stats: HashMap::new(),
            sequence_coverage: HashMap::new(),
            cover_total: HashMap::new(),
            cover_bins: HashMap::new(),
            covergroup_prev: HashMap::new(),
            covergroup_const_bins: HashMap::new(),
            ast_loop_iters: 0,
            zero_delay_seen_t: 0,
            zero_delay_same_time: 0,
            last_processed_t: 0,
            same_time_revisits: 0,
            plusargs: HashMap::new(),
            debug_mode: DebugMode::Normal,
            breakpoints: Vec::new(),
            watchpoints: Vec::new(),
            signal_history: crate::simulator::signal_history::SignalHistoryStore::new(10000, None),
            signal_last_change: HashMap::new(),
            signal_last_dir: HashMap::new(),
            signal_prev_change: HashMap::new(),
            signal_prev_value: HashMap::new(),
            sdf_pulse_controls: HashMap::new(),
            timing_reported: HashMap::new(),
            udp_prev_args: HashMap::new(),
            parallel_config: ParallelConfig::default(),
            sysfunc_prev: HashMap::new(),
            sysfunc_history: HashMap::new(),
            snapshots: Vec::new(),
            paused: false,
            step_mode: StepMode::Running,
            event_log: Vec::new(),
            snapshot_interval: 1000,
            assert_off_all: false,
            assert_kill_all: false,
            assert_modules_off: HashSet::new(),
            vip_checkers: Vec::new(),
            coverage_options: HashMap::new(),
            coverage_enabled: true,
            coverage_enabled_types: std::collections::HashSet::new(),
            coverage_report_silent: false,
            trace_snapshots: Vec::new(),
            trace_interval: None,
            trace_last_time: u64::MAX,
            glitch_window: 0,
            glitch_prev: std::collections::HashMap::new(),
            cover_line: HashMap::new(),
            cover_toggle: HashMap::new(),
            cover_branches: HashMap::new(),
            cover_fsm: HashMap::new(),
            cover_branch_counter: 0,
            coverage_model_handles: HashMap::new(),
            next_coverage_model_handle: 1,
            sequence_attempts: Vec::new(),
            recursion_depth: HashMap::new(),
            max_recursion_depth: 256,
            ast_return_pending: false,
            objection_count: 0,
            objection_triggered: false,
            uvm_objection_data: std::collections::HashMap::new(),
            jit_evaluator: Some(crate::simulator::JITEvaluator::new()),
            jit_compiler: Some(crate::simulator::JITCompiler::new().unwrap()),
            jit_stmt_compiler: None,
            use_jit_stmt: false,
            use_packed_eval: true,
            use_jit_expression: false, // Expression-level JIT: disabled by default (opt-in for stability)
            sim_arena: crate::simulator::arena::SimulationArena::with_bump_size(4 * 1024 * 1024), // 4MB initial
            sim_dag: None,
            use_dag_parallel: false,
            resource_guard: crate::simulator::guard::SimResourceGuard::from_env(),
            clock_analysis: None,
            use_cycle_fusion: false,
            cycle_based: false,
            cycle_period: 10,
            mir_jit: mivon_compiler::mir::MirJitCompiler::new(),
            use_mir_jit: true,
            diag_sink: mivon_core::diagnostics::DiagSink::new(),
            current_delta: 0,
            current_process_name: None,
            current_instance_path: None,
            cur_src_line: std::cell::Cell::new(0),
            cur_src_col: std::cell::Cell::new(0),
            signal_writers: std::collections::HashMap::new(),
            signal_write_types: std::collections::HashMap::new(),
            signal_write_count: std::collections::HashMap::new(),
            // Delta limit default 100_000 (bukan 20M) — siklus delta > 100k
            // pada SATU time step adalah tanda kombinational loop / osilasi;
            // dengan limit 20M, kasus osilasi menghabiskan berjam-jam sebelum
            // error InfiniteDelta muncul. Naikkan via set_delta_limit bila
            // desain sah membutuhkan lebih banyak.
            delta_limit: 100_000,
            osc_state_hashes: std::collections::HashSet::new(),
            osc_last_state_hash: None,
            comb_access: Vec::new(),
            comb_access_ready: false,

            timing_wheel: None,
            use_timing_wheel: false,
            sim_perf: mivon_compiler::profiling::PerfDashboard::new(),
            system_profiler: SystemProfiler::new(),
            structured_trace: None,

            cosim_state: None,
            cosim_signals: Vec::new(),
            foreign_events: Vec::new(),
            event_alloc_exceeded: false,
            signal_delays: std::collections::HashMap::new(),
            power_intent: None,
            process_body_cache: HashMap::new(),
            process_body_arcs: HashMap::new(),
            awd_batch_count: 0,
            seq_batch_parallel_count: 0,
            notimpl_warned: Default::default(),
        }
    }

    /// Batas numerik saat ini (u64::MAX bila unlimited) — kompatibilitas
    /// dengan API legacy yang masih bertipe u64.
    pub fn max_time_limit(&self) -> u64 {
        self.sim_limit.bound()
    }

    /// Buat RuntimeContext dari state engine saat ini.
    /// Menyertakan: time, delta, module, process, seed.
    pub fn runtime_context(&self) -> RuntimeContext {
        let mut ctx = RuntimeContext::new()
            .with_time(format!("{} ns", self.state.time))
            .with_delta(self.current_delta)
            .with_module(self.design.top.name.as_str());
        if let Some(ref pname) = self.current_process_name {
            ctx = ctx.with_process(pname.clone());
        }
        if let Some(ref inst) = self.current_instance_path {
            ctx = ctx.with_instance(inst.clone());
        }
        ctx
    }

    /// Cari baris source pertama yang memuat `needle` (fallback lokasi
    /// runtime saat ekspresi IR tak membawa posisi). 1-based; 0 = tak ada.
    pub fn find_source_line_containing(&self, needle: &str) -> usize {
        if needle.is_empty() {
            return 0;
        }
        if let Some(ref lines) = self.design.source_lines {
            for (i, l) in lines.iter().enumerate() {
                if l.contains(needle) {
                    return i + 1;
                }
            }
        }
        0
    }

    /// Catat posisi source terakhir yang diketahui (dari evaluasi ekspresi
    /// berposisi). Diabaikan bila line==0 (posisi tidak tersedia).
    pub fn set_cur_src_pos(&self, line: usize, col: usize) {
        if line > 0 {
            self.cur_src_line.set(line);
            self.cur_src_col.set(col);
        }
    }

    /// Posisi source terakhir yang diketahui — (0,0) bila belum ada.
    pub fn cur_src_pos(&self) -> (usize, usize) {
        (self.cur_src_line.get(), self.cur_src_col.get())
    }

    /// Lokasi source saat ini sebagai string "file:line:col" — None bila
    /// posisi belum diketahui (line==0). Dipakai emit_severity & pesan runtime
    /// lain yang tidak lewat DiagSink agar tetap menunjuk ke baris source.
    pub fn cur_src_loc_str(&self) -> Option<String> {
        let (line, col) = self.cur_src_pos();
        if line == 0 {
            return None;
        }
        let (file, display_line) = self.resolve_source_location(line);
        Some(format!("{}:{}:{}", file, display_line, col))
    }

    /// Emit diagnostic runtime ke DiagSink dengan lokasi source saat ini
    /// (file:line:col via resolve_source_location bila line>0). Level
    /// non-error/warning (Info/Note/Help/dll.) tetap dipertahankan — hanya
    /// Warning yang dipetakan ke diag_warn_at (F20).
    pub fn emit_diag(&self, level: DiagLevel, code: DiagCode, message: impl Into<String>) {
        let msg: String = message.into();
        let (line, col) = self.cur_src_pos();
        match level {
            DiagLevel::Error => {
                let _ = self.diag_error_at(code, msg, line, col);
            }
            DiagLevel::Fatal => {
                let _ = self.diag_fatal_at(code, msg, line, col);
            }
            DiagLevel::Warning => self.diag_warn_at(code, msg, line, col),
            _ => {
                // Level lain (Info/Note/Help/Bug/Debug/dll.): push dengan level
                // aslinya + snippet bila posisi tersedia (jangan coerce ke Warning).
                let mut diag = Diagnostic::new(level, code, msg)
                    .with_runtime_context(self.runtime_context())
                    .with_code_context();
                if line > 0 {
                    if let Some(ref source_lines) = self.design.source_lines {
                        if line <= source_lines.len() {
                            let source_line = &source_lines[line - 1];
                            let (file, display_line) = self.resolve_source_location(line);
                            diag = diag.with_source_snippet(SourceSnippet::new(
                                file,
                                display_line,
                                col,
                                source_line,
                            ));
                        }
                    }
                }
                self.diag_sink.push(diag);
            }
        }
    }

    /// Emit warning diagnostic ke DiagSink dengan lokasi source saat ini.
    pub fn emit_warning(&self, code: DiagCode, message: impl Into<String>) {
        let msg: String = message.into();
        let (line, col) = self.cur_src_pos();
        self.diag_warn_at(code, msg, line, col);
    }

    /// Resolve nama file sumber dari directive `` `line `` di merged source,
    /// scan mundur dari baris error (1-based). Fallback ke `source_file`.
    /// Resolve nama file + baris relatif-file dari directive `` `line `` di merged source.
    fn resolve_source_location(&self, line: usize) -> (String, usize) {
        let source_lines = self.design.source_lines.as_deref().unwrap_or(&[]);
        let default_file = self.design.source_file.as_deref().unwrap_or("<unknown>");
        mivon_core::diagnostics::resolve_source_location(source_lines, default_file, line)
    }

    /// Emit error diagnostic ke DiagSink dan return SimError dengan full context.
    pub fn diag_error(&self, code: DiagCode, message: impl Into<String>) -> SimError {
        let (line, col) = self.cur_src_pos();
        self.diag_error_at(code, message, line, col)
    }

    /// Emit error diagnostic dengan posisi source (line, col).
    pub fn diag_error_at(
        &self,
        code: DiagCode,
        message: impl Into<String>,
        line: usize,
        col: usize,
    ) -> SimError {
        let msg: String = message.into();
        let mut diag = Diagnostic::new(DiagLevel::Error, code, msg)
            .with_runtime_context(self.runtime_context())
            .with_code_context();
        // Add source snippet if source lines are available
        if line > 0 {
            if let Some(ref source_lines) = self.design.source_lines {
                if line <= source_lines.len() {
                    let source_line = &source_lines[line - 1];
                    let (file, display_line) = self.resolve_source_location(line);
                    diag = diag.with_source_snippet(SourceSnippet::new(
                        file,
                        display_line,
                        col,
                        source_line,
                    ));
                }
            }
        }
        self.diag_sink.push(diag.clone());
        SimError::Diagnostic(diag)
    }

    /// Emit warning diagnostic dengan posisi source (line, col).
    pub fn diag_warn_at(
        &self,
        code: DiagCode,
        message: impl Into<String>,
        line: usize,
        col: usize,
    ) {
        let msg: String = message.into();
        let mut diag = Diagnostic::new(DiagLevel::Warning, code, msg)
            .with_runtime_context(self.runtime_context())
            .with_code_context();
        if line > 0 {
            if let Some(ref source_lines) = self.design.source_lines {
                if line <= source_lines.len() {
                    let source_line = &source_lines[line - 1];
                    let (file, display_line) = self.resolve_source_location(line);
                    diag = diag.with_source_snippet(SourceSnippet::new(
                        file,
                        display_line,
                        col,
                        source_line,
                    ));
                }
            }
        }
        self.diag_sink.push(diag);
    }

    /// Emit fatal diagnostic ke DiagSink dan return SimError dengan full context.
    pub fn diag_fatal(&self, code: DiagCode, message: impl Into<String>) -> SimError {
        let (line, col) = self.cur_src_pos();
        self.diag_fatal_at(code, message, line, col)
    }

    /// Emit fatal diagnostic dengan posisi source.
    pub fn diag_fatal_at(
        &self,
        code: DiagCode,
        message: impl Into<String>,
        line: usize,
        col: usize,
    ) -> SimError {
        let msg: String = message.into();
        let mut diag = Diagnostic::new(DiagLevel::Fatal, code, msg)
            .with_runtime_context(self.runtime_context())
            .with_code_context();
        if line > 0 {
            if let Some(ref source_lines) = self.design.source_lines {
                if line <= source_lines.len() {
                    let source_line = &source_lines[line - 1];
                    let (file, display_line) = self.resolve_source_location(line);
                    diag = diag.with_source_snippet(SourceSnippet::new(
                        file,
                        display_line,
                        col,
                        source_line,
                    ));
                }
            }
        }
        self.diag_sink.push(diag.clone());
        SimError::Diagnostic(diag)
    }

    /// Flush diagnostics from DiagSink and return them.
    pub fn flush_diagnostics(&self) -> Vec<Diagnostic> {
        self.diag_sink.diagnostics()
    }

    pub fn set_vcd(&mut self, vcd: VcdWriter) {
        self.vcd = Some(vcd);
    }

    pub fn set_fst(&mut self, fst: FstWaveWriter) {
        self.fst = Some(fst);
    }

    pub fn set_fsdb(&mut self, fsdb: FsdbWriter) {
        self.fsdb = Some(fsdb);
    }

    pub fn set_shm(&mut self, shm: ShmWriter) {
        self.shm = Some(shm);
    }

    pub fn set_csv(&mut self, csv: CsvWaveWriter) {
        self.csv = Some(csv);
    }

    pub fn set_signal_stats(&mut self, stats: SignalStats) {
        self.signal_stats = Some(stats);
    }

    pub fn set_parallel_config(&mut self, config: ParallelConfig) {
        self.parallel_config = config;
    }

    pub fn set_parallel_delta(&mut self, enabled: bool) {
        self.parallel_config.parallel_delta = enabled;
        if enabled && self.delta_scheduler.is_none() {
            self.delta_scheduler = Some(Box::new(ParallelRegionScheduler::new()));
        } else if !enabled {
            self.delta_scheduler = None;
        }
    }

    pub fn set_use_signal_cells(&mut self, enabled: bool) {
        self.parallel_config.use_signal_cells = enabled;
    }

    pub fn set_parallel_regions(&mut self, enabled: bool) {
        self.parallel_config.parallel_regions = enabled;
        // Region parallelism requires signal cells for safe concurrent access
        if enabled {
            self.parallel_config.use_signal_cells = true;
        }
    }

    pub fn set_use_packed_eval(&mut self, enabled: bool) {
        self.use_packed_eval = enabled;
    }

    pub fn set_use_jit_expression(&mut self, enabled: bool) {
        self.use_jit_expression = enabled;
    }

    pub fn set_delta_limit(&mut self, limit: u64) {
        self.delta_limit = limit;
    }

    /// Sembunyikan laporan coverage verbose akhir-run (dipakai mivon-fuzz
    /// via `simulate_signals_with_coverage`; coverage keys tetap tersedia).
    pub fn set_coverage_report_silent(&mut self) {
        self.coverage_report_silent = true;
    }

    /// Aktifkan trace sampling per-interval-waktu (0/None = nonaktif).
    /// Snapshot sinyal top di-push ke `trace_snapshots` (opsional; dipakai
    /// mivon-fuzz fingerprint MID-SIMULATION).
    pub fn set_trace_interval(&mut self, interval: u64) {
        self.trace_snapshots.clear();
        self.trace_last_time = u64::MAX;
        self.trace_interval = if interval == 0 { None } else { Some(interval) };
    }

    /// Set glitch detection window (in time units). 0 = disabled.
    pub fn set_glitch_window(&mut self, window: u64) {
        self.glitch_window = window;
    }

    pub fn set_use_dag_parallel(&mut self, enabled: bool) {
        self.use_dag_parallel = enabled;
    }

    pub fn set_use_cycle_fusion(&mut self, enabled: bool) {
        self.use_cycle_fusion = enabled;
    }

    /// SIM-20: aktifkan mode cycle-based (`--cycle`). Desain yang tidak
    /// cocok otomatis fallback ke event-driven (pesan fallback dicetak).
    pub fn set_cycle_based(&mut self, enabled: bool) {
        self.cycle_based = enabled;
    }

    /// SIM-20: set periode clock mode cycle-based (unit waktu desain).
    pub fn set_cycle_period(&mut self, period: u64) {
        self.cycle_period = period.max(2);
    }

    pub fn set_use_mir_jit(&mut self, enabled: bool) {
        self.use_mir_jit = enabled;
    }

    pub fn set_use_jit_stmt(&mut self, enabled: bool) {
        self.use_jit_stmt = enabled;
        if enabled && self.jit_stmt_compiler.is_none() {
            self.jit_stmt_compiler = Some(JITStmtCompiler::new());
        } else if !enabled {
            self.jit_stmt_compiler = None;
        }
    }

    /// JIT-01 Stage 2: Try to compile and execute a blocking assignment using
    /// statement-level JIT. Returns Ok(true) if JIT was used, Ok(false) if
    /// fallback to interpreted needed.
    ///
    /// Currently handles simple cases: `signal = expr` where expr is a binary
    /// operation on signals/constants, and LHS is a simple signal.
    pub fn try_jit_stmt_blocking_assign(
        &mut self,
        lhs: &IrLValue,
        rhs: &IrExpr,
    ) -> Result<bool, SimError> {
        if !self.use_jit_stmt {
            return Ok(false);
        }
        if self.jit_stmt_compiler.is_none() {
            self.jit_stmt_compiler = Some(JITStmtCompiler::new());
        }
        // Use a local JITCompiler for expression compilation to avoid borrow issues
        let mut expr_compiler = crate::simulator::JITCompiler::new().unwrap();

        // Extract write signal ID from LHS
        let write_id = match lhs {
            IrLValue::Signal(id, _) => *id,
            _ => return Ok(false), // only support simple signal LHS for now
        };

        // Extract read signal IDs from RHS
        let read_ids = self.collect_signal_ids_from_expr(rhs);
        if read_ids.is_empty() && !matches!(rhs, IrExpr::Const(_)) {
            return Ok(false);
        }

        // Compile RHS expression using expression JIT
        let compiled_expr = match self.compile_expr_for_jit(rhs, &mut expr_compiler) {
            Some(e) => e,
            None => return Ok(false),
        };

        // Compile blocking assign using statement JIT
        let stmt_compiler = self.jit_stmt_compiler.as_mut().unwrap();
        let compiled_stmt =
            stmt_compiler.compile_blocking_assign(read_ids, write_id, &compiled_expr);

        // Execute compiled statement
        let mut outputs = vec![0u64; self.state.signals.len().max(write_id + 1)];
        // Read current signal values for inputs
        let mut inputs = Vec::new();
        for &id in &compiled_stmt.read_ids {
            if id < self.state.signals.len() {
                inputs.push(self.state.signals[id].to_u64());
            } else {
                inputs.push(0);
            }
        }

        let changed = (compiled_stmt.exec_fn)(&inputs, &mut outputs);

        if changed && write_id < outputs.len() {
            // Write result back
            let new_val = LogicVec::from_u64(outputs[write_id], self.state.signals[write_id].width);
            self.write_lvalue(lhs, new_val, true)?;
        }

        Ok(true)
    }

    /// Collect all signal IDs referenced in an expression
    fn collect_signal_ids_from_expr(&self, expr: &IrExpr) -> Vec<usize> {
        let mut ids = Vec::new();
        self.collect_signal_ids_rec(expr, &mut ids);
        ids.sort();
        ids.dedup();
        ids
    }

    fn collect_signal_ids_rec(&self, expr: &IrExpr, ids: &mut Vec<usize>) {
        match expr {
            IrExpr::Signal(id, _) => ids.push(*id),
            IrExpr::BinaryOp(_, lhs, rhs) => {
                self.collect_signal_ids_rec(lhs, ids);
                self.collect_signal_ids_rec(rhs, ids);
            }
            IrExpr::UnaryOp(_, operand) => {
                self.collect_signal_ids_rec(operand, ids);
            }
            IrExpr::Cond(cond, true_expr, false_expr) => {
                self.collect_signal_ids_rec(cond, ids);
                self.collect_signal_ids_rec(true_expr, ids);
                self.collect_signal_ids_rec(false_expr, ids);
            }
            IrExpr::Concat(parts) => {
                for p in parts {
                    self.collect_signal_ids_rec(p, ids);
                }
            }
            IrExpr::Replicate(_, expr) => {
                self.collect_signal_ids_rec(expr, ids);
            }
            IrExpr::FuncCall { args, .. } => {
                for arg in args {
                    self.collect_signal_ids_rec(arg, ids);
                }
            }
            IrExpr::SysFunc { args, .. } => {
                for arg in args {
                    self.collect_signal_ids_rec(arg, ids);
                }
            }
            IrExpr::ArrayIndex { sig_id, index, .. } => {
                ids.push(*sig_id);
                self.collect_signal_ids_rec(index, ids);
            }
            IrExpr::RangeSelect(sig_id, _, _) => {
                ids.push(*sig_id);
            }
            IrExpr::BitSelect(sig_id, _) => {
                ids.push(*sig_id);
            }
            IrExpr::ExprRangeSelect(base, _, _) => {
                self.collect_signal_ids_rec(base, ids);
            }
            IrExpr::ExprBitSelect(base, _) => {
                self.collect_signal_ids_rec(base, ids);
            }
            IrExpr::ExprPartSelect(base, msb, lsb) => {
                self.collect_signal_ids_rec(base, ids);
                self.collect_signal_ids_rec(msb, ids);
                self.collect_signal_ids_rec(lsb, ids);
            }
            IrExpr::MemberAccess { obj, .. } => {
                self.collect_signal_ids_rec(obj, ids);
            }
            IrExpr::MethodCall { obj, args, .. } => {
                self.collect_signal_ids_rec(obj, ids);
                for arg in args {
                    self.collect_signal_ids_rec(arg, ids);
                }
            }
            IrExpr::Inside { expr, list } => {
                self.collect_signal_ids_rec(expr, ids);
                for e in list {
                    self.collect_signal_ids_rec(e, ids);
                }
            }
            IrExpr::InsideRange { expr, lo, hi } => {
                self.collect_signal_ids_rec(expr, ids);
                self.collect_signal_ids_rec(lo, ids);
                self.collect_signal_ids_rec(hi, ids);
            }
            _ => {}
        }
    }

    /// Compile an expression for JIT using the expression JIT compiler
    fn compile_expr_for_jit(
        &self,
        expr: &IrExpr,
        compiler: &mut crate::simulator::JITCompiler,
    ) -> Option<crate::simulator::CompiledExpr> {
        match expr {
            IrExpr::Const(val) => Some(compiler.compile_const(val.to_u64(), val.width)),
            IrExpr::Signal(id, _) => {
                // For a signal read, we need to create a load expression
                // The JITCompiler doesn't directly support signal loads,
                // so we'll use a const 0 for now (placeholder)
                Some(
                    compiler.compile_const(
                        0,
                        self.state.signals.get(*id).map(|s| s.width).unwrap_or(1),
                    ),
                )
            }
            IrExpr::BinaryOp(op, lhs, rhs) => {
                let lhs_compiled = self.compile_expr_for_jit(lhs, compiler)?;
                let rhs_compiled = self.compile_expr_for_jit(rhs, compiler)?;
                let width = self.get_expr_width(lhs);
                Some(compiler.compile_binary(
                    Self::binary_op_to_str(op),
                    &lhs_compiled,
                    &rhs_compiled,
                    width,
                ))
            }
            IrExpr::UnaryOp(op, operand) => {
                let op_compiled = self.compile_expr_for_jit(operand, compiler)?;
                let width = self.get_expr_width(operand);
                Some(compiler.compile_unary(Self::unary_op_to_str(op), &op_compiled, width))
            }
            _ => None,
        }
    }

    /// Get the width of an expression
    fn get_expr_width(&self, expr: &IrExpr) -> usize {
        match expr {
            IrExpr::Const(val) => val.width,
            IrExpr::Signal(_, w) => *w,
            IrExpr::BinaryOp(_, lhs, _) | IrExpr::UnaryOp(_, lhs) => self.get_expr_width(lhs),
            _ => 1,
        }
    }

    /// Convert BinaryIrOp to string for JITCompiler
    fn binary_op_to_str(op: &BinaryIrOp) -> &'static str {
        use mivon_ir::BinaryIrOp::*;
        match op {
            Add => "+",
            Sub => "-",
            Mul => "*",
            Div => "/",
            Mod => "%",
            Power => "**",
            Eq => "==",
            Neq => "!=",
            CaseEq => "===",
            CaseNeq => "!==",
            EqWild => "==",
            NeqWild => "!=",
            Lt => "<",
            Le => "<=",
            Gt => ">",
            Ge => ">=",
            BitAnd => "&",
            BitOr => "|",
            BitXor => "^",
            BitXnor => "~^",
            Shl => "<<",
            Shr => ">>",
            Sshl => "<<",
            Sshr => ">>",
            ShlStream => "<<<=",
            SshrStream => ">>>=",
            LogicalAnd => "&&",
            LogicalOr => "||",
        }
    }

    /// Convert UnaryIrOp to string for JITCompiler
    fn unary_op_to_str(op: &UnaryIrOp) -> &'static str {
        use mivon_ir::UnaryIrOp::*;
        match op {
            Plus => "+",
            Minus => "-",
            Not => "!",
            BitNot => "~",
            RedAnd => "&",
            RedNand => "~&",
            RedOr => "|",
            RedNor => "~|",
            RedXor => "^",
            RedXnor => "~^",
        }
    }

    /// SIM-18: aktifkan auto-checkpoint (crash recovery) — simpan state tiap
    /// `interval` cycle ke `path`. `interval=0` menonaktifkan.
    pub fn set_auto_checkpoint(&mut self, path: &str, interval: u64) {
        if interval == 0 {
            self.auto_checkpoint = None;
        } else {
            self.auto_checkpoint = Some((path.to_string(), interval));
        }
    }

    /// Ensure the events Vec is large enough to hold events at time `t`.
    /// Indeks relatif terhadap `events_base` (lihat `retire_events`).
    ///
    /// Guard OOM: delay ekstrem (`#9000000000000000000`) meminta resize
    /// miliaran slot → capacity-overflow panic / alokasi puluhan GB.
    /// Melebihi MAX_EVENT_SPAN → set `event_alloc_exceeded` (run loop akan
    /// abort dengan diagnostic), TIDAK mengalokasi.
    pub fn ensure_events(&mut self, t: usize) {
        let idx = t - self.events_base;
        if idx >= self.events.len() {
            if idx > crate::simulator::engine::MAX_EVENT_SPAN {
                self.event_alloc_exceeded = true;
                return;
            }
            self.events.resize(idx + 1, Vec::new());
        }
    }

    /// PERF-05: ambil seluruh event pada `region` untuk time step `t` dengan
    /// MEMINDAHKAN (bukan clone) dan memakai ulang buffer `region_scratch`.
    /// Urutan penyisipan dipertahankan; event region lain tetap di slot.
    fn take_region_events(&mut self, t: usize, region: EventRegion) -> Vec<RegionEvent> {
        let mut taken = std::mem::take(&mut self.region_scratch);
        taken.clear();
        let Some(idx) = t.checked_sub(self.events_base) else {
            return taken;
        };
        if idx >= self.events.len() {
            return taken;
        }
        let mut keep = std::mem::take(&mut self.region_keep_scratch);
        keep.clear();
        for re in self.events[idx].drain(..) {
            if re.region == region {
                taken.push(re);
            } else {
                keep.push(re);
            }
        }
        // Slot mengambil buffer keep; buffer lama (kosong) masuk daur ulang.
        std::mem::swap(&mut self.events[idx], &mut keep);
        self.region_keep_scratch = keep;
        taken
    }

    /// PERF-05: kembalikan buffer (beserta kapasitasnya) agar delta berikutnya
    /// tidak mengalokasikan Vec baru.
    fn recycle_region_events(&mut self, mut buf: Vec<RegionEvent>) {
        buf.clear();
        if buf.capacity() > self.region_scratch.capacity() {
            self.region_scratch = buf;
        }
    }

    /// Process a batch of events in parallel using rayon.
    /// Requires `parallel_regions` config and `use_signal_cells` for thread safety.
    /// Falls back to sequential processing if conditions not met.
    fn process_events_parallel(
        &mut self,
        events: Vec<RegionEvent>,
        t: usize,
    ) -> Result<(), SimError> {
        if events.is_empty() {
            return Ok(());
        }

        // Hot path: process evaluation = execute cycles
        self.system_profiler
            .add_hot_path(HotPathPart::Execute, events.len() as u64);

        // Structured trace: record process execution events
        if let Some(ref mut trace) = self.structured_trace {
            for re in &events {
                let pid = match re.event {
                    EventKind::EvalProcess(pid) => pid as u64,
                    _ => 0,
                };
                trace.record(crate::simulator::engine::structured_trace::TraceEvent::cpu(
                    self.state.time,
                    self.state.time,
                    "process",
                    pid,
                ));
            }
        }

        // If parallel_regions not enabled or not enough events, process sequentially
        if !self.parallel_config.parallel_regions
            || !self.parallel_config.use_signal_cells
            || events.len() < self.parallel_config.min_processes_parallel
        {
            for re in events {
                self.process_event(re.event, t)?;
            }
            return Ok(());
        }

        // Process events sequentially but with parallel signal access via signal_cells
        // Full parallel event processing would require refactoring process_event
        // to separate read/write phases and collect side effects.
        for re in events {
            self.process_event(re.event, t)?;
        }
        Ok(())
    }

    /// Reclaim slot event untuk time step `processed` setelah selesai diproses.
    /// 1) Bebaskan alokasi inner Vec slot yang sudah lewat.
    /// 2) Periodik: buang slot-slot leading yang sudah retired sehingga `events`
    ///    tidak tumbuh O(max_time). Aman karena event selalu dijadwalkan pada
    ///    waktu >= waktu saat ini (delay `#0`/`#N` tidak pernah ke masa lalu).
    pub fn retire_events(&mut self, processed: usize) {
        let idx = processed - self.events_base;
        if idx < self.events.len() {
            self.events[idx] = Vec::new();
        }
        if idx >= EVENT_COMPACT_THRESHOLD {
            self.events.drain(..idx);
            self.events_base += idx;
        }
    }

    /// Alokasikan slot ForkGroup — reuse slot retired bila ada (anti-leak
    /// untuk fork di dalam loop).
    pub(crate) fn alloc_fork_group(
        &mut self,
        remaining: usize,
        continuation: Vec<IrStmt>,
        reclaimable: bool,
        label: Option<Symbol>,
    ) -> usize {
        let spawner = self.current_process_name.clone();
        if let Some(fid) = self.fork_free.pop() {
            self.fork_groups[fid] = ForkGroup {
                remaining,
                continuation,
                fired: false,
                active: true,
                reclaimable,
                spawner,
                disabled: false,
                label,
            };
            fid
        } else {
            let fid = self.fork_groups.len();
            self.fork_groups.push(ForkGroup {
                remaining,
                continuation,
                fired: false,
                active: true,
                reclaimable,
                spawner,
                disabled: false,
                label,
            });
            fid
        }
    }

    /// F47: `disable <label>` atas fork berlabel — tandai SEMUA fork group
    /// aktif yang labelnya `name` sebagai `disabled` (seluruh branch mati saat
    /// resume, bukan hanya branch pemanggil). Return true bila ada group yang
    /// cocok (pemanggil harus berhenti juga — ia berada di dalam group itu).
    pub(crate) fn disable_fork_by_label(&mut self, name: Symbol) -> bool {
        let mut hit = false;
        for g in self.fork_groups.iter_mut() {
            if g.active && !g.disabled && g.label == Some(name) {
                g.disabled = true;
                hit = true;
            }
        }
        hit
    }

    /// Retire ForkGroup yang sudah selesai: free continuation, tandai non-aktif,
    /// kembalikan slot ke free list. Idempoten (guard `active`).
    pub(crate) fn retire_fork_group(&mut self, fid: usize) {
        if fid < self.fork_groups.len() && self.fork_groups[fid].active {
            let g = &mut self.fork_groups[fid];
            g.active = false;
            g.fired = true;
            g.remaining = 0;
            g.continuation.clear();
            self.fork_free.push(fid);
        }
    }

    /// Decrement counter branch fork. Dipanggil hanya saat satu branch BENAR-BENAR
    /// selesai (all_consumed). Bila semua branch selesai, finish fork.
    pub(crate) fn fork_decrement(&mut self, fid: usize) -> Result<(), SimError> {
        if fid >= self.fork_groups.len() || !self.fork_groups[fid].active {
            return Ok(());
        }
        if self.fork_groups[fid].remaining > 0 {
            self.fork_groups[fid].remaining -= 1;
        }
        self.fork_finish(fid)
    }

    /// Finalisasi fork saat remaining == 0: eksekusi continuation (sekali via
    /// `fired`), lalu reclaim slot bila aman (reclaimable) atau hanya free
    /// continuation untuk JoinAny.
    pub(crate) fn fork_finish(&mut self, fid: usize) -> Result<(), SimError> {
        if fid >= self.fork_groups.len() || !self.fork_groups[fid].active {
            return Ok(());
        }
        if self.fork_groups[fid].remaining > 0 {
            return Ok(());
        }
        if !self.fork_groups[fid].fired {
            self.fork_groups[fid].fired = true;
            // F21: continuation AST (`fork join` di task/method UVM) disimpan
            // terpisah di ast_fork_cont — ForkGroup.continuation hanya Vec<IrStmt>.
            if let Some(ast_cont) = self.ast_fork_cont.remove(&fid) {
                if !ast_cont.is_empty() {
                    self.evaluate_ast_block_with_delay_fork(&ast_cont, None)?;
                    // F35 review: return di continuation fork (illegal SV)
                    // menandai ast_return_pending — clear agar tidak bocor.
                    self.ast_return_pending = false;
                }
            } else {
                let cont = std::mem::take(&mut self.fork_groups[fid].continuation);
                if !cont.is_empty() {
                    self.evaluate_block_with_delay_fork(&cont, None)?;
                }
            }
        }
        // LANG-29: group ini baru saja selesai — resume `wait fork` yang
        // menunggunya (bila semua fid yang ditunggu sudah selesai).
        self.check_wait_forks(fid)?;
        if self.fork_groups[fid].reclaimable {
            self.retire_fork_group(fid);
        } else {
            self.fork_groups[fid].continuation.clear();
        }
        Ok(())
    }

    /// LANG-29: pilih fork group yang masih berjalan (remaining > 0, active)
    /// milik proses ini (`spawner == current_process_name`). Group JoinAny yang
    /// sudah selesai (remaining==0) TIDAK ikut — branch yang kalah balapan tidak
    /// dilacak (keterbatasan akuntansi fork engine).
    pub(crate) fn active_fork_groups_for_current_process(&self) -> Vec<usize> {
        let pname = self.current_process_name.clone();
        self.fork_groups
            .iter()
            .enumerate()
            .filter(|(_, g)| {
                g.active && g.remaining > 0 && g.spawner.as_deref() == pname.as_deref()
            })
            .map(|(fid, _)| fid)
            .collect()
    }

    /// LANG-32/33: cek apakah constraint block aktif. Block STATIC dicek di
    /// `static_constraint_modes` (key class+block — global antar semua
    /// instance, IEEE 1800-2017 §18.5.10); block biasa dicek di
    /// `constraint_modes` (key obj+block). Absen = enabled (default).
    pub(crate) fn constraint_block_enabled(
        &self,
        obj_id: ObjId,
        class_name: Symbol,
        block_name: Symbol,
        is_static: bool,
    ) -> bool {
        if is_static {
            self.static_constraint_modes
                .get(&(class_name, block_name))
                .copied()
                .unwrap_or(true)
        } else {
            self.constraint_modes
                .get(&(obj_id, block_name))
                .copied()
                .unwrap_or(true)
        }
    }

    /// LANG-29: pangkas fid yang sudah selesai dari semua `wait fork` yang
    /// menunggu; entry yang kehabisan fid di-resume (kontinuasi IR atau AST).
    fn check_wait_forks(&mut self, fid: usize) -> Result<(), SimError> {
        let mut resumed: Vec<WaitForkState> = Vec::new();
        let mut remaining = Vec::new();
        for mut wf in std::mem::take(&mut self.pending_wait_forks) {
            wf.fids.retain(|&f| f != fid);
            if wf.fids.is_empty() {
                resumed.push(wf);
            } else {
                remaining.push(wf);
            }
        }
        // Kontinuasi `wait fork` baru yang didaftarkan saat resume — jangan timpa.
        let newly_pushed = std::mem::take(&mut self.pending_wait_forks);
        remaining.extend(newly_pushed);
        self.pending_wait_forks = remaining;
        for wf in resumed {
            // LANG-29: restore nama proses pemilik wait fork — fork_finish
            // berjalan di luar EvalProcess sehingga current_process_name bisa
            // menunjuk proses lain.
            if let Some(pn) = &wf.process_name {
                self.current_process_name = Some(pn.clone());
            }
            if !wf.ast_continuation.is_empty() {
                // Jalur AST (task/method): restore konteks sebelum resume.
                let old_this = self.current_this;
                let old_method = self.current_method;
                let _old_locals = std::mem::replace(&mut self.method_locals, wf.locals.clone());
                self.current_this = wf.this;
                self.current_method = wf.method;
                let completed =
                    self.evaluate_ast_block_with_delay_fork(&wf.ast_continuation, None)?;
                self.ast_return_pending = false;
                if completed {
                    let keep = wf.base_len.saturating_sub(1).min(self.method_locals.len());
                    self.method_locals.truncate(keep);
                    self.current_this = old_this;
                    self.current_method = old_method;
                }
            } else if !wf.continuation.is_empty() {
                self.evaluate_block_with_delay_fork(&wf.continuation, None)?;
            }
        }
        Ok(())
    }

    /// Push an event at time `t` with dynamic allocation.
    /// When `use_timing_wheel` is enabled, events at future times (t > current_time)
    /// are stored in the hierarchical timing wheel for O(1) scheduling.
    /// Events at the current time are still stored in `events[t]` directly
    /// so the delta loop can process them without wheel advance overhead.
    pub fn push_event(&mut self, t: usize, event: RegionEvent) {
        if self.use_timing_wheel {
            if let Some(ref mut wheel) = self.timing_wheel {
                let current = self.state.time as usize;
                if t > current {
                    // Future event — store in timing wheel
                    wheel.add_event(t, event.region, event.event);
                    return;
                }
                // Current or past time — fall through to events[t]
            }
        }
        let idx = t - self.events_base;
        if idx >= self.events.len() {
            self.ensure_events(t);
            // ensure_events bisa menolak (span ekstrem) — jangan index.
            if idx >= self.events.len() {
                return;
            }
        }
        self.events[t - self.events_base].push(event);
    }

    /// Enable the hierarchical timing wheel for O(1) event scheduling.
    /// Call before run(). Allocates the wheel on first use.
    pub fn set_use_timing_wheel(&mut self, enabled: bool) {
        self.use_timing_wheel = enabled;
        if enabled && self.timing_wheel.is_none() {
            self.timing_wheel = Some(
                crate::simulator::engine::scheduler::timing_wheel::HierarchicalTimingWheel::new(),
            );
        }
    }

    /// Cek flag pembatalan eksternal (GUI "Stop"). Dipanggil di run loop.
    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag
            .as_ref()
            .is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Check if src_class is same as or subclass of dest_class.
    /// Used by $cast for dynamic class handle casting.
    pub(crate) fn is_subclass_or_same(&self, src_class: Symbol, dest_class: Symbol) -> bool {
        if src_class == dest_class {
            return true;
        }
        // Walk up the inheritance chain
        let mut current = src_class;
        while let Some(class_def) = self.design.classes.get(&current) {
            if let Some(parent) = class_def.extends {
                if parent == dest_class {
                    return true;
                }
                current = parent;
            } else {
                break;
            }
        }
        false
    }

    /// Queue a foreign event (VPI/VHPI/PLI/DPI) for processing in the scheduler.
    /// Events are processed in the appropriate IEEE 1800 region.
    pub fn queue_foreign_event(&mut self, event: ForeignEvent) {
        self.foreign_events.push(event);
    }

    /// Queue multiple foreign events at once.
    pub fn queue_foreign_events(&mut self, events: Vec<ForeignEvent>) {
        self.foreign_events.extend(events);
    }

    pub fn run(&mut self) -> Result<(), SimError> {
        // ── VPI: Register engine for VPI callbacks ──
        crate::vpi::set_vpi_engine(self);
        crate::vpi::callback::dispatch_start_of_simulation();
        // ── VHPI (IEEE 1076-2008): engine hook — library VHDL eksternal
        // membutuhkan akses object Mivon selama sim (vhpi_handle_by_name dll).
        crate::vhpi::object::set_vhpi_engine(self);
        crate::vhpi::api::dispatch_start_of_simulation();
        // Guard: pastikan VPI/VHPI engine ter-deregistrasi di semua path
        // keluar `run()` (lihat ForeignEngineGuard).
        let _foreign_engine_guard = crate::foreign::ForeignEngineGuard;

        self.initialize_time_zero()?;
        // F19: auto-detect fase UVM HANYA bila source TIDAK memanggil
        // run_test() eksplisit. Sebelumnya execute_phases() selalu dipanggil
        // di sini (sebelum event loop) dan menang duluan: class phase dipilih
        // asal dari iterasi HashMap, lalu guard uvm_phases_started memblokir
        // `initial run_test("my_test")` — test build_phase (mis. berisi
        // uvm_config_db::set) tidak pernah dieksekusi. Deteksi eksplisit
        // membuat run_test user menang; tanpa run_test, auto-detect tetap jalan.
        if !self.design_has_explicit_run_test() {
            self.execute_phases()?;
        }

        // ── Register thread-local arena untuk zero-deallocation ──
        // Semua LogicVec::new(), fill(), from_u64() otomatis alokasi dari arena
        // selama event loop berjalan. Tidak perlu ubah evaluate_expr() call sites.
        crate::simulator::arena::set_thread_arena(Some(&mut self.sim_arena));
        // RAII guard: arena di-deregister otomatis saat run() keluar (termasuk
        // early-return error) — cegah pointer menggantung ke sim_arena.
        let _arena_guard = crate::simulator::arena::ArenaGuard;

        // ── Build DAG untuk parallel process evaluation ──
        // Hanya untuk Combinational/CombReactive processes yang aman di-paralelkan.
        if self.use_dag_parallel && self.sim_dag.is_none() {
            let dag = crate::scheduler::SimulationDag::build(&self.design);
            if dag.num_processes() > 0 {
                let n_layers = dag.num_layers();
                let avg_par = dag.avg_parallelism();
                eprintln!(
                    "DAG: {} processes, {} layers, avg {:.1} parallelism",
                    dag.num_processes(),
                    n_layers,
                    avg_par
                );
                self.sim_dag = Some(dag);
            }
        }

        // ── Build clock domains untuk cycle-based simulation fusion ──
        if self.use_cycle_fusion && self.clock_analysis.is_none() {
            let analysis = crate::scheduler::ClockDomainAnalysis::analyze(&self.design);
            if analysis.num_domains() > 0 {
                eprintln!(
                    "Cycle fusion: {} clock domains, {} processes fused",
                    analysis.num_domains(),
                    analysis.num_fused_processes(),
                );
                self.clock_analysis = Some(analysis);
            }
        }

        // ── Start co-simulation server if configured ──
        if let Some(ref cosim_state) = self.cosim_state {
            if let Ok(mut cs) = cosim_state.lock() {
                cs.current_time = self.state.time;
            }
        }

        // ── Build process body cache for DAG parallel eval ──
        // Par-03: Arc body sharing — body di-clone DALAM Arc sekali per sim,
        // lalu dibagi murah (Arc::clone) ke DAG layer maupun evaluasi
        // clock-domain (dulu: deep clone Vec body per evaluasi domain).
        // Dibangun SELALU: jalur clock-domain memakainya terlepas dari
        // jalur DAG parallel.
        // Par-02 tahap 6: AlwaysWithDelay (always #N) ikut di-cache agar
        // SeqCand::classify bisa mengklasifikasi body-nya utk batch AWD.
        self.process_body_arcs.clear();
        for (pid, process) in self.design.top.processes.iter().enumerate() {
            let body = match process {
                Process::Combinational { body, .. }
                | Process::CombReactive { body, .. }
                | Process::Initial { body, .. }
                | Process::Sequential { body, .. }
                | Process::AlwaysWithDelay { body, .. } => body,
                _ => continue,
            };
            let arc = std::sync::Arc::new(body.clone());
            self.process_body_arcs.insert(pid, arc);
        }
        if self.use_dag_parallel {
            self.process_body_cache.clear();
            for (pid, process) in self.design.top.processes.iter().enumerate() {
                if crate::scheduler::sim_dag::is_process_parallelizable(process) {
                    if let Some(a) = self.process_body_arcs.get(&pid) {
                        self.process_body_cache
                            .insert(pid, std::sync::Arc::clone(a));
                    }
                }
            }
        }

        // ── Progress + stall detection ──
        // Laporan berkala tiap `PROGRESS_INTERVAL` tick ke stderr; deteksi
        // stall: tidak ada event yang diproses selama `STALL_WALL_LIMIT`
        // wall-clock → peringatan (bukan langsung mematikan simulasi).
        let progress_interval: u64 = 1_000_000;
        let stall_wall_limit = std::time::Duration::from_secs(10);
        /// Interval pemeriksaan quiescence (amortisasi scan slot events).
        const QUIESCENCE_CHECK_INTERVAL: u64 = 16;
        let mut last_report_wall = std::time::Instant::now();
        let mut last_active_wall = std::time::Instant::now();
        let mut stall_warned = false;

        // ── SIM-20: cycle-based simulation mode (opt-in --cycle) ──
        // Clock didrive internal scheduler tanpa iterasi delta; desain yang
        // tidak cocok (multi-clock, timed wait) → Ok(false) → fallback
        // event-driven di bawah. End-of-run cleanup (final blocks, reports,
        // VPI/VHPI cleanup) TETAP jalan lewat tail run() yang sama.
        let mut cycle_mode_done = false;
        if self.cycle_based {
            cycle_mode_done = crate::simulator::engine::cycle_based::run_cycle_based(self)?;
        }

        while !cycle_mode_done
            && self.running
            && self.sim_limit.allows(self.state.time)
            && !self.is_cancelled()
        {
            let step_start_events = self.sim_perf.counters.events_processed;
            let t = self.state.time as usize;

            // ── Guard HANG-1: zero-advance time-step revisit (BUG FIX fuZZ) ──
            // `#0`/zero-delay di dalam loop (`forever #0 clk = ~clk`) tidak
            // pernah maju waktu; event-nya diproses di iterasi OUTER berikutnya
            // (delta_count di-reset tiap iterasi, line 1034) sehingga delta-limit
            // 100k tidak pernah kena → simulasi hang sejati (>12s, terkonfirmasi
            // fuzz MV: `forever { #0 clk = ~clk }`). Guard: akumulasi revisit
            // SAME-TIME; lewat delta_limit → InfiniteDelta (sama dgn delta-kap).
            if t as u64 == self.last_processed_t {
                self.same_time_revisits += 1;
                if self.same_time_revisits > self.delta_limit {
                    let mut diag = Diagnostic::new(
                        DiagLevel::Error,
                        DiagCode::InfiniteDelta,
                        format!(
                            "simulation exceeded zero-advance time-step limit ({}) at time {} — kemungkinan loop dengan `#0`/delay nol tanpa time advance (mis. `forever #0 clk = ~clk`). Periksa desain atau naikkan limit via set_delta_limit()",
                            self.delta_limit, self.state.time
                        ),
                    );
                    diag = diag.with_runtime_context(
                        RuntimeContext::new()
                            .with_time(format!("{} ns", self.state.time))
                            .with_delta(self.same_time_revisits)
                            .with_module(self.current_instance_path.as_deref().unwrap_or("top")),
                    );
                    return Err(SimError::Diagnostic(diag));
                }
            } else {
                self.same_time_revisits = 0;
                self.last_processed_t = t as u64;
            }

            // ── Layer resource guard (MIVON-SIM-34): poll RSS tiap interval
            // untuk mencegah kernel OOM-kill pada design besar (OpenTitan).
            if self.resource_guard.is_enabled()
                && (t as u64).is_multiple_of(self.resource_guard.check_interval())
            {
                self.resource_guard.poll(self.state.time, t as u64)?;
            }

            // ── Guard: event di luar jendela alokasi → abort graceful ──
            if self.event_alloc_exceeded {
                return Err(SimError::with_diag(
                    DiagCode::InternalError,
                    format!(
                        "delay/event scheduled beyond MAX_EVENT_SPAN ({} ticks from current window) \
                         — gunakan delay lebih kecil atau aktifkan timing wheel",
                        10_000_000
                    ),
                ));
            }
            let base = self.events_base;

            // ── Timing wheel: advance to current time ──
            // Populates events[t] with all events scheduled for this time step
            // from the hierarchical timing wheel. Only uses wheel if enabled.
            if self.use_timing_wheel {
                if let Some(ref mut wheel) = self.timing_wheel {
                    let wheel_events = wheel.advance(t);
                    if !wheel_events.is_empty() {
                        self.ensure_events(t);
                        self.events[t - base].extend(wheel_events);
                    }
                }
            }

            // ── DPI: update thread-local scope path and simulation time ──
            #[cfg(feature = "dpi")]
            if let Some(ref path) = self.current_instance_path {
                crate::simulator::dpi::set_current_dpi_scope(path);
            }
            #[cfg(feature = "dpi")]
            crate::simulator::dpi::set_current_dpi_time(self.state.time);

            // ── Zero-deallocation: reset cycle arena (O(1) — bump pointer reset) ──
            self.sim_arena.reset_cycle();

            // Anti-RSS-akumulasi arena glibc pada mesin kecil: trim free pages
            // periodik (overhead <ms, hanya saat arena punya sisa besar).
            #[cfg(all(target_os = "linux", not(target_env = "musl")))]
            if self.current_delta.is_multiple_of(60_000) {
                unsafe { libc::malloc_trim(0) };
            }

            // ── Preponed region: initial snapshot for edge detection ──
            // Updated every delta cycle for correct edge detection (Sched-04 fix).
            // Sinyal ultra-lebar di-snapshot LAZY (tanpa materialisasi) —
            // clone penuh 1.5e9 bit tiap delta = OOM (preponed + signal +
            // seq_history × N salinan hidup).
            let num_sigs = self.state.signals.len();
            let mut snapshot = Vec::with_capacity(num_sigs);
            for i in 0..num_sigs {
                snapshot.push(self.state.snapshot_signal(i));
            }
            // PERF-03: satu Vec per time step, dibagi lewat Arc ke
            // preponed/signal/seq_history (dulu 2 clone penuh + 1 move).
            let snapshot = std::sync::Arc::new(snapshot);
            self.preponed_snapshot = Some(std::sync::Arc::clone(&snapshot));
            self.signal_snapshot = Some(std::sync::Arc::clone(&snapshot));
            // Simpan ke history untuk evaluator sequence temporal (##N)
            self.signal_seq_history.push_front(snapshot);
            const MAX_SEQ_DEPTH: usize = 8;
            while self.signal_seq_history.len() > MAX_SEQ_DEPTH {
                self.signal_seq_history.pop_back();
            }
            // SIM-30: coverage snapshot hanya di-capture di awal time step (tidak
            // di-refresh per delta). Diff-nya vs state akhir dipakai untuk toggle/FSM
            // coverage — kalau ikut signal_snapshot (refresh per delta), diff selalu kosong.
            // Gate: hanya clone saat Toggle/FSM coverage aktif (set kosong = semua tipe
            // aktif). Hindari O(N) clone per time step saat coverage tak dipakai.
            let need_cov_snap = self.coverage_enabled
                && (self.coverage_enabled_types.is_empty()
                    || self.coverage_enabled_types.contains(&CoverageType::Toggle)
                    || self.coverage_enabled_types.contains(&CoverageType::Fsm));
            self.coverage_snapshot = if need_cov_snap {
                self.signal_snapshot.clone()
            } else {
                None
            };

            self.dump_vcd_time()?;
            self.dump_fst_time()?;
            self.dump_fsdb_time()?;
            self.dump_shm_time()?;

            // ── IEEE 1800 stratified event loop ──
            self.sim_perf.counters.time_steps += 1;
            self.system_profiler.add_cycles(ProfileComponent::Cpu, 1);
            let mut delta_count = 0u64;
            crate::dbg_sim!(
                1,
                "time-step {} delta-loop start (events[same-time]={})",
                t,
                self.events.len()
            );
            loop {
                self.sim_perf.counters.delta_cycles += 1;
                crate::dbg_sim!(3, "t={} delta={} region-loop", t, delta_count);
                let mut activity = false;
                let mut deltas: Vec<SignalId> = Vec::new();

                for &region in &IEEE_REGIONS[..] {
                    match region {
                        EventRegion::Preponed => {
                            // Already handled above — skip during re-circulation
                        }
                        EventRegion::PreActive
                        | EventRegion::PreNba
                        | EventRegion::PostNba
                        | EventRegion::PreObserved
                        | EventRegion::PostObserved
                        | EventRegion::PostReactive => {
                            // PLI regions: process any events in this region
                            self.ensure_events(t);
                            loop {
                                let batch = self.take_region_events(t, region);
                                self.sim_perf.counters.events_processed += batch.len() as u64;
                                if batch.is_empty() {
                                    self.recycle_region_events(batch);
                                    break;
                                }
                                activity = true;
                                self.process_events_parallel(batch.clone(), t)?;
                            }
                        }
                        EventRegion::Postponed => {
                            // Postponed region: process once per time step, does NOT re-circulate
                            self.ensure_events(t);
                            let batch = self.take_region_events(t, EventRegion::Postponed);
                            if !batch.is_empty() {
                                activity = true;
                                self.process_events_parallel(batch.clone(), t)?;
                            }
                            self.recycle_region_events(batch);
                        }
                        EventRegion::Observed => {
                            // Observed region: evaluate concurrent assertions (SVA).
                            // Process any assertion-evaluation events scheduled here.
                            self.ensure_events(t);
                            loop {
                                let batch = self.take_region_events(t, EventRegion::Observed);
                                if batch.is_empty() {
                                    self.recycle_region_events(batch);
                                    break;
                                }
                                activity = true;
                                self.process_events_parallel(batch.clone(), t)?;
                            }
                        }
                        EventRegion::Active | EventRegion::Inactive => {
                            self.ensure_events(t);
                            loop {
                                let mut events = self.take_region_events(t, region);
                                self.sim_perf.counters.events_processed += events.len() as u64;
                                if events.is_empty() {
                                    self.recycle_region_events(events);
                                    break;
                                }
                                activity = true;

                                // ── Par-02 tahap 6: batch AlwaysWithDelay ──
                                // Hanya bila SELURUH event Active pada delta ini
                                // adalah EvalProcess AlwaysWithDelay (mis. banyak
                                // clock generator `always #5` dgn delay sama).
                                // Campuran dgn event lain → serial: urutan insertion
                                // antar event bermakna, batch mengubah visibilitas
                                // tulis (snapshot) relatif event lain.
                                let mut awd_batched = false;
                                if self.use_dag_parallel && events.len() >= 2 {
                                    let mut pids: Vec<usize> = Vec::with_capacity(events.len());
                                    let mut all_awd = true;
                                    for re in &events {
                                        match re.event {
                                            EventKind::EvalProcess(pid)
                                                if matches!(
                                                    self.design.top.processes.get(pid),
                                                    Some(Process::AlwaysWithDelay { .. })
                                                ) =>
                                            {
                                                pids.push(pid);
                                            }
                                            _ => {
                                                all_awd = false;
                                                break;
                                            }
                                        }
                                    }
                                    if all_awd && self.run_awd_batch(&pids, t)? {
                                        self.sim_perf.counters.processes_evaluated +=
                                            pids.len() as u64;
                                        awd_batched = true;
                                    }
                                }

                                // ── DAG-Parallel: batch EvalProcess events ──
                                // Hanya Combinational/CombReactive/Initial yang aman
                                // di-paralelkan. Sequential dan Final butuh event
                                // loop semantics (clock edges).
                                if awd_batched {
                                    // Sudah dievaluasi + dijadwalkan ulang oleh
                                    // run_awd_batch.
                                } else if self.use_dag_parallel && self.sim_dag.is_some() {
                                    let mut eval_pids: Vec<usize> = Vec::new();
                                    let mut other_events: Vec<RegionEvent> = Vec::new();
                                    for re in events.drain(..) {
                                        if let EventKind::EvalProcess(pid) = re.event {
                                            if pid < self.design.top.processes.len() && {
                                                // Safe access with bounds check
                                                let process = self
                                                    .design
                                                    .top
                                                    .processes
                                                    .get(pid)
                                                    .expect(
                                                    "process pid bounds check failed in DAG loop",
                                                );
                                                crate::scheduler::is_process_parallelizable(process)
                                            } {
                                                eval_pids.push(pid);
                                            } else {
                                                other_events.push(re);
                                            }
                                        } else {
                                            other_events.push(re);
                                        }
                                    }

                                    // Process non-EvalProcess events (sequential, initial, always-with-delay)
                                    // TERLEBIH DAHULU: initial menulis input
                                    // (mis. `a = 8'hF0`) yang DIBACA process comb
                                    // parallel di delta yg sama — snapshot comb
                                    // harus dapat nilai BARU. Reorder parallel-
                                    // dulu (percobaan utk reset-counter) SILAH
                                    // SAAT comb membaca initial-write: comb
                                    // baca stale (0/X) → hasil salah (generate
                                    // `b[i]=~a[i]` DAG=0 vs default=15).
                                    // Reset-counter justru ter-fix oleh
                                    // initial-timing-serial (EventControl/Delay
                                    // → is_process_parallelizable=false), bukan
                                    // urutan ini.
                                    for re in other_events {
                                        self.process_event(re.event, t)?;
                                    }

                                    // Process EvalProcess events via DAG parallel
                                    if !eval_pids.is_empty() {
                                        // SIM-25: jalur DAG-parallel tidak lewat
                                        // process_event → hitung di sini agar counter
                                        // processes_evaluated akurat.
                                        self.sim_perf.counters.processes_evaluated +=
                                            eval_pids.len() as u64;
                                        self.evaluate_eval_processes_parallel(&eval_pids)?;
                                    }
                                } else if self.use_dag_parallel {
                                    // ARSITEKTUR-03 Stage 1: parallel write-disjoint
                                    // EvalProcess events via rayon (tanpa DAG layers).
                                    let mut eval_pids: Vec<usize> = Vec::new();
                                    let mut other_events: Vec<RegionEvent> = Vec::new();
                                    for re in events.drain(..) {
                                        match re.event {
                                            EventKind::EvalProcess(pid) => {
                                                eval_pids.push(pid);
                                            }
                                            _ => {
                                                other_events.push(re);
                                            }
                                        }
                                    }
                                    // Non-EvalProcess events: serial (urutan insertion bermakna)
                                    for re in other_events {
                                        self.process_event(re.event, t)?;
                                    }
                                    // EvalProcess events: parallel write-disjoint via rayon
                                    if !eval_pids.is_empty() {
                                        self.sim_perf.counters.events_processed +=
                                            eval_pids.len() as u64;
                                        self.run_eval_processes_write_parallel(&eval_pids)?;
                                    }
                                } else {
                                    // Sequential: process all events one by one
                                    for re in events.drain(..) {
                                        self.process_event(re.event, t)?;
                                    }
                                }

                                // Inactive re-drains; Active drains once (outer loop
                                // re-circulates if new events appear later)
                                if region == EventRegion::Active {
                                    // LANG-51: pending blocking @(posedge ...) harus
                                    // dicek PADA delta yang sama dgn perubahan sinyal.
                                    // Tanpa ini, perubahan yang di-commit di Active
                                    // (mis. clock dari child via hier port conn)
                                    // hilang: deltas di-reset sebelum Reactive jalan,
                                    // posedge 0→1 tak pernah terlihat oleh event yang
                                    // menunggu (bug hier port conn — LANG-51).
                                    if !self.pending_events.is_empty()
                                        && !deltas.is_empty()
                                        && self.process_pending_events(&deltas)?
                                    {
                                        activity = true;
                                    }
                                    self.recycle_region_events(events);
                                    break;
                                }
                                self.recycle_region_events(events);
                            }
                        }
                        EventRegion::Nba => {
                            // NBA region: commit pending non-blocking assignments
                            self.commit_nba();
                            self.sim_perf.counters.nba_commits += 1;
                            self.ensure_events(t);
                            let events = self.take_region_events(t, EventRegion::Nba);
                            self.sim_perf.counters.events_processed += events.len() as u64;
                            if !events.is_empty() {
                                activity = true;
                                self.process_events_parallel(events.clone(), t)?;
                            }
                            self.recycle_region_events(Vec::new());
                        }
                        EventRegion::Reactive => {
                            // Commit changes and trigger sensitive processes
                            let changed = self.state.commit_changes();
                            if !changed.is_empty() {
                                activity = true;
                                crate::dbg_sim!(
                                    3,
                                    "t={} delta={} commit: {} signal change(s)",
                                    t,
                                    delta_count,
                                    changed.len()
                                );
                                if crate::simulator::dbg_sim_level() >= 4 {
                                    let names: Vec<String> = changed
                                        .iter()
                                        .take(16)
                                        .map(|(id, _, _)| {
                                            self.design
                                                .top
                                                .signals
                                                .get(*id)
                                                .map(|s| s.name.as_str().to_string())
                                                .unwrap_or_else(|| format!("#{}", id))
                                        })
                                        .collect();
                                    crate::dbg_sim!(4, "  changed: {:?}", names);
                                }
                                for (id, _, _) in &changed {
                                    if !deltas.contains(id) {
                                        deltas.push(*id);
                                    }
                                }
                                self.sim_perf.counters.sensitive_triggers += 1;
                                // ── Foreign value-change callback (VPI cbValueChange
                                // + VHPI vhpiCbValueChange) — signal yang berubah
                                // di-fire sebagai ForeignEvent::ValueChange ke
                                // scheduler (poin 5 arsitektur user), bukan dari
                                // thread library.
                                for (id, old_v, new_v) in &changed {
                                    if let Some(sig) = self.design.top.signals.get(*id) {
                                        let name = sig.name.as_str();
                                        // VPI callback memakai t_vpi_value —
                                        // bangun dari LogicVec (format IntVal).
                                        let old_vpi = crate::vpi::types::t_vpi_value {
                                            format: crate::vpi::types::vpiIntVal,
                                            value: crate::vpi::types::vpi_value_union {
                                                integer: old_v.to_u64() as i32,
                                            },
                                        };
                                        let new_vpi = crate::vpi::types::t_vpi_value {
                                            format: crate::vpi::types::vpiIntVal,
                                            value: crate::vpi::types::vpi_value_union {
                                                integer: new_v.to_u64() as i32,
                                            },
                                        };
                                        crate::vpi::callback::fire_value_change_callbacks(
                                            name, &old_vpi, &new_vpi,
                                        );
                                        crate::vhpi::callback::fire_value_change_callbacks(
                                            *id, old_v, new_v,
                                        );
                                    }
                                }
                                self.trigger_sensitive_processes(&changed, t)?;
                            }
                            // Process Reactive events (from events[t] and reactive_events buffer)
                            self.ensure_events(t);
                            let events = self.take_region_events(t, EventRegion::Reactive);
                            self.sim_perf.counters.events_processed += events.len() as u64;
                            if !events.is_empty() {
                                activity = true;
                                self.process_events_parallel(events.clone(), t)?;
                            }
                            self.recycle_region_events(Vec::new());
                            let buffered: Vec<EventKind> =
                                std::mem::take(&mut self.reactive_events);
                            if !buffered.is_empty() {
                                activity = true;
                                // Process buffered reactive events in parallel too
                                let re_events: Vec<RegionEvent> = buffered
                                    .into_iter()
                                    .map(|e| RegionEvent {
                                        region: EventRegion::Reactive,
                                        event: e,
                                    })
                                    .collect();
                                self.process_events_parallel(re_events.clone(), t)?;
                            }
                        }
                    }
                }

                if delta_count > self.delta_limit {
                    let changed_names: Vec<String> = deltas
                        .iter()
                        .take(16)
                        .map(|id| {
                            self.design
                                .top
                                .signals
                                .get(*id)
                                .map(|s| s.name.as_str().to_string())
                                .unwrap_or_else(|| format!("#{}", id))
                        })
                        .collect();
                    let mut diag = Diagnostic::new(
                        DiagLevel::Error,
                        DiagCode::InfiniteDelta,
                        format!(
                            "simulation exceeded max delta cycles per time step ({}) at time {} — kemungkinan kombinational loop / osilasi (signal tidak stabil dalam satu timestep). Periksa `always_comb`/`assign` yang membentuk loop, atau naikkan limit via set_delta_limit()",
                            self.delta_limit, self.state.time
                        ),
                    );
                    if !changed_names.is_empty() {
                        diag = diag.with_note(format!(
                            "sinyal terakhir berubah: {}",
                            changed_names.join(", ")
                        ));
                    }
                    diag = diag.with_runtime_context(
                        RuntimeContext::new()
                            .with_time(format!("{} ns", self.state.time))
                            .with_delta(delta_count)
                            .with_module(self.current_instance_path.as_deref().unwrap_or("top")),
                    );
                    return Err(SimError::Diagnostic(diag));
                }
                let report_interval = if self.delta_limit >= 100_000 {
                    100_000
                } else {
                    self.delta_limit / 10
                }
                .max(1);
                if delta_count > 0 && delta_count.is_multiple_of(report_interval) {
                    eprintln!(
                        "warning: {} delta cycles at time {} (limit {})",
                        delta_count, self.state.time, self.delta_limit
                    );
                }
                delta_count += 1;
                self.current_delta = delta_count;
                // ── Layer resource guard (MIVON-SIM-34): poll RSS tiap delta
                // pada delta KUMULATIF awal (lonjakan time-0 sering terjadi di
                // delta kecil, mis. big_30000 RSS 1.5GB dalam delta=2), lalu
                // tiap 256 delta setelahnya agar overhead baca /proc tidak
                // memberatkan. PENTING: pakai delta_cycles (kumulatif lintas
                // time step) — `delta_count` RESET tiap time step sehingga
                // kondisi lama `delta_count < 1024` selalu true → baca
                // /proc/self/status (~37k instr + alokasi) SETIAP delta tiap
                // step (probe perf2: 14.8% instruction di check_rss).
                let cum_delta = self.sim_perf.counters.delta_cycles;
                if self.resource_guard.is_enabled()
                    && (cum_delta < 1024 || cum_delta.is_multiple_of(256))
                {
                    self.resource_guard.check_limit(self.state.time)?;
                }

                // ── Oscillation detection (SIM-28) ──
                // Kombinational loop (cycle) membuat state sinyal berulang
                // non-kontigu dalam satu time step. Deteksi via hash state
                // commit: catat urutan state BERBEDA; bila hash yang sama
                // muncul lagi setelah berubah → cycle → abort cepat, tanpa
                // menunggu delta_limit (yang di desain osilasi bisa berjam-jam).
                // Plateau (state stabil, hanya event yang churn) TIDAK dihitung
                // sebagai osilasi (hash hanya di-insert saat berubah).
                // Dihitung mulai delta ke-1000 agar simulasi normal (settle
                // cepat) tidak pernah membayar biaya hash.
                if delta_count >= 1000 {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    self.state.signals.hash(&mut h);
                    let hv = h.finish();
                    if self.osc_last_state_hash != Some(hv) {
                        if !self.osc_state_hashes.insert(hv) {
                            // Kumpulkan nama sinyal yang berubah di delta ini
                            // untuk diagnostic — membantu user melacak loop.
                            let changed_names: Vec<String> = deltas
                                .iter()
                                .take(16)
                                .map(|id| {
                                    self.design
                                        .top
                                        .signals
                                        .get(*id)
                                        .map(|s| s.name.as_str().to_string())
                                        .unwrap_or_else(|| format!("#{}", id))
                                })
                                .collect();
                            // Kumpulkan process writer untuk sinyal berubah —
                            // petunjuk ke always_comb/assign yang membentuk loop.
                            let mut writers: Vec<String> = Vec::new();
                            for id in deltas.iter().take(16) {
                                if let Some(&Some(writer_id)) = self.signal_writers.get(id) {
                                    let pname = if let Some(obj) = self.state.get_object(writer_id)
                                    {
                                        obj.class_name.as_str().to_string()
                                    } else {
                                        format!("process#{}", writer_id)
                                    };
                                    if !writers.contains(&pname) {
                                        writers.push(pname);
                                    }
                                }
                            }
                            let mut diag = Diagnostic::new(
                                DiagLevel::Error,
                                DiagCode::InfiniteDelta,
                                format!(
                                    "kombinational loop / osilasi terdeteksi: state sinyal berulang pada delta {} di time {} (cycle). Periksa always_comb/assign yang membentuk feedback tanpa state.",
                                    delta_count, self.state.time
                                ),
                            );
                            if !changed_names.is_empty() {
                                diag = diag.with_note(format!(
                                    "sinyal berubah: {}",
                                    changed_names.join(", ")
                                ));
                            }
                            if !writers.is_empty() {
                                diag = diag
                                    .with_note(format!("process penulis: {}", writers.join(", ")));
                            }
                            diag = diag.with_runtime_context(
                                RuntimeContext::new()
                                    .with_time(format!("{} ns", self.state.time))
                                    .with_delta(delta_count)
                                    .with_module(
                                        self.current_instance_path.as_deref().unwrap_or("top"),
                                    ),
                            );
                            return Err(SimError::Diagnostic(diag));
                        }
                        self.osc_last_state_hash = Some(hv);
                    }
                }

                // Check pending $wait conditions
                if !self.pending_waits.is_empty()
                    && !deltas.is_empty()
                    && self.process_pending_waits(&deltas)?
                {
                    activity = true;
                }

                // Check pending blocking event control @(sig)
                if !self.pending_events.is_empty()
                    && !deltas.is_empty()
                    && self.process_pending_events(&deltas)?
                {
                    activity = true;
                }

                // Check pending blocking event control @(sig) jalur AST (UVM task)
                if !self.pending_ast_events.is_empty()
                    && !deltas.is_empty()
                    && self.process_pending_ast_events(&deltas)?
                {
                    activity = true;
                }

                // Check pending `wait (cond)` AST (task/method UVM)
                if !self.pending_ast_waits.is_empty()
                    && !deltas.is_empty()
                    && self.process_pending_ast_waits(&deltas)?
                {
                    activity = true;
                }

                // Check pending wait_order conditions
                if !self.pending_wait_orders.is_empty()
                    && !deltas.is_empty()
                    && self.process_pending_wait_orders(&deltas)?
                {
                    activity = true;
                }

                // Re-circulate if any events remain or NBA is pending
                // Postponed events do NOT re-circulate (they fire once per time step)
                self.ensure_events(t);
                let has_remaining = self.events[t - base].iter().any(|re| {
                    matches!(
                        re.region,
                        EventRegion::PreActive
                            | EventRegion::Active
                            | EventRegion::Inactive
                            | EventRegion::PreNba
                            | EventRegion::Nba
                            | EventRegion::PostNba
                            | EventRegion::PreObserved
                            | EventRegion::Observed
                            | EventRegion::PostObserved
                            | EventRegion::Reactive
                            | EventRegion::PostReactive
                    )
                }) || !self.nba_pending.is_empty();

                if has_remaining {
                    activity = true;
                }

                if !activity {
                    break;
                }

                // Race detection: reset writer tracking setiap delta baru
                self.signal_writers.clear();
                self.signal_write_types.clear();

                // PERF: Only refresh signal_snapshot when something actually needs it
                // for edge/level detection. Full snapshot = 146K LogicVec clones per delta.
                // For OpenTitan at time 0 with thousands of deltas, this was 5+ GB → OOM.
                let needs_snapshot = !self.pending_events.is_empty()
                    || !self.pending_waits.is_empty()
                    || !self.pending_ast_events.is_empty()
                    || !self.pending_ast_waits.is_empty()
                    || !self.pending_wait_orders.is_empty()
                    || !self.sequence_attempts.is_empty();
                if needs_snapshot {
                    let num_sigs = self.state.signals.len();
                    let mut snap = Vec::with_capacity(num_sigs);
                    for i in 0..num_sigs {
                        snap.push(self.state.read_signal(i).clone());
                    }
                    self.signal_snapshot = Some(std::sync::Arc::new(snap));
                }
            }

            // ── UPF: Evaluate power states based on current supply net values ──
            if let Some(ref mut pi) = self.power_intent {
                if pi.enabled {
                    // Auto-bind supply net values from design signals with matching names
                    for net_name in pi.supply_nets.keys() {
                        if let Some(sig_id) = self
                            .design
                            .top
                            .signals
                            .iter()
                            .position(|s| s.name.as_str() == *net_name)
                        {
                            let val = self.state.read_signal(sig_id);
                            let is_high = val.to_bool().unwrap_or(false);
                            pi.supply_values.insert(net_name.clone(), is_high);
                        }
                    }
                    pi.evaluate_power_states();
                }
            }

            // ── Delta oscillation detection ──
            // Check if any signal toggled excessively within delta cycles
            for (sig_id, count) in self.signal_write_count.iter() {
                if *count > 10 {
                    if let Some(sig) = self.design.top.signals.get(*sig_id) {
                        self.emit_warning(
                            DiagCode::CombinationalLoop,
                            format!(
                                "possible combinational loop: signal '{}' toggled {} times in delta cycles",
                                sig.name, count
                            ),
                        );
                    }
                }
            }
            self.signal_write_count.clear();

            // ── Coverage tracking: toggle + FSM — record from committed changes ──
            self.record_coverage_after_commit();

            // ── Postponed region: $strobe, $monitor, VCD, timing checks ──
            // Postponed region events from events[t] are processed in the region loop above.
            // Standalone postponed operations execute here, once per time step.
            self.process_strobe()?;
            self.dump_vcd_state()?;
            self.dump_fst_state()?;
            self.dump_fsdb_state()?;
            self.dump_shm_state()?;
            self.dump_csv_state()?;
            self.record_signal_stats();
            self.check_monitor()?;
            self.check_timing_constraints()?;
            // SIM-06/07/08/10: timing checks dari SDF TIMINGCHECK (di-parse
            // annotate_sdf, dievaluasi di sini — sebelumnya tidak pernah dipakai).
            self.check_sdf_timing_constraints()?;

            // ── FEAT-23 / ENT-24: runtime VIP protocol checking (postponed
            // region) — setiap checker memantau sinyal protokol cycle-by-cycle
            // dan melaporkan pelanggaran sebagai diagnostic. swap dipakai untuk
            // menghindari borrow conflict antara &mut vip_checkers dan &self.
            let time = self.state.time;
            let mut checkers = Vec::new();
            std::mem::swap(&mut self.vip_checkers, &mut checkers);
            for chk in &mut checkers {
                let _ = chk.check_time_step(time, self);
            }
            for chk in &mut checkers {
                chk.flush_diagnostics(self);
            }
            self.vip_checkers = checkers;

            // ── SIM-18: auto-checkpoint (crash recovery) — simpan tiap
            // interval cycle ke file. File ditimpa (bukan append) sehingga
            // selalu merepresentasikan titik terakhir; resume memakai
            // --restore + --max-time lanjutan.
            if let Some((ref path, interval)) = self.auto_checkpoint.clone() {
                if interval > 0 && self.state.time.is_multiple_of(interval) {
                    let _ = self.save_checkpoint(std::path::Path::new(&path));
                }
            }

            // ── VPI: Read-Write Synch callback after all signal updates ──
            crate::vpi::callback::dispatch_read_write_synch();
            // ── VHPI (IEEE 1076-2008): time step + ReadWrite/ReadOnly synch
            // callback tiap time step — callback foreign masuk antrian
            // scheduler (bukan thread library), poin 5 arsitektur user.
            crate::vhpi::api::dispatch_time_step();
            crate::vhpi::api::dispatch_synch();

            // ── Process ForeignEvent queue (VPI/VHPI/PLI/DPI) ——
            // Events queued by dispatch_* functions are now processed in the
            // appropriate IEEE 1800 region.
            self.process_foreign_events()?;

            // ── Pause external (GUI "Pause") ──
            if self
                .pause_flag
                .as_ref()
                .is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed))
            {
                self.paused = true;
            }

            // ── Debug check at start of cycle ──
            if self.debug_mode != DebugMode::Normal {
                self.debug_check()?;
                if self.paused {
                    break;
                }
            }

            // ── Co-simulation: update shared state ──
            if let Some(ref cosim_state) = self.cosim_state {
                if let Ok(mut cs) = cosim_state.lock() {
                    cs.current_time = self.state.time;
                    // Copy output signal values (input signals of the external sim)
                    cs.outgoing_signals.clear();
                    for (sig_id, _, is_output) in &self.cosim_signals {
                        if *is_output && *sig_id < self.state.signals.len() {
                            let val = self.state.read_signal(*sig_id);
                            let bytes = val.to_u64().to_le_bytes().to_vec();
                            cs.outgoing_signals.push((*sig_id as u32, bytes));
                        }
                    }
                    // Poll incoming signals from external simulator
                    if cs.data_ready {
                        for (sig_id, val_bytes) in cs.incoming_signals.drain(..) {
                            if let Some(inner) = self
                                .cosim_signals
                                .iter()
                                .find(|(id, _, _)| *id as u32 == sig_id)
                            {
                                let sid = inner.0;
                                if sid < self.state.signals.len() {
                                    let width = self
                                        .design
                                        .top
                                        .signals
                                        .get(sid)
                                        .map(|s| s.width)
                                        .unwrap_or(1);
                                    let val = u64::from_le_bytes(
                                        val_bytes[..8.min(val_bytes.len())]
                                            .try_into()
                                            .unwrap_or([0u8; 8]),
                                    );
                                    let lv = LogicVec::from_u64(val, width);
                                    if *self.state.read_signal(sid) != lv {
                                        self.state.write_signal(sid, lv);
                                    }
                                }
                            }
                        }
                        cs.data_ready = false;
                    }
                }
            }

            // Advance and evaluate sequence attempts
            self.evaluate_sequence_attempts()?;
            // Reclaim slot event untuk time step yang baru selesai (anti-leak:
            // events tidak pernah tumbuh O(max_time)).
            self.retire_events(t);
            crate::dbg_sim!(
                1,
                "time {} -> {} selesai (deltas={}, events_step={})",
                t,
                self.state.time,
                delta_count,
                self.sim_perf.counters.events_processed - step_start_events
            );
            self.state.time += 1;
            // BUG FIX (step mode): pause SETELAH time increment — sebelumnya break
            // terjadi sebelum `state.time += 1` sehingga step_cycle() berulang
            // memproses time step yang SAMA dan waktu tidak pernah maju.
            if self.step_mode == StepMode::StepCycle {
                self.paused = true;
                break;
            }
            // Reset deteksi osilasi untuk time step berikutnya.
            self.osc_state_hashes.clear();
            self.osc_last_state_hash = None;

            // ── Progress report + deteksi stall ──
            let processed_this_step = self.sim_perf.counters.events_processed - step_start_events;
            if processed_this_step > 0 {
                last_active_wall = std::time::Instant::now();
                stall_warned = false;
            } else if !stall_warned && last_active_wall.elapsed() >= stall_wall_limit {
                eprintln!(
                    "[mivon] Warning: simulation appears stalled — no event processed \
                     for {:.0}s (time={}, delta={}).",
                    last_active_wall.elapsed().as_secs_f64(),
                    self.state.time,
                    self.current_delta
                );
                stall_warned = true;
            }
            if self.report_progress && self.state.time.is_multiple_of(progress_interval) {
                let elapsed = last_report_wall.elapsed().as_secs_f64().max(1e-9);
                let speed = progress_interval as f64 / elapsed / 1e6; // M steps/s
                eprintln!(
                    "[mivon] progress: time={} events={} processes={} speed={:.2} M steps/s",
                    self.state.time,
                    self.sim_perf.counters.events_processed,
                    self.design.top.processes.len(),
                    speed
                );
                last_report_wall = std::time::Instant::now();
            }

            // ── Quiescence detection: tidak ada event masa depan & tidak ada
            // pekerjaan tertunda → desain tanpa $finish/$stop berhenti
            // gracefully (bukan spin unlimited sampai di-kill). Event selalu
            // dijadwalkan pada waktu >= sekarang, jadi slot events kosong +
            // antrian region kosong = tidak ada yang bisa mengubah state lagi.
            // Gate cosim/foreign: thread eksternal bisa memasukkan event baru.
            if self.state.time.is_multiple_of(QUIESCENCE_CHECK_INTERVAL)
                && !self.use_timing_wheel
                && self.foreign_events.is_empty()
                && self.cosim_state.is_none()
                && self.pending_events.is_empty()
                && self.pending_ast_events.is_empty()
                && self.reactive_events.is_empty()
                && self.strobe_events.is_empty()
                && self.fstrobe_events.is_empty()
                && self.events.iter().all(|v| v.is_empty())
            {
                eprintln!(
                    "[mivon] Simulation quiesced at time {} — no pending events \
                     (design finished without explicit $finish/$stop).",
                    self.state.time
                );
                break;
            }

            if !self.sim_limit.allows(self.state.time) {
                break;
            }

            self.ensure_events(self.state.time as usize);
        }

        if !self.paused && !self.exit_hit {
            self.execute_final_blocks()?;
            // ── VPI: End of simulation callback (setelah final blocks) ──
            crate::vpi::callback::dispatch_end_of_simulation();

            if !self.coverage_report_silent {
                self.report_full_coverage();
                self.report_coverage();
            }
            // VERIF-17/18/19: ringkasan transaction recording (bila ada).
            if !self.tr_records.is_empty() {
                eprintln!("\n=== Transaction Recording ===");
                eprint!("{}", self.report_tr_records());
            }
            self.check_post_simulation_warnings();
            self.report_severity_summary();
        }

        // ── Cleanup: deregister thread-local arena untuk cegah dangling pointer ──
        // (ArenaGuard di atas juga menanganinya saat early-return; panggilan
        // eksplisit ini tetap ada untuk path normal.)
        crate::simulator::arena::set_thread_arena(None);

        // ── VPI Cleanup ──
        crate::vpi::handle::clear_cstring_cache();
        crate::vpi::handle::vpi_clear_all_objects();
        crate::vpi::callback::clear_all_callbacks();
        crate::vpi::systf::clear_all_systfs();
        crate::vpi::clear_vpi_engine();
        // ── VHPI Cleanup (IEEE 1076-2008) ──
        crate::vhpi::api::dispatch_end_of_simulation();
        crate::vhpi::loader::vhpi_cleanup();
        // ── PLI Cleanup (IEEE 1364 PLI 1.0/2.0) ──
        crate::pli::loader::pli_cleanup();

        Ok(())
    }

    /// Ringkasan severity system task di akhir sim (F15). Hanya dicetak bila
    /// ada warning/error/fatal — sim bersih tidak berisik.
    fn report_severity_summary(&self) {
        if self.sev_warning_count == 0 && self.sev_error_count == 0 && self.sev_fatal_count == 0 {
            return;
        }
        eprintln!("\n── Severity Summary ──");
        if self.sev_fatal_count > 0 {
            eprintln!("  fatals:  {}", self.sev_fatal_count);
        }
        if self.sev_error_count > 0 {
            eprintln!("  errors:  {}", self.sev_error_count);
        }
        if self.sev_warning_count > 0 {
            eprintln!("  warnings: {}", self.sev_warning_count);
        }
        if self.sev_info_count > 0 {
            eprintln!("  info:    {}", self.sev_info_count);
        }
    }

    /// F27: SignalId dari ClockEdge — varian *Hier (clock lewat port interface,
    /// path `b.clk`) di-resolve via hier_signal_map (design sudah di-flatten).
    pub(crate) fn clock_edge_signal(&self, edge: &ClockEdge) -> Option<SignalId> {
        match edge {
            ClockEdge::PosEdge(id) | ClockEdge::NegEdge(id) => Some(*id),
            ClockEdge::PosEdgeHier(s) | ClockEdge::NegEdgeHier(s) => {
                self.design.hier_signal_map.get(s).copied()
            }
        }
    }

    /// F27: normalize sigs EventControl — varian ClockEdge::*Hier(Symbol)
    /// (event `@(posedge b.clk)`) di-resolve ke SignalId nyata via
    /// hier_signal_map saat arm. Entry yang tak ter-resolve dibuang (perilaku
    /// lama: signal tak dikenal di @(...) di-skip).
    pub(crate) fn normalize_event_sigs(
        &self,
        sigs: &[(SignalId, Option<ClockEdge>)],
    ) -> Vec<(SignalId, Option<ClockEdge>)> {
        sigs.iter()
            .filter_map(|(sid, edge)| {
                let real = match edge {
                    Some(ClockEdge::PosEdgeHier(s)) | Some(ClockEdge::NegEdgeHier(s)) => {
                        self.design.hier_signal_map.get(s).copied()
                    }
                    _ => Some(*sid),
                }?;
                let norm_edge = edge.as_ref().map(|e| match e {
                    ClockEdge::PosEdgeHier(_) => ClockEdge::PosEdge(real),
                    ClockEdge::NegEdgeHier(_) => ClockEdge::NegEdge(real),
                    other => other.clone(),
                });
                Some((real, norm_edge))
            })
            .collect()
    }

    /// Check post-simulation warnings: uninitialized registers, unused signals,
    /// clock never toggles, reset permanently asserted.
    fn check_post_simulation_warnings(&self) {
        // Collect clock signal IDs from Sequential processes
        let clock_sigs: HashSet<SignalId> = self
            .design
            .top
            .processes
            .iter()
            .filter_map(|p| {
                if let Process::Sequential { clock, .. } = p {
                    match clock {
                        ClockEdge::PosEdge(id) | ClockEdge::NegEdge(id) => Some(*id),
                        // F27: clock lewat port interface — resolve hier path.
                        ClockEdge::PosEdgeHier(s) | ClockEdge::NegEdgeHier(s) => {
                            self.design.hier_signal_map.get(s).copied()
                        }
                    }
                } else {
                    None
                }
            })
            .collect();

        // Collect reset signal IDs
        let reset_sigs: HashSet<SignalId> = self
            .design
            .top
            .processes
            .iter()
            .filter_map(|p| {
                if let Process::Sequential { reset: Some(r), .. } = p {
                    Some(r.signal)
                } else {
                    None
                }
            })
            .collect();

        for (sig_id, sig) in self.design.top.signals.iter().enumerate() {
            let sig_name = sig.name.as_str();
            let last_change = self.signal_last_change.get(&sig_id);
            let never_changed = last_change.is_none();

            // Skip input-only signals (driven by testbench, not by design)
            if sig.kind == SignalKind::Input || sig.kind == SignalKind::Inout {
                continue;
            }

            // ── WR0014: Uninitialized Register ──
            // Signal is all-X at init and was never written to.
            // Queue SDN dikecualikan: `logic[7:0] q[$]` kosong by-design dan
            // diisi via push_back/pop_front (bukan assign langsung) →
            // "never assigned" = false positive (F40 queue, fuzzer mv).
            // Dynamic & associative array: storage-nya HashMap/queue di
            // engine (bukan bit-vector sinyal) sehingga `init_val` tak pernah
            // berubah walau elemen ditulis → false positive yang sama.
            if never_changed
                && !sig.is_queue
                && !sig.is_dynamic
                && !sig.is_associative
                && (sig.kind == SignalKind::Reg || sig.kind == SignalKind::Logic)
                && sig.init_val.all_x()
            {
                self.emit_warning(
                    DiagCode::UninitializedRegister,
                    format!("uninitialized register '{}' was never assigned", sig_name),
                );
            }

            // ── WR0104: Unused Signal ──
            // Signal has a defined init value but never changed during simulation
            if never_changed && !sig.init_val.all_x() && !sig.init_val.all_z() {
                self.emit_warning(
                    DiagCode::UnusedSignal,
                    format!(
                        "signal '{}' never changed during simulation (t=0..{}) — \
                         constant value or unused",
                        sig_name, self.state.time
                    ),
                );
            }

            // ── WR0202: Clock Never Toggles ──
            // Signal is a clock but never toggled (only written at init time or never)
            // We check if the signal was ever written AFTER time 0 (init = time 0)
            if clock_sigs.contains(&sig_id) {
                let last_change_time = self.signal_last_change.get(&sig_id).copied();
                let has_real_change = last_change_time.is_some_and(|t| t > 0);
                if !has_real_change {
                    self.emit_warning(
                        DiagCode::ClockNeverToggles,
                        format!(
                            "clock signal '{}' never toggled during simulation (t=0..{}) — \
                             clock module unreachable, or run ended before the first edge",
                            sig_name, self.state.time
                        ),
                    );
                }
            }

            // ── WR0203: Reset Permanently Asserted ──
            // Reset signal was never de-asserted (only written at init time or never)
            if reset_sigs.contains(&sig_id) {
                let last_change_time = self.signal_last_change.get(&sig_id).copied();
                let has_real_change = last_change_time.is_some_and(|t| t > 0);
                if !has_real_change {
                    let val = self.state.read_signal(sig_id);
                    if !val.all_x() && !val.all_z() {
                        self.emit_warning(
                            DiagCode::ResetPermanentlyAsserted,
                            format!(
                                "reset signal '{}' never changed during simulation (t=0..{}) — \
                                 may be stuck asserted; verify drive and polarity (rst vs rst_n)",
                                sig_name, self.state.time
                            ),
                        );
                    }
                }
            }
        }
    }

    /// TRUE bila design memuat sinyal ultra-lebar (array memori flatten —
    /// cache 65536x32x512 ≈ 1.07e9 bit). Evaluasi PARALEL menyalin snapshot
    /// sinyal per layer → clone raksasa → OOM; dipakai penggerbang jalur
    /// sequential. Iterasi top.signals ringan (ratusan) — tanpa cache.
    pub fn has_wide_signals(&self) -> bool {
        self.design
            .top
            .signals
            .iter()
            .any(|s| s.width >= mivon_core::LogicVec::LAZY_ZERO_THRESHOLD)
    }

    /// Evaluate EvalProcess events in parallel using DAG layers.
    ///
    /// Processes in the same DAG layer are independent (no signal conflicts)
    /// and are evaluated via rayon work-stealing. Writes are collected and
    /// applied after all processes in the layer complete.
    ///
    /// # Lock-Free Design
    ///
    /// Setiap process bekerja pada snapshot sinyal sendiri (clone).
    /// Tidak ada shared mutable state antar process dalam satu layer.
    fn evaluate_eval_processes_parallel(&mut self, pids: &[usize]) -> Result<(), SimError> {
        // Design dengan sinyal ultra-lebar (array memori flatten, cache
        // 65536x32x512 = 1.07e9 bit): paralel-eval menyalin snapshot SEMUA
        // sinyal per layer → clone 1e9 bit → OOM mesin kecil. Evaluasi
        // sequential membaca slot langsung (tanpa clone penuh).
        if self.has_wide_signals() {
            for &pid in pids {
                self.process_event(EventKind::EvalProcess(pid), self.current_time as usize)?;
            }
            return Ok(());
        }
        // Gunakan cached process bodies + DAG layers + signal snapshot
        // untuk menghindari clone bodies setiap cycle.
        // process_body_cache dibangun sekali di run() — tidak ada clone per cycle.
        let dag_layers: Vec<Vec<usize>> = match &self.sim_dag {
            Some(dag) => dag.layers().to_vec(),
            None => {
                for &pid in pids {
                    self.process_event(EventKind::EvalProcess(pid), self.current_time as usize)?;
                }
                return Ok(());
            }
        };
        // Evaluate each layer sequentially (processes WITHIN a layer are parallel)
        // Pass process_body_cache langsung — zero clone per cycle
        // Par-03 tahap 2 (differential snapshot): snapshot dibangun PENUH
        // sekali (layer pertama / pasca fallback serial), layer berikutnya
        // hanya me-refresh Arc sinyal yang ditulis layer sebelumnya.
        let mut signal_snapshot: Vec<Arc<LogicVec>> = Vec::new();
        let mut snapshot_dirty_all = true;
        let mut dirty_signals: Vec<usize> = Vec::new();
        for layer in &dag_layers {
            let layer_pids: Vec<&usize> = layer.iter().filter(|pid| pids.contains(pid)).collect();
            if layer_pids.is_empty() {
                continue;
            }

            // Snapshot FRESH per layer: layer WAW-dependency terpisah (bit/range
            // berbeda sinyal sama) harus lihat hasil layer SEBELUMNYA — snapshot
            // sekali sebelum loop = basi → setiap proses baca X di bit lain →
            // apply berurutan menimpa → cuma bit terakhir hidup (generate
            // `b[i] = ~a[i]` DAG=128 utk 8 bit, ditemukan fuzzer).
            // Baca nilai PENDING (next_signals bila changed) — write_signal
            // antar layer menulis ke delta-pending, state.signals belum commit.
            if snapshot_dirty_all {
                signal_snapshot = (0..self.state.signals.len())
                    .map(|i| {
                        // Sinyal besar belum ditulis -> lazy (tanpa materialisasi).
                        Arc::new(self.state.snapshot_signal(i))
                    })
                    .collect();
                snapshot_dirty_all = false;
            } else {
                // Par-03 tahap 2: differential — rebuild hanya sinyal yang
                // ditulis layer sebelumnya; sinyal lain pakai Arc lama.
                for &i in &dirty_signals {
                    if let Some(slot) = signal_snapshot.get_mut(i) {
                        *slot = Arc::new(self.state.snapshot_signal(i));
                    }
                }
            }
            dirty_signals.clear();

            // Evaluate all processes in this layer in parallel via rayon
            // Each worker gets its own signal clone + body reference.
            // Pinjam body_cache DALAM scope sempiti — ekspresi tak didukung
            // jalur parallel (FuncCall/DpiCall/SysFunc/...) mengembalikan Err
            // dan harus di-fallback ke serial (&mut self) tanpa konflik borrow.
            let eval_result = {
                let body_cache = &self.process_body_cache;
                crate::scheduler::sim_dag::evaluate_bodies_parallel(
                    &layer_pids,
                    body_cache,
                    &signal_snapshot,
                    &self.design.top.signals,
                )
            };

            match eval_result {
                Ok(writes) => {
                    // Apply writes back to state (no borrow conflicts, all data
                    // cloned). Pakai `apply_parallel_writes` (bukan write_signal
                    // langsung) agar net multi-driver di-RESOLVE sama seperti
                    // jalur default — tanpa ini DAG last-write-wins → differential
                    // vs default pada net 2-driver (fuzz bug 0366cd02200e).
                    self.apply_parallel_writes(&writes);
                    // Par-03 tahap 2: tandai sinyal yang ditulis utk refresh
                    // differential layer berikutnya. Redirect ke canonical
                    // (mirror write_signal) — storage yang berubah hanyalah
                    // canonical; snapshot id asli tidak berubah nilainya.
                    for (sig_id, _, _) in &writes {
                        let cid = self
                            .state
                            .alias_redirect
                            .get(*sig_id)
                            .copied()
                            .unwrap_or(*sig_id);
                        if !dirty_signals.contains(&cid) {
                            dirty_signals.push(cid);
                        }
                    }
                }
                Err(_) => {
                    // Fallback SERIAL per layer: ekspresi body ada yang tak
                    // didukung jalur parallel (evaluator parallel punya arm
                    // terbatas — FuncCall/DpiCall/SysFunc dst. dulu jatuh ke
                    // `X` senyap → differential DAG vs default, fuzzer
                    // bug_0508). Serial = jalur referensi (benar > cepat).
                    for &&pid in layer_pids.iter() {
                        self.process_event(
                            EventKind::EvalProcess(pid),
                            self.current_time as usize,
                        )?;
                    }
                    // Serial bisa menulis sinyal mana pun -> full rebuild.
                    snapshot_dirty_all = true;
                }
            }
        }

        Ok(())
    }

    // ─── ARSITEKTUR-03 Stage 1: Parallel event processing within a region ───
    // Kumpulan sinyal yang ditulis oleh body proses (rekursif melalui block,
    // if, case, loop). Dipakai untuk partisi paralel: proses yang menulis ke
    // sinyal yang DISJOINT dapat dievaluasi secara paralel dalam satu region.

    /// Ekstrak semua SignalId yang ditulis oleh `body` (BlockingAssign +
    /// NonBlockingAssign, termasuk nested block/if/case/loop).
    fn collect_process_write_signals(body: &[IrStmt]) -> HashSet<usize> {
        let mut targets = HashSet::new();
        for stmt in body {
            match stmt {
                IrStmt::BlockingAssign {
                    lhs: IrLValue::Signal(id, ..),
                    ..
                }
                | IrStmt::NonBlockingAssign {
                    lhs: IrLValue::Signal(id, ..),
                    ..
                } => {
                    targets.insert(*id);
                }
                IrStmt::BlockingAssign { .. } | IrStmt::NonBlockingAssign { .. } => {}
                IrStmt::Block { stmts: inner } | IrStmt::NamedBlock { stmts: inner, .. } => {
                    targets.extend(Self::collect_process_write_signals(inner));
                }
                IrStmt::If {
                    true_branch,
                    false_branch,
                    ..
                } => {
                    targets.extend(Self::collect_process_write_signals(true_branch));
                    targets.extend(Self::collect_process_write_signals(false_branch));
                }
                IrStmt::Case { items, default, .. } => {
                    for item in items {
                        targets.extend(Self::collect_process_write_signals(&item.body));
                    }
                    targets.extend(Self::collect_process_write_signals(default));
                }
                IrStmt::LoopWhile { body, .. }
                | IrStmt::LoopDoWhile { body, .. }
                | IrStmt::LoopFor { body, .. }
                | IrStmt::Repeat { body, .. } => {
                    targets.extend(Self::collect_process_write_signals(body));
                }
                _ => {}
            }
        }
        targets
    }

    /// ARSITEKTUR-03 Stage 1: Jalankan EvalProcess dalam paralel untuk proses
    /// yang menulis ke sinyal yang DISJOINT (tidak overlap).
    ///
    /// Partisi greedy: urutkan pids, tiap pid dipasang ke grup pertama yang
    // tidak konflik (write set disjoint), atau grup baru. Setiap grup
    /// diproses secara paralel via rayon `par_iter` melalui
    /// `evaluate_bodies_parallel`, lalu write-back serial via
    /// `apply_parallel_writes`. Fallback serial bila hanya satu grup atau
    /// semua proses konflik.
    fn run_eval_processes_write_parallel(&mut self, pids: &[usize]) -> Result<(), SimError> {
        if pids.is_empty() {
            return Ok(());
        }
        if pids.len() == 1 {
            return self.process_event(EventKind::EvalProcess(pids[0]), self.current_time as usize);
        }

        // ── Bangun body_map dari process_body_cache ──
        let body_map: HashMap<usize, Arc<Vec<IrStmt>>> = pids
            .iter()
            .filter_map(|&pid| {
                self.process_body_cache
                    .get(&pid)
                    .map(|arc| (pid, arc.clone()))
            })
            .collect();
        if body_map.is_empty() {
            return Ok(());
        }

        // ── Ekstrak write set per pid ──
        let mut pid_writes: Vec<(usize, HashSet<usize>)> = Vec::with_capacity(body_map.len());
        for (&pid, body_arc) in &body_map {
            let writes = Self::collect_process_write_signals(body_arc.as_slice());
            pid_writes.push((pid, writes));
        }

        // ── Urutkan pid ascending untuk group order deterministik ──
        pid_writes.sort_by_key(|(pid, _)| *pid);

        // ── Partisi greedy: tiap pid ke grup pertama yang tidak konflik ──
        // Urutkan paling banyak-write dulu untuk packing yang lebih baik.
        pid_writes.sort_by_key(|b| std::cmp::Reverse(b.1.len()));

        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut group_writes: Vec<HashSet<usize>> = Vec::new();

        for (pid, writes) in &pid_writes {
            let mut placed = false;
            for gi in 0..groups.len() {
                let gw = &group_writes[gi];
                if writes.iter().all(|w| !gw.contains(w)) {
                    groups[gi].push(*pid);
                    group_writes[gi].extend(writes.iter().copied());
                    placed = true;
                    break;
                }
            }
            if !placed {
                groups.push(vec![*pid]);
                group_writes.push(writes.clone());
            }
        }

        // Jika satu grup → semua proses write-disjoint → evaluasi paralel
        // via rayon di dalam `evaluate_bodies_parallel`.
        // Jika banyak grup → antar grup ada conflict, proses serially
        // untuk determinisme (last-write-wins urutan pid).
        let signal_snapshot: Vec<Arc<LogicVec>> = (0..self.state.signals.len())
            .map(|i| Arc::new(self.state.snapshot_signal(i)))
            .collect();

        let sig_info: &[mivon_ir::SignalInfo] = &self.design.top.signals;

        if groups.len() == 1 {
            let layer_pids: Vec<&usize> = groups[0].iter().collect();
            let writes = crate::scheduler::sim_dag::evaluate_bodies_parallel(
                &layer_pids,
                &body_map,
                &signal_snapshot,
                sig_info,
            )?;
            self.apply_parallel_writes(&writes);
            self.sim_perf.counters.processes_evaluated += pids.len() as u64;
            return Ok(());
        }

        // ── Proses setiap grup secara serial (untuk determinisme) ──
        // Antara grup ada conflict (write ke sinyal sama), jadi urutan
        // apply menentukan hasil akhir (last-write-wins, urutan pid).
        // Dalam satu grup, proses-proses write-disjoint dievaluasi secara
        // paralel via `evaluate_bodies_parallel` (rayon di dalam).
        let mut all_writes: Vec<crate::simulator::parallel::ParallelWrite> = Vec::new();
        for group in &groups {
            let layer_pids: Vec<&usize> = group.iter().collect();
            let writes = crate::scheduler::sim_dag::evaluate_bodies_parallel(
                &layer_pids,
                &body_map,
                &signal_snapshot,
                sig_info,
            )?;
            all_writes.extend(writes);
        }
        self.apply_parallel_writes(&all_writes);

        self.sim_perf.counters.processes_evaluated += pids.len() as u64;
        Ok(())
    }

    pub(crate) fn evaluate_clock_domain(&mut self, domain: &ClockDomain) -> Result<(), SimError> {
        // Clone process bodies upfront untuk hindari borrow conflicts
        let num_sigs = self.state.signals.len();

        // Collect sequential process bodies
        let seq_bodies: Vec<(usize, std::sync::Arc<Vec<IrStmt>>)> = domain
            .sequential_processes
            .iter()
            .filter_map(|&pid| {
                if pid < self.design.top.processes.len() {
                    if let Process::Sequential { .. } = self
                        .design
                        .top
                        .processes
                        .get(pid)
                        .expect("process pid out of bounds in clock domain eval")
                    {
                        // Par-03: Arc::clone murah — tanpa deep clone body.
                        // debug_assert: pid Sequential HARUS ada di arcs (dibangun
                        // di run()); bila tidak, proses akan terlewat diam-diam.
                        debug_assert!(
                            self.process_body_arcs.contains_key(&pid),
                            "process_body_arcs stale: Sequential pid {} hilang",
                            pid
                        );
                        if let Some(b) = self.process_body_arcs.get(&pid) {
                            return Some((pid, std::sync::Arc::clone(b)));
                        }
                    }
                }
                None
            })
            .collect();

        // Collect follower combinational process bodies
        let follower_bodies: Vec<(usize, std::sync::Arc<Vec<IrStmt>>)> = domain
            .follower_processes
            .iter()
            .filter_map(|&pid| {
                if pid < self.design.top.processes.len() {
                    match self
                        .design
                        .top
                        .processes
                        .get(pid)
                        .expect("process pid out of bounds in follower bodies")
                    {
                        Process::Combinational { .. } | Process::CombReactive { .. } => {
                            // Par-03: Arc::clone murah — tanpa deep clone body.
                            // debug_assert: pid Comb HARUS ada di arcs.
                            debug_assert!(
                                self.process_body_arcs.contains_key(&pid),
                                "process_body_arcs stale: Comb pid {} hilang",
                                pid
                            );
                            self.process_body_arcs
                                .get(&pid)
                                .map(|b| (pid, std::sync::Arc::clone(b)))
                        }
                        _ => None,
                    }
                } else {
                    None
                }
            })
            .collect();

        // Fixed-point iteration: evaluate sequential + follower until stable
        let max_iter = 10; // Safety limit
        for _iter in 0..max_iter {
            let prev_snapshot: Vec<LogicVec> = (0..num_sigs)
                .map(|i| self.state.read_signal(i).clone())
                .collect();

            // Step 1: Evaluate all sequential processes in the domain.
            // Par-02 tahap 4: bila --parallel dan domain punya >= 2 proses
            // sequential, pakai mesinari batch tahap 3 (SeqCand::classify +
            // run_seq_batch: demosi + dua jalur apply, commit NBA identik
            // serial); selain itu serial pid-order (referensi).
            if self.use_dag_parallel && seq_bodies.len() >= 2 {
                let cands: Vec<crate::simulator::engine::scheduler::event::SeqCand> = seq_bodies
                    .iter()
                    .map(|(pid, _)| {
                        let mut c = crate::simulator::engine::scheduler::event::SeqCand::classify(
                            self, *pid,
                        );
                        // Kandidat domain unconditional triggered — eval domain
                        // sendiri adalah pemicu (tanpa iff/async).
                        c.clock_trigger = true;
                        c
                    })
                    .collect();
                self.run_seq_batch(&cands)?;
            } else {
                for (_, body) in &seq_bodies {
                    self.evaluate_stmt_block(body)?;
                }
            }

            // Commit NBA from sequential process evaluations
            self.commit_nba();

            // Step 2: Evaluate all follower combinational processes.
            // Par-02 tahap 2: follower comb dieval paralel per grup disjoint
            // (mesin comb — blocking semantics via apply_parallel_writes,
            // snapshot refresh antar grup) bila --parallel; selain itu serial.
            if self.use_dag_parallel && follower_bodies.len() >= 2 && !self.has_wide_signals() {
                self.evaluate_followers_parallel(&follower_bodies)?;
            } else {
                for (_, body) in &follower_bodies {
                    self.evaluate_stmt_block(body)?;
                }
            }

            // Check if stable: no signal changes
            let mut changed = false;
            for (i, prev) in prev_snapshot
                .iter()
                .enumerate()
                .take(num_sigs.min(prev_snapshot.len()))
            {
                let cur = self.state.read_signal(i);
                if cur != prev {
                    changed = true;
                    break;
                }
            }

            if !changed {
                break; // Converged
            }
        }

        Ok(())
    }

    /// Par-02 tahap 2: follower combinational dalam satu clock domain
    /// dieval paralel per grup disjoint — mesin comb murni (blocking
    /// semantics): writes grup di-apply via apply_parallel_writes SEBELUM
    /// grup berikutnya dieval, snapshot di-rebuild per grup agar rantai
    /// read-after-write antar grup terlihat. CATATAN (re-review ROUND
    /// 185): urutan apply grup TIDAK selalu = urutan pid (greedy
    /// non-transitif — G1=[0,2], G2=[1] utk pola rantai), sehingga WAW
    /// lintas grup didemosi ke serial di bawah; RAW lintas grup dikoreksi
    /// fixed-point loop (iterasi ekstra).
    fn evaluate_followers_parallel(
        &mut self,
        followers: &[(usize, std::sync::Arc<Vec<IrStmt>>)],
    ) -> Result<(), SimError> {
        let access: Vec<crate::scheduler::sim_dag::SignalAccess> = followers
            .iter()
            .map(|(pid, _)| {
                crate::scheduler::sim_dag::analyze_process_access(&self.design.top.processes[*pid])
            })
            .collect();
        // Re-review ROUND 185: gate kebijakan tahap 1 — kandidat dgn
        // FuncCall/MethodCall (evaluator paralel: Err / X-32-bit senyap)
        // atau akses tak-resolvable (HierRef) TIDAK boleh paralel.
        if access.iter().any(|a| a.has_call_expr || a.has_unresolved) {
            for (_, body) in followers {
                self.evaluate_stmt_block(body)?;
            }
            return Ok(());
        }
        let dense: Vec<usize> = (0..followers.len()).collect();
        let groups = Self::layered_groups(&dense, &access);
        // Re-review ROUND 185: WAW lintas grup — urutan apply grup tidak
        // menjamin urutan pid utk pola rantai (non-transitif) → blocking
        // WAW bisa terbalik. Demosi ke serial penuh bila ada sinyal yang
        // ditulis oleh >1 grup.
        let mut seen_writes: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut waw_cross = false;
        for group in &groups {
            for &i in group {
                for s in &access[i].writes {
                    if !seen_writes.insert(*s) {
                        waw_cross = true;
                        break;
                    }
                }
                if waw_cross {
                    break;
                }
            }
            if waw_cross {
                break;
            }
        }
        if waw_cross {
            for (_, body) in followers {
                self.evaluate_stmt_block(body)?;
            }
            return Ok(());
        }
        crate::dbg_sim!(
            3,
            "par-02 tahap-2 domain-follower: {} follower, {} grup",
            followers.len(),
            groups.len()
        );
        let body_map: std::collections::HashMap<usize, std::sync::Arc<Vec<IrStmt>>> = followers
            .iter()
            .map(|(pid, b)| (*pid, std::sync::Arc::clone(b)))
            .collect();
        for (gi, group) in groups.iter().enumerate() {
            let pids: Vec<&usize> = group.iter().map(|&i| &followers[i].0).collect();
            // Snapshot penuh per grup — blocking writes grup sebelumnya
            // wajib terlihat (rantai comb antar grup = urutan serial).
            let snapshot: Vec<std::sync::Arc<LogicVec>> = (0..self.state.signals.len())
                .map(|i| std::sync::Arc::new(self.state.snapshot_signal(i)))
                .collect();
            match crate::scheduler::sim_dag::evaluate_bodies_parallel_tagged(
                &pids,
                &body_map,
                &snapshot,
                &self.design.top.signals,
            ) {
                Ok(tagged) => {
                    for (_, ws) in tagged {
                        self.apply_parallel_writes(&ws);
                    }
                }
                Err(_) => {
                    // Fallback serial: grup ini + semua grup berikutnya,
                    // urutan pid ascending (grup sebelumnya sudah ter-apply
                    // dan idempoten — inputnya tak berubah).
                    let mut rest: Vec<usize> = Vec::new();
                    for g in &groups[gi..] {
                        rest.extend(g.iter().copied());
                    }
                    rest.sort_unstable();
                    for &i in &rest {
                        let (_, body) = &followers[i];
                        self.evaluate_stmt_block(body)?;
                    }
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn initialize_time_zero(&mut self) -> Result<(), SimError> {
        // BUG FIX (co-sim/debugger): `run()` bisa dipanggil berulang (pause +
        // continue / step). Inisialisasi time-0 HANYA sekali — re-run setelah
        // state.time > 0 akan (a) meng-schedule ulang event time-0 yang basi,
        // dan (b) setelah kompaksi events (EVENT_COMPACT_THRESHOLD) `push_event(0)`
        // memakai `idx = 0 - events_base` → underflow usize → panic. Guard ini
        // membuat repeated run() melanjutkan dari state saat ini.
        if self.state.time != 0 {
            return Ok(());
        }
        let t = 0usize;
        let processes = self.design.top.processes.clone();

        // IEEE 1800: declaration assignments (decl-init) happen at time 0
        // BEFORE any initial/always block runs.

        // Pass 0: declaration initializers (wire a = 1; reg b = 0; etc.)
        for (pid, process) in processes.iter().enumerate() {
            if let Process::Initial { name, .. } = process {
                if name.as_str().starts_with("decl_init_") {
                    self.push_event(
                        t,
                        RegionEvent {
                            region: EventRegion::Active,
                            event: EventKind::EvalProcess(pid),
                        },
                    );
                }
            }
        }

        // Pass 1: Initial blocks (execute after declaration assignments)
        for (pid, process) in processes.iter().enumerate() {
            if matches!(process, Process::Initial { .. }) {
                if let Process::Initial { name, .. } = process {
                    if name.as_str().starts_with("decl_init_") {
                        continue;
                    }
                }
                self.push_event(
                    t,
                    RegionEvent {
                        region: EventRegion::Active,
                        event: EventKind::EvalProcess(pid),
                    },
                );
            }
        }

        // Pass 2: Combinational/Reactive processes (evaluate after initial)
        for (pid, process) in processes.iter().enumerate() {
            if matches!(
                process,
                Process::Combinational { .. } | Process::CombReactive { .. }
            ) {
                self.push_event(
                    t,
                    RegionEvent {
                        region: EventRegion::Active,
                        event: EventKind::EvalProcess(pid),
                    },
                );
            }
        }

        // Pass 3: AlwaysWithDelay (time-0 processes that schedule future events)
        for (pid, process) in processes.iter().enumerate() {
            if matches!(process, Process::AlwaysWithDelay { .. }) {
                self.push_event(
                    t,
                    RegionEvent {
                        region: EventRegion::Active,
                        event: EventKind::EvalProcess(pid),
                    },
                );
            }
        }

        // Sequential processes wait for edge events, not scheduled at time 0
        // Final processes execute only at $finish

        // Initialize coverage tracking
        // Initialize coverage tracking
        for cg in &self.design.covergroups {
            for cp in &cg.coverpoints {
                let key = format!("{}.{}", cg.name, cp.name);
                self.cover_total.insert(Symbol::intern(&key), 0);
                self.cover_hits.insert(Symbol::intern(&key), 0);
                self.cover_bins.insert(Symbol::intern(&key), HashMap::new());
            }
            for cross in &cg.crosses {
                let key = format!("{}.{}", cg.name, cross.name);
                self.cover_total.insert(Symbol::intern(&key), 0);
                self.cover_hits.insert(Symbol::intern(&key), 0);
                self.cover_bins.insert(Symbol::intern(&key), HashMap::new());
            }
        }
        Ok(())
    }

    pub fn annotate_sdf(&mut self, sdf: &SdfData) -> Result<(), SimError> {
        let mode = crate::simulator::sdf::get_timing_mode();

        // Apply cell delays to signals
        for (cell_name, cell_delay) in &sdf.cell_delays {
            // Find matching signals by cell name (partial match via hierarchy)
            // Take the first IOPATH delay as the primary cell delay
            if let Some(path_delay) = cell_delay.io_paths.values().next() {
                let rise_ns = path_delay.rise.get(mode);
                let fall_ns = path_delay.fall.get(mode);

                // Try to find signals matching this cell instance name
                for sig in &mut self.design.top.signals {
                    let sig_name = sig.name.as_str();
                    if sig_name.starts_with(cell_name) || cell_name.starts_with(sig_name) {
                        sig.delay_rise = Some((rise_ns * 1000.0) as u64); // convert ns to ps
                        sig.delay_fall = Some((fall_ns * 1000.0) as u64);
                    }
                }

                // Also store delays in the signal delay map for per-path lookup
                for (path_key, path_delay) in &cell_delay.io_paths {
                    let rise_ns = path_delay.rise.get(mode);
                    let fall_ns = path_delay.fall.get(mode);
                    let delay_key = format!("{}:{}", cell_name, path_key);
                    self.signal_delays.insert(
                        delay_key,
                        crate::simulator::state::SignalDelay {
                            rise: (rise_ns * 1000.0) as u64,
                            fall: (fall_ns * 1000.0) as u64,
                        },
                    );
                }
            }
        }

        // Apply net delays to signals
        for (net_name, net_delay) in &sdf.net_delays {
            let rise_ns = net_delay.rise.get(mode);
            let fall_ns = net_delay.fall.get(mode);
            for sig in &mut self.design.top.signals {
                if sig.name == *net_name || sig.name.ends_with(&format!(".{}", net_name)) {
                    sig.delay_rise = Some((rise_ns * 1000.0) as u64);
                    sig.delay_fall = Some((fall_ns * 1000.0) as u64);
                }
            }
        }

        // Store timing checks for later use
        self.sdf_timing_checks = sdf.timing_checks.clone();

        // Pulse control (SIM-09): resolve nama signal ke id engine. SDF memakai
        // hierarchical names — suffix match setelah titik terakhir (pola yang
        // sama dengan timing check resolve).
        for (name, pc) in &sdf.pulse_controls {
            let resolved = self.design.top.signals.iter().enumerate().find(|(_, s)| {
                s.name.as_str() == name || s.name.as_str().ends_with(&format!(".{}", name))
            });
            if let Some((id, _)) = resolved {
                self.sdf_pulse_controls.insert(id, pc.width.get(mode));
            }
        }

        // Print summary of annotation
        let cell_count = sdf.cell_delays.len();
        let net_count = sdf.net_delays.len();
        let check_count = sdf.timing_checks.len();
        eprintln!(
            "SDF annotation: {} cells, {} nets, {} timing checks (mode={})",
            cell_count,
            net_count,
            check_count,
            mode.as_str()
        );

        Ok(())
    }

    fn execute_final_blocks(&mut self) -> Result<(), SimError> {
        // `final` block harus tetap dieksekusi setelah $finish/$fatal (LRM:
        // final blocks jalan di akhir simulasi). `$fatal` sudah meng-set
        // fatal_hit yang menghentikan blok statement biasa — reset di sini
        // agar final block tidak ikut terblokir (lihat arm $fatal).
        self.fatal_hit = false;
        let bodies: Vec<Vec<IrStmt>> = self
            .design
            .top
            .processes
            .iter()
            .filter_map(|p| {
                if let Process::Final { body, .. } = p {
                    Some(body.clone())
                } else {
                    None
                }
            })
            .collect();
        for body in &bodies {
            self.evaluate_stmt_block(body)?;
        }
        Ok(())
    }

    /// Process queued foreign events (VPI/VHPI/PLI/DPI) in the appropriate
    /// IEEE 1800 region. Events are dispatched by the adapter layer and
    /// queued via `queue_foreign_event`. This method processes them all.
    /// Note: ValueChange events are fired directly from signal update path
    /// (see signal update loop) — this processes the other event types.
    fn process_foreign_events(&mut self) -> Result<(), SimError> {
        use crate::foreign::ForeignEvent;

        while let Some(event) = self.foreign_events.pop() {
            match event {
                ForeignEvent::ValueChange { object: _ } => {
                    // Value-change callbacks are fired directly from signal update
                    // path (lines 1101-1124). This event is a no-op here.
                }
                ForeignEvent::ReadWriteSync => {
                    // Read-Write Synch: VPI cbReadWriteSynch + VHPI vhpiCbReadWriteSynch
                    crate::vpi::with_vpi_engine(|_engine| {
                        crate::vpi::callback::fire_value_change_callbacks(
                            "",
                            &crate::vpi::types::t_vpi_value::default(),
                            &crate::vpi::types::t_vpi_value::default(),
                        );
                    });
                    crate::vhpi::object::with_vhpi_engine(|_engine| {
                        crate::vhpi::callback::dispatch_callback(
                            crate::vhpi::callback::vhpiCbReadWriteSynch,
                        );
                    });
                }
                ForeignEvent::ReadOnlySync => {
                    // Read-Only Synch: VPI cbReadOnlySynch + VHPI vhpiCbReadOnlySynch
                    crate::vpi::with_vpi_engine(|_engine| {
                        crate::vpi::callback::fire_value_change_callbacks(
                            "",
                            &crate::vpi::types::t_vpi_value::default(),
                            &crate::vpi::types::t_vpi_value::default(),
                        );
                    });
                    crate::vhpi::object::with_vhpi_engine(|_engine| {
                        crate::vhpi::callback::dispatch_callback(
                            crate::vhpi::callback::vhpiCbReadOnlySynch,
                        );
                    });
                }
                ForeignEvent::NextTimeStep => {
                    // Next Time Step: VHPI vhpiCbNextTimeStep
                    crate::vhpi::object::with_vhpi_engine(|_engine| {
                        crate::vhpi::callback::dispatch_callback(
                            crate::vhpi::callback::vhpiCbNextTimeStep,
                        );
                    });
                }
                ForeignEvent::Callback { callback_id: _ } => {
                    // Registered callback (after-delay). Not yet implemented.
                }
                ForeignEvent::EndOfSimulation => {
                    // End of simulation: VPI cbEndOfSimulation + VHPI vhpiCbEndOfSimulation
                    crate::vpi::with_vpi_engine(|_engine| {
                        crate::vpi::callback::fire_value_change_callbacks(
                            "",
                            &crate::vpi::types::t_vpi_value::default(),
                            &crate::vpi::types::t_vpi_value::default(),
                        );
                    });
                    crate::vhpi::object::with_vhpi_engine(|_engine| {
                        crate::vhpi::callback::dispatch_callback(
                            crate::vhpi::callback::vhpiCbEndOfSimulation,
                        );
                    });
                }
            }
        }
        Ok(())
    }
}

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
