use super::*;

// Waktu nol, SDF, final block, event asing.

impl SimulationEngine {
    pub(crate) fn evaluate_followers_parallel(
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

    pub(crate) fn initialize_time_zero(&mut self) -> Result<(), SimError> {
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

    pub(crate) fn execute_final_blocks(&mut self) -> Result<(), SimError> {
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
    pub(crate) fn process_foreign_events(&mut self) -> Result<(), SimError> {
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
