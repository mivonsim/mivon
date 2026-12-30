use super::*;

impl SimulationEngine {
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
}
