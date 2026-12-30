use super::*;

// Pengelolaan event dan run loop utama.

impl SimulationEngine {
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
    pub(crate) fn take_region_events(&mut self, t: usize, region: EventRegion) -> Vec<RegionEvent> {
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
    pub(crate) fn recycle_region_events(&mut self, mut buf: Vec<RegionEvent>) {
        buf.clear();
        if buf.capacity() > self.region_scratch.capacity() {
            self.region_scratch = buf;
        }
    }

    /// Process a batch of events in parallel using rayon.
    /// Requires `parallel_regions` config and `use_signal_cells` for thread safety.
    /// Falls back to sequential processing if conditions not met.
    pub(crate) fn process_events_parallel(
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
    pub(crate) fn check_wait_forks(&mut self, fid: usize) -> Result<(), SimError> {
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
}
