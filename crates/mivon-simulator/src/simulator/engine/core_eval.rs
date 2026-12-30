use super::*;

impl SimulationEngine {
    pub(crate) fn evaluate_eval_processes_parallel(
        &mut self,
        pids: &[usize],
    ) -> Result<(), SimError> {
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

    pub(crate) fn collect_process_write_signals(body: &[IrStmt]) -> HashSet<usize> {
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

    // tidak konflik (write set disjoint), atau grup baru. Setiap grup
    pub(crate) fn run_eval_processes_write_parallel(
        &mut self,
        pids: &[usize],
    ) -> Result<(), SimError> {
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
}
